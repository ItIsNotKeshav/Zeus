//! Application state and the frame loop.
//!
//! Views queue [`Action`]s while drawing. The app applies them after the frame
//! and processes backend events.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::account::Account;
use crate::audio::{Player, Recorder};
use crate::backend::{Backend, Command, Event, LinkStatus, Refusal, Unsent, Waker};
use crate::i18n::Locale;
use crate::image_preview::PreviewState;
use crate::model::{
    AccountId, Action, Chat, ChatFilter, ChatId, ChatMedia, Contact, Content, Delivery, Dialog,
    Gif, GifError, InfoPanel, InfoView, Label, Media, MediaState, Message, Page, PickerTab, Scroll,
    SidebarDisplayMode, StickerPack, StickerShelf, Toast, ToastKind,
};
use crate::nav::{History, Location};
use crate::paths::AppDirs;
use crate::settings::{AccountRoster, NotificationSound, Settings};
use crate::single_instance::{ControlCommand, Guard};
use crate::theme::{self, Palette};

/// The notice a failed attachment download shows, in the chat bubble and in
/// the viewer alike: an expired file has a name of its own.
fn download_notice(error: String) -> String {
    if error.contains("403") || error.contains("404") || error.contains("410") {
        "No longer available on WhatsApp's servers".to_owned()
    } else if [
        "the CDN rejected",
        "every media host failed",
        "media route names no hosts",
        "could not prepare the media",
    ]
    .iter()
    .any(|raw| error.contains(raw))
    {
        // The library's own wording is a diagnostic, not a sentence for the
        // bubble; what the reader can do about it is try again.
        "Could not download. Tap to retry".to_owned()
    } else {
        error
    }
}

/// Initial and incremental message-page size.
pub const PAGE: usize = 60;
/// Minimum delay between phone history requests.
const PHONE_COOLDOWN: Duration = Duration::from_secs(6);
/// WhatsApp message-edit window.
pub const EDIT_WINDOW: Duration = Duration::from_secs(15 * 60);
/// WhatsApp revoke-for-everyone window.
pub const REVOKE_WINDOW: Duration = Duration::from_secs(2 * 24 * 60 * 60);
/// Whether the platform tells a window it is fully covered (`occluded`).
/// winit leaves this unsupported on Windows, so a Zeus window behind
/// another app still reads as on screen there.
const WINDOW_COVER_REPORTED: bool = !cfg!(target_os = "windows");

/// Pause, in seconds, after which a trackpad gesture ends and a new one
/// picks its own pane, as fastframe-scroll ends one. Measured on the frame's
/// input clock (`InputState::time`), not on the wall clock, so a slow frame
/// is not taken for a pause and tests can run it at their pace.
const SCROLL_GESTURE_GAP: f64 = 0.15;
/// How long a finished call's outcome stays on screen before the surface goes away, about what
/// WhatsApp's own clients show "Call ended" for. A call the reader hung up or declined here goes at
/// once instead: they know how it ended.
const CALL_FAREWELL: Duration = Duration::from_millis(1500);

/// A video call's picture on the GPU, and the frame it was last filled from.
pub struct CallTexture {
    pub texture: egui::TextureHandle,
    pub frame: std::sync::Arc<egui::ColorImage>,
}

/// Settings' camera preview panel, kept by the view: what it last showed,
/// so it can shrink away with it after the check has stopped, and whether it
/// takes any room on the page.
#[derive(Default)]
pub struct CameraPreview {
    /// The texture the picture is drawn through, updated in place.
    pub texture: Option<CallTexture>,
    /// Why the check showed no picture, if it did not.
    pub failure: Option<crate::camera_check::Failure>,
    /// Whether the panel is open or still closing.
    pub shown: bool,
}

/// A pane that scrolls on its own, which a scroll gesture stays with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollPane {
    /// The chat list, or the rail's avatars while the list is hidden.
    Chats,
    /// The open chat's messages.
    Messages,
    /// The messages of the other pane of a split.
    OtherMessages,
}

/// Keeps a scroll gesture, glide included, with the pane it began over
/// (#274). egui scrolls whichever scroll area is under the pointer, so a
/// gesture that drifted over the other pane moved that one instead, and so
/// did the rest of its glide. The panes say where they are each frame; while
/// a gesture lasts, vertical scrolling with the pointer away from its pane is
/// taken from egui and handed to that pane, which applies it itself.
#[derive(Default)]
pub struct ScrollRoute {
    /// Where each pane was drawn in the last frame.
    placed: Vec<(ScrollPane, egui::Rect)>,
    /// Where each pane is drawn in this frame. Behind a lock so a view can
    /// record it while other parts of the app are borrowed.
    placing: std::sync::Mutex<Vec<(ScrollPane, egui::Rect)>>,
    /// The pane the gesture under way began over.
    owner: Option<ScrollPane>,
    /// When the gesture last had input, in egui input time.
    last_input: Option<f64>,
    /// Whether the gesture's fingers lifted: new input starts another.
    lifted: bool,
    /// Scrolling taken for the owner this frame.
    carry: Option<(ScrollPane, f32)>,
}

impl ScrollRoute {
    /// Records where `pane` is drawn this frame.
    pub fn place(&self, pane: ScrollPane, rect: egui::Rect) {
        self.placing
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push((pane, rect));
    }

    /// The vertical scrolling taken for `pane` from over another place this
    /// frame, for the pane to apply with `Ui::scroll_with_delta`.
    pub fn take(&mut self, pane: ScrollPane) -> f32 {
        match self.carry {
            Some((to, delta)) if to == pane => {
                self.carry = None;
                delta
            }
            _ => 0.0,
        }
    }

    /// Picks the gesture's pane and takes its scrolling from elsewhere.
    /// `moved` is whether wheel input arrived this frame, `lifted` whether
    /// the fingers left the trackpad, and `gliding` whether fastframe-scroll's
    /// glide is still adding to the scroll. `covered` is whether a dialog, a
    /// menu or a viewer lies over the panes: a gesture that was under way
    /// when it opened ends there, rather than moving the pane behind it.
    fn route(
        &mut self,
        ctx: &egui::Context,
        moved: bool,
        lifted: bool,
        gliding: bool,
        covered: bool,
    ) {
        self.placed = std::mem::take(self.placing.get_mut().unwrap_or_else(|p| p.into_inner()));
        self.carry = None;
        if covered {
            self.owner = None;
            self.last_input = None;
            return;
        }
        let now = ctx.input(|input| input.time);
        // Floating layers, such as menus and dialogs, are no pane.
        let under = ctx
            .input(|input| input.pointer.hover_pos())
            .filter(|pos| {
                ctx.layer_id_at(*pos)
                    .is_none_or(|layer| layer.order == egui::Order::Background)
            })
            .and_then(|pos| {
                self.placed
                    .iter()
                    .find(|(_, rect)| rect.contains(pos))
                    .map(|(pane, _)| *pane)
            });
        let recent = self
            .last_input
            .is_some_and(|at| now - at < SCROLL_GESTURE_GAP);
        if moved {
            if self.lifted || !recent {
                self.owner = under;
            }
            self.last_input = Some(now);
            self.lifted = false;
        }
        self.lifted |= lifted;
        let settling = ctx.input(|input| input.smooth_scroll_delta != egui::Vec2::ZERO);
        if !moved && !gliding && !settling && !recent {
            self.owner = None;
        }
        let Some(owner) = self.owner else {
            return;
        };
        if under != Some(owner) && self.placed.iter().any(|(pane, _)| *pane == owner) {
            let delta = ctx.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta.y));
            if delta != 0.0 {
                self.carry = Some((owner, delta));
            }
        }
    }
}
/// Delay after the last keystroke before clearing typing state.
const COMPOSING_TIMEOUT: Duration = Duration::from_secs(4);
/// How often the media caches are cleaned up while the app runs.
const CACHE_PRUNE_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
/// How long an info toast stays, including its fade.
pub const INFO_TOAST_LIFETIME: Duration = Duration::from_millis(3200);
/// How long a toast with an Undo button stays.
pub const UNDO_TOAST_LIFETIME: Duration = Duration::from_millis(6000);
/// Error toasts kept on screen at once; older ones give way to newer ones.
const MAX_ERROR_TOASTS: usize = 3;
/// Typing-state timeout when no stop event arrives.
const TYPING_TIMEOUT: Duration = Duration::from_secs(12);
/// How long the dots stay after someone pauses, in case they type again.
const TYPING_HOLD: Duration = Duration::from_millis(2500);
/// How long other apps' media stays paused while the next voice message of a
/// run downloads. A stalled download must not keep music paused for good.
const VOICE_FETCH_HOLD: Duration = Duration::from_secs(10);
/// A reply to one of this many newest messages brings the reader to the end
/// even from further up. Replying to anything older keeps their place: they
/// most likely found it through search or by scrolling far up, and are still
/// reading there (and scrolling through that much history would be slow).
const FOLLOW_REPLY: usize = 25;
/// How long the zoom and display scale hold still before the font atlas is
/// rebuilt for them, so a drag between displays or a run of zoom steps
/// rebuilds it once.
const ATLAS_SETTLE: Duration = Duration::from_secs(2);
/// How long the window stays unfocused before the font atlas is rebuilt.
const ATLAS_IDLE: Duration = Duration::from_secs(60);

/// What `App::follow_font_atlas` has seen of the scale and of the window's
/// focus, to know when the font atlas has gathered glyphs nobody draws now.
#[derive(Default)]
struct AtlasWatch {
    /// The zoom factor and native pixels per point last seen.
    scale: Option<(f32, f32)>,
    /// When that scale last changed, until the atlas is rebuilt for it.
    changed: Option<Instant>,
    /// Since when the window has been unfocused.
    away: Option<Instant>,
    /// Whether the atlas was rebuilt during this unfocused spell.
    rebuilt_away: bool,
}

/// Draft state for the Group Member Tag dialog, scoped to one group of the
/// active account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberTagDraft {
    pub chat: ChatId,
    pub text: String,
    /// Server or validation error from the last save attempt for this group.
    pub error: Option<String>,
}

/// Loaded chat history and paging state.
#[derive(Default)]
pub struct Conversation {
    pub messages: Vec<Message>,
    /// Whether the local archive has no earlier messages.
    pub complete: bool,
    pub loading_older: bool,
    /// Whether the initial page was requested.
    pub requested: bool,
    /// Whether a phone history request is active.
    pub fetching_phone: bool,
    /// Whether the active phone request is the reader's own (see
    /// [`Command::FetchOlder`]).
    pub phone_explicit: bool,
    /// Whether phone history is exhausted or unavailable.
    pub phone_exhausted: bool,
    /// Last phone response time for request throttling.
    pub phone_answered: Option<Instant>,
    /// Consecutive empty phone responses used for backoff.
    pub phone_misses: u32,
    /// Whether messages arrived after the latest phone request.
    pub phone_delivered: bool,
    /// The height each row last took, keyed by message id, so the transcript
    /// can skip rows far from the viewport instead of laying them out.
    pub(crate) rows: HashMap<String, RowHeight>,
    /// The rows that may hold an end of egui's text selection, by message
    /// id, which the transcript keeps laid out while the selection lasts.
    pub(crate) text_ends: HashSet<String>,
    /// The keyboard page, Home, or End scroll under way in the message list.
    pub(crate) key_scroll: Option<KeyScroll>,
    /// The first row whose top was in the message list's view last frame,
    /// and that top's distance from the start of the transcript, which the
    /// list keeps in place when rows above it change height or arrive.
    pub(crate) top_row: Option<(String, f32)>,
    /// Messages just deleted from this chat while it was open, drawn
    /// leaving for a moment where they were.
    pub(crate) leaving: Vec<crate::ui::leaving::Leaving>,
}

/// What a transcript remembers of its own layout: the rows' heights at its
/// width, the first row in view, the keyboard scroll under way and the rows
/// holding a selection's ends. A chat shown in two places at once (the main
/// window and a bubble or the pop-out) keeps one of these for each, swapped
/// into the [`Conversation`] around the drawing: shared, each place measured
/// the rows at its own width and held the other's first row in view, so both
/// jumped and laid out afresh every frame.
#[derive(Clone, Debug, Default)]
pub(crate) struct TranscriptLayout {
    rows: HashMap<String, RowHeight>,
    text_ends: HashSet<String>,
    key_scroll: Option<KeyScroll>,
    top_row: Option<(String, f32)>,
}

impl Conversation {
    /// Exchanges the transcript's layout with `layout`.
    pub(crate) fn swap_layout(&mut self, layout: &mut TranscriptLayout) {
        std::mem::swap(&mut self.rows, &mut layout.rows);
        std::mem::swap(&mut self.text_ends, &mut layout.text_ends);
        std::mem::swap(&mut self.key_scroll, &mut layout.key_scroll);
        std::mem::swap(&mut self.top_row, &mut layout.top_row);
    }
}

/// A keyboard scroll the message list eases through, one instant step per
/// frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct KeyScroll {
    pub kind: Scroll,
    /// For PgUp/PgDn, the signed `scroll_with_delta` distance still to cover.
    pub remaining: f32,
    /// `ui.input().time` when it started.
    start: f64,
    duration: f32,
    /// The eased progress already applied, from 0 to 1.
    progress: f32,
}

impl KeyScroll {
    pub fn new(kind: Scroll, remaining: f32, start: f64, duration: f32) -> Self {
        Self {
            kind,
            remaining,
            start,
            duration,
            progress: 0.0,
        }
    }

    /// Advances the easing to `now` and returns the share of the distance
    /// still to cover that this frame moves: all of it once time is up. A
    /// pass redone in the same frame gets 0.
    pub fn advance(&mut self, now: f64) -> f32 {
        let t = ((now - self.start) / f64::from(self.duration)).clamp(0.0, 1.0) as f32;
        if t >= 1.0 || self.progress >= 1.0 {
            self.progress = 1.0;
            return 1.0;
        }
        // Ease out: a scroll a held key restarts still moves at once.
        let eased = crate::theme::ease_out(t);
        let fraction = (eased - self.progress) / (1.0 - self.progress);
        self.progress = eased;
        fraction
    }

    pub fn done(&self) -> bool {
        self.progress >= 1.0
    }
}

/// A transcript row's height as last laid out or estimated.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RowHeight {
    pub height: f32,
    /// The egui pass the row was last laid out in; `None` for an estimate.
    pub pass: Option<u64>,
}

impl Conversation {
    /// How many messages came after the one with `id`, if it is loaded.
    fn newer_than(&self, id: &str) -> Option<usize> {
        self.messages
            .iter()
            .rposition(|message| message.id == id)
            .map(|index| self.messages.len() - 1 - index)
    }

    fn merge(&mut self, incoming: Vec<Message>, older: bool) {
        // Prepend new older rows, but refresh duplicates too: on-demand
        // history can supply edits and phone ordering absent from our archive.
        let old_len = self.messages.len();
        let mut positions: HashMap<String, usize> = self
            .messages
            .iter()
            .enumerate()
            .map(|(index, message)| (message.id.clone(), index))
            .collect();
        for message in incoming {
            match positions.get(&message.id) {
                Some(&index) => {
                    let existing = &mut self.messages[index];
                    let media = existing
                        .content
                        .media()
                        .map(|media| (media.state.clone(), media.path.clone()));
                    *existing = message;
                    // Keep downloads in flight and files absent from a freshly
                    // classified copy. An incoming path takes precedence.
                    if let (Some((state, path)), Some(media)) =
                        (media, existing.content.media_mut())
                        && media.path.is_none()
                    {
                        media.state = state;
                        media.path = path;
                    }
                }
                None => {
                    positions.insert(message.id.clone(), self.messages.len());
                    self.messages.push(message);
                }
            }
        }
        if older {
            let added = self.messages.len() - old_len;
            self.messages.rotate_right(added);
        }
        self.sort();
    }

    fn sort(&mut self) {
        self.messages
            .sort_by_key(|message| (message.timestamp, message.history_order.unwrap_or(i64::MAX)));
    }

    pub fn message_mut(&mut self, id: &str) -> Option<&mut Message> {
        self.messages.iter_mut().find(|message| message.id == id)
    }

    pub fn message(&self, id: &str) -> Option<&Message> {
        self.messages.iter().find(|message| message.id == id)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Presence {
    pub online: bool,
    pub last_seen: Option<i64>,
    /// Whether WhatsApp has let on when they are here. Those who hide it look
    /// offline, with no last seen, whatever they do.
    pub known: bool,
}

/// Messages swept by dragging over them (#246): everything from the row
/// the drag began on to the row under the pointer joins what was selected
/// before, by the chat's order, so rows the list skipped count too.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sweep {
    pub chat: ChatId,
    pub anchor: String,
    /// The row under the pointer when the sweep last moved.
    pub to: String,
    base: Vec<String>,
}

/// Whether a message can join a selection, matching `Worker::forward_job`.
pub(crate) fn can_select(content: &Content) -> bool {
    !matches!(
        content,
        Content::Revoked
            | Content::PhoneOnly { .. }
            | Content::Unsupported { .. }
            | Content::Poll { .. }
            | Content::Interactive { .. }
            | Content::Call { .. }
            | Content::DisappearingTimer { .. }
            | Content::GroupNotice { .. }
            | Content::Scheduled { .. }
    )
}

/// Adds the messages from `anchor` to `to` to a selection, in either
/// direction, keeping the chat's order and skipping content that cannot
/// be forwarded.
fn add_range(messages: &[Message], ids: &mut Vec<String>, anchor: &str, to: &str) {
    let position = |id: &str| messages.iter().position(|message| message.id == id);
    let (Some(from), Some(to)) = (position(anchor), position(to)) else {
        return;
    };
    let (from, to) = (from.min(to), from.max(to));
    for message in &messages[from..=to] {
        if can_select(&message.content) && !ids.contains(&message.id) {
            ids.push(message.id.clone());
        }
    }
    ids.sort_by_key(|id| position(id).unwrap_or(usize::MAX));
}

/// The info panel control the keyboard moves to after a view change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InfoFocus {
    /// The Back button, after the media row opened the media view.
    Back,
    /// The media row, after Back returned to the overview.
    MediaRow,
}

/// The "unread messages" divider of the open chat. It stays until another
/// chat opens, like on the phone.
#[derive(Clone, Debug, PartialEq)]
pub struct UnreadDivider {
    pub chat: ChatId,
    /// Unread incoming messages when the chat was opened.
    pub count: u32,
    /// The transcript has scrolled to it once.
    pub placed: bool,
    /// The message it stands above, fixed once found, so messages that
    /// arrive later do not move it.
    pub first: Option<String>,
}

/// How long typing pauses before a search is sent to the archive. Letters
/// typed in quick succession then make one search rather than one each.
#[cfg(not(test))]
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);
#[cfg(test)]
const SEARCH_DEBOUNCE: Duration = Duration::ZERO;

/// How long the composer's text rests before its link is previewed.
const PREVIEW_PAUSE: f64 = 0.5;

/// The link preview for the message being written, with the account, chat
/// and link it was asked for. It shows only while all three are still the
/// ones on screen.
#[derive(Clone, Debug, PartialEq)]
pub struct ComposerPreview {
    pub account: AccountId,
    pub chat: ChatId,
    pub url: String,
    pub state: LinkPreviewState,
}

impl ComposerPreview {
    /// The preview, once it has come and was not dismissed.
    pub fn ready(&self) -> Option<&crate::model::ComposedPreview> {
        match &self.state {
            LinkPreviewState::Ready(preview) => Some(preview),
            LinkPreviewState::Loading | LinkPreviewState::Dismissed => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LinkPreviewState {
    /// Asked for; the card says it is loading.
    Loading,
    /// Shown above the composer, and sent with the message.
    Ready(crate::model::ComposedPreview),
    /// Taken away with its X, or nothing usable came back: no card, and
    /// this link is not asked for again.
    Dismissed,
}

/// The composer's link that a preview would be made for.
fn composer_link(text: &str) -> Option<String> {
    crate::safety::first_link(text).filter(|url| crate::safety::preview_url(url).is_some())
}

/// Whether a file dropped on the sticker creator is a sound for it rather
/// than its picture.
fn is_sound_file(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "mp3" | "wav" | "ogg" | "opus" | "m4a" | "aac"
            )
        })
}

fn draft_source(draft: &Option<crate::model::StickerDraft>) -> PathBuf {
    draft
        .as_ref()
        .map(|draft| draft.source.clone())
        .unwrap_or_default()
}

/// What the audio player calls the sticker creator's sound preview.
pub const STICKER_PREVIEW_KEY: &str = "sticker-maker#sound";

/// The creator's draft for a freshly read source: centered, keeping
/// see-through pixels, the first ten seconds of anything that moves, and a
/// video's own sound on when it has one.
pub fn sticker_draft_of(
    path: PathBuf,
    source: crate::model::StickerSource,
    emojis: String,
) -> crate::model::StickerDraft {
    let mut draft =
        crate::model::StickerDraft::picture(path, source.width, source.height, source.transparent);
    draft.emojis = emojis;
    draft.kind = source.kind;
    draft.length_ms = source.duration_ms;
    draft.trim = (0, source.duration_ms.min(crate::model::STICKER_CLIP_MS));
    draft.video_sound = source.sound;
    draft.frames = source.preview;
    if source.sound {
        draft.sound = Some(sound_draft_of(&draft, None, source.duration_ms));
    }
    draft
}

/// A sound for the draft: a file starts at its beginning, a video's track
/// on the picture's trim, both at most ten seconds.
pub fn sound_draft_of(
    draft: &crate::model::StickerDraft,
    file: Option<PathBuf>,
    length_ms: u32,
) -> crate::model::StickerSoundDraft {
    let length_ms = length_ms.max(1);
    let (start_ms, end_ms) = match (&file, draft.kind.moves()) {
        (None, true) => (
            draft.trim.0.min(length_ms.saturating_sub(1)),
            draft.trim.1.min(length_ms),
        ),
        _ => (0, length_ms.min(crate::model::STICKER_CLIP_MS)),
    };
    crate::model::StickerSoundDraft {
        follows_trim: file.is_none(),
        file,
        length_ms,
        start_ms,
        end_ms: end_ms.max(start_ms + 1),
    }
}

pub struct App {
    pub dirs: AppDirs,
    pub settings: Settings,
    /// Writes settings and the account roster on a thread of its own, so
    /// a save never stalls the window; flushed at exit and before a suspend.
    pub files: fastframe_file::Writer,
    /// Reads through the current window's native clipboard when available.
    clipboard_reader: ClipboardReader,
    /// Resolved interface language, from the setting or the system locale.
    pub locale: Locale,
    settings_dirty: bool,
    last_settings_save: Instant,
    /// Where the proxy's sign-in is kept, rather than in settings.json.
    proxy_keyring: crate::proxy::Keyring,
    pub roster: AccountRoster,
    pub accounts: Vec<Account>,
    pub active: usize,
    pub adding_account: bool,
    /// The step of the first-run setup on screen (`ui::setup`).
    pub setup_step: crate::ui::setup::Step,
    /// The account on screen when "Add account" was chosen, for Cancel.
    account_before_adding: Option<AccountId>,
    /// Whether the account switcher under our own avatar is open.
    pub account_menu: bool,
    pub palette: Palette,
    pub custom_themes: theme::Catalog,
    applied_dark: Option<bool>,
    /// Reveals a new palette from the middle of the window outwards.
    theme_transition: fastframe_theme::Transition,
    /// A chat theme picked in Settings, opening from its card.
    theme_reveal: crate::theme_reveal::Reveal,
    /// Whether palette changes are revealed. Off in tests, whose frames send
    /// no screenshots and would hold the old palette.
    pub reveal_theme_changes: bool,
    zoom_applied: bool,
    atlas_watch: AtlasWatch,
    /// Whether the window's graphics device may go while nobody looks, and
    /// what brings it back; see [`crate::gpu_idle`].
    #[cfg(target_os = "macos")]
    gpu_idle: crate::gpu_idle::GpuIdle,
    /// The wallpaper image named in the settings, decoded off this thread.
    pub wallpaper_image: crate::wallpaper::CustomImage,

    /// A sent message moves its chat up, so the chat list goes to the top,
    /// if it is near the top already (the list decides, from its offset).
    pub scroll_chats_to_top: bool,
    /// Image URIs whose file changed under them, for egui to read afresh on
    /// the next frame: it caches a picture by its URI for as long as it is
    /// on screen, and a chat's picture keeps one file name across changes.
    stale_images: Vec<String>,
    /// Profile pictures whose files changed, to read again when drawn.
    stale_avatars: Vec<PathBuf>,
    /// Profile pictures that were removed, not to show again.
    removed_avatars: Vec<PathBuf>,
    /// The full-size picture the viewer showed last, let go of once it shows
    /// another or closes ([`App::release_viewer_picture`]).
    viewer_picture: Option<PathBuf>,
    pub composer: String,
    /// The link preview above the composer.
    pub composer_preview: Option<ComposerPreview>,
    /// egui time of the last composer change, while its pause runs.
    preview_typed_at: Option<f64>,
    /// The account, chat and composer text the preview watch saw last, to
    /// tell when it changes.
    preview_seen: Option<(AccountId, Option<ChatId>, String)>,
    /// Whether attachments were staged when the watch last saw a change, so
    /// staging or removing them makes it look again.
    preview_staged: bool,
    composer_mentions: Vec<ComposerMention>,
    /// Byte offset of the `:` starting the active emoji query.
    pub emoji_start: Option<usize>,
    /// Keyboard-highlighted emoji in suggestions or the full picker.
    pub emoji_selected: usize,
    /// Byte offset of the `@` starting the active mention query.
    pub mention_start: Option<usize>,
    /// Keyboard-highlighted member in the mention suggestions.
    pub mention_selected: usize,
    /// Private quotes kept with their direct chat while switching conversations.
    /// Deletion tombstones prevent refused private sends from reviving a replacement chat.
    /// Account baseline, advanced on unlink without reusing an old destination lifetime.
    /// Reply target in the open chat.
    pub reply_to: Option<crate::model::ReplyTarget>,
    /// Outgoing message being edited.
    pub editing: Option<String>,
    /// The draft the composer held when an edit took its place, put back
    /// when the edit is sent or ends any other way ([`App::end_edit`]).
    edit_stash: Option<EditStash>,
    composing: bool,
    last_keystroke: Option<Instant>,
    /// The search pane beside the open chat: its query, day filter and the
    /// matches it lists.
    pub chat_search_open: bool,
    pub chat_search: String,
    /// Matches in the open chat, newest first.
    pub chat_search_hits: Vec<Message>,
    /// Whether the archive held more matches than the pane lists.
    pub chat_search_truncated: bool,
    /// Whether an answer for the current query and day is still due.
    pub chat_search_pending: bool,
    /// When the typed chat search is due to be sent, once typing pauses.
    pub chat_search_send_at: Option<Instant>,
    /// When the typed global search is due to be sent, once typing pauses.
    search_send_at: Option<Instant>,
    /// The result the arrow keys have reached, if any.
    pub chat_search_selected: Option<usize>,
    /// Local day the in-chat search is limited to, if any.
    pub chat_search_day: Option<jiff::civil::Date>,
    /// Month the day filter shows.
    pub chat_search_month: jiff::civil::Date,
    pub chat_search_calendar: bool,
    /// Whether the pane's field should take focus.
    pub focus_chat_search: bool,
    /// The info panel beside the conversation, when open.
    pub info: Option<InfoPanel>,
    /// The listing of the panel's chat, once the worker has answered.
    pub info_media: Option<ChatMedia>,
    /// Whether a listing is on its way from the worker.
    pub info_media_pending: bool,
    /// Whether the chat changed while a listing was on its way, so it is
    /// asked for again once that one is in.
    info_media_stale: bool,
    /// The thumbnails the panel has registered with egui, freed when it
    /// closes or a listing drops them, rather than when they fall out of
    /// the resident window.
    pub(crate) info_textures: HashSet<String>,
    /// The texture name of each listed picture, in the listing's order.
    pub(crate) info_uris: Vec<String>,
    /// Texture names a new listing or another chat's left out, freed on
    /// the panel's next frame though the panel stays open.
    pub(crate) info_released: Vec<String>,
    /// The request the panel is waiting for; an earlier one's answer is
    /// ignored.
    info_media_request: u64,
    /// Whether the worker could not make the listing asked for last.
    pub info_media_failed: bool,
    /// The shown group's members in display order, sorted once per change
    /// rather than every frame.
    pub(crate) info_members: Option<(ChatId, Vec<(String, String)>)>,
    /// The shown group's invite link, asked for when its row is drawn and
    /// dropped with the panel: it is a secret, never kept longer.
    pub info_invite: Option<(ChatId, crate::group_admin::LinkState)>,
    /// The panel control that takes the keyboard on the next frame.
    pub(crate) info_focus: Option<InfoFocus>,
    /// Whether the locked-chats folder is open.
    pub locked_folder: bool,
    /// The verifier authenticated for this window session, never the code.
    chat_lock_session: Option<String>,
    pub chat_lock_entry: String,
    pub chat_lock_confirm: String,
    pub chat_lock_error: bool,
    pub new_chat_search: String,
    /// Last answer from the slow code verifier, keyed by what was checked.
    chat_lock_check: std::cell::RefCell<Option<(String, Option<String>, bool)>>,
    /// Receipts of the message whose "Message info" is open.
    pub message_receipts: Option<crate::model::MessageReceipts>,
    /// The group message the backend is following receipts for.
    pub(crate) receipts_watch: Option<(ChatId, String)>,
    /// The group invite link being previewed or joined.
    pub invite: Option<crate::model::GroupInvite>,
    /// Where the unread messages began when the open chat was opened.
    pub unread_divider: Option<UnreadDivider>,
    /// Messages selected in a chat, in the chat's order.
    pub selection: Option<(ChatId, Vec<String>)>,
    /// The message a Shift-click range starts from.
    selection_anchor: Option<String>,
    /// Messages being swept with the mouse held down, if any.
    pub(crate) sweep: Option<Sweep>,
    /// Whether files are being dragged over the window.
    pub dropping: bool,
    /// Where the Ctrl/Cmd+V shortcut stands across frames.
    paste_keys: PasteKeys,
    /// Open emoji, GIF, or sticker picker tab.
    pub picker: Option<PickerTab>,
    /// A chat shown in a window of its own, above other windows.
    pub pop_out: Option<PopOut>,
    /// Chats kept as bubbles over other windows.
    pub bubbles: Bubbles,
    /// Picker anchor at the composer button.
    pub picker_anchor: Option<egui::Rect>,
    pub picker_search: String,
    /// Recent emoji as they stood when the emoji picker opened. The row keeps
    /// that order while the picker is open, so the same emoji can be sent
    /// again from where it was; it catches up the next time it opens (#294).
    pub picker_recent: Option<Vec<String>>,
    /// Whether the newly opened picker should focus search.
    pub picker_focus: bool,
    /// Message the full emoji reaction picker is targeting.
    pub reaction_target: Option<(ChatId, String)>,
    /// Control that opened the reaction picker.
    pub reaction_anchor: Option<egui::Rect>,
    /// The reaction picker came from a message's context menu, which stays
    /// open beside it.
    pub reaction_beside_menu: bool,
    /// Demo/test: keep this message's context menu open.
    pub open_message_menu: Option<String>,
    /// Demo/test: keep this chat row's context menu open.
    #[cfg(any(test, feature = "demo"))]
    pub open_chat_menu: Option<ChatId>,
    /// Demo/test: hold this message of the open chat lifted, carried to
    /// wherever the pointer rests.
    #[cfg(any(test, feature = "demo"))]
    pub demo_carry: Option<String>,
    /// Demo/test: hold a popup open for a screenshot: `edit-message` (our
    /// newest text, edited in its bubble), `title-menu` (the
    /// chat list's title menu) or `accent-picker` (Appearance's colour
    /// wheel).
    #[cfg(any(test, feature = "demo"))]
    pub demo_popup: Option<&'static str>,
    /// What the demo's PDF viewer searches for as it opens.
    pub demo_pdf_search: Option<String>,
    /// What the demo's PDF viewer has selected as it opens.
    pub demo_pdf_selection: Option<crate::pdf::Selection>,
    /// Demo/test: keep the open chat's header menu open.
    #[cfg(any(test, feature = "demo"))]
    pub open_header_menu: Option<ChatId>,
    /// Demo/test: keep this group member's menu open in the info panel.
    #[cfg(any(test, feature = "demo"))]
    pub open_member_menu: Option<ChatId>,
    /// Demo/test: keep the selection bar's delete menu open.
    #[cfg(any(test, feature = "demo"))]
    pub open_selection_delete_menu: bool,
    /// Emoji-grid header to scroll into view.
    pub emoji_jump: Option<&'static str>,
    /// Attachments pending in the composer.
    pub pending: Vec<Staged>,
    /// Whether the single staged photo will be sent as view-once media.
    pub(crate) pending_view_once: bool,
    /// The next identity to give a staged attachment.
    next_pending_id: AttachmentId,
    /// Whether the composer plus menu is open or closing.
    pub composer_tools_open: bool,
    /// Demo only: opens the composer's spelling menu on its first misspelled
    /// word, for screenshots.
    pub demo_spelling_menu: bool,
    /// In-chat audio player.
    pub player: Player,
    /// In-chat video player.
    pub video: crate::video::Player,
    /// Chat of the loaded video; leaving it stops the video.
    video_chat: Option<ChatId>,
    /// Video to play once its download finishes.
    video_wanted: Option<(ChatId, String)>,
    /// Chat whose voice messages carry on into the next unheard one when a
    /// clip ends. Leaving the chat, or playing a video, ends the run.
    voice_chat: Option<ChatId>,
    /// Chat of the clip in the player, whose speed it plays at. Unlike
    /// `voice_chat` it outlives a chat switch, as the clip keeps playing.
    voice_clip_chat: Option<ChatId>,
    /// Next voice message of a run, playing once its download finishes, and
    /// when the download began. Media stays paused for a short while meanwhile.
    voice_wanted: Option<(ChatId, String, Instant)>,
    /// Active voice recorder.
    pub recording: Option<Recorder>,
    /// A voice message the worker refused, kept with its chat so it can be
    /// sent again from that chat or discarded.
    pub(crate) unsent_voice: Option<(ChatId, Vec<f32>)>,
    /// Keeps other apps' music paused while recording or playing audio.
    media_hold: Option<crate::media_pause::Hold>,
    /// Only the real app pauses other apps' media, never tests or demos.
    pauses_media: bool,
    /// Image currently shown in the native preview.
    pub image_preview: Option<PreviewState>,
    /// A PDF from a chat, read in the app's own viewer.
    pub pdf_viewer: Option<crate::pdf::Viewer>,
    /// A web link read in the app's link reader.
    pub reader: Option<crate::reader::ReaderView>,
    /// The viewer just closed and when, kept until it has faded out so the
    /// fade still has its pages to draw.
    pub pdf_retired: Option<(f64, crate::pdf::Viewer)>,
    /// Where each PDF read in this run was left, scroll and zoom, so it
    /// opens there again until Zeus quits.
    pdf_places: HashMap<PathBuf, (egui::Vec2, f32)>,
    /// A Markdown document from a chat, read in the app's own reader.
    pub markdown_viewer: Option<crate::markdown::Reader>,
    /// The reader just closed and when, kept until its card has flown home.
    pub markdown_retired: Option<(f64, crate::markdown::Reader)>,
    /// Windows of documents popped out of this one, oldest first.
    pub doc_windows: Vec<DocWindow>,
    /// The number the next document window, pane or tab takes.
    doc_window_next: u64,
    /// The document window used last, which takes the next document.
    pub(crate) doc_window_last: u64,
    /// The motion photo whose clip plays over it: its chat and message.
    pub motion_playing: Option<(ChatId, String)>,
    /// The sound sticker clicked while its sound was still downloading: it
    /// plays once the sound lands, unless clicked again first.
    sticker_sound_wanted: Option<(ChatId, String)>,
    /// Sticker currently shown large.
    pub sticker_view: Option<crate::image_preview::StickerPreview>,
    /// Photos and playable videos of the open chat, oldest first, as the viewer
    /// album lists them. Loaded when the viewer opens.
    pub viewer_media: Vec<crate::model::MediaItem>,
    /// Chat whose album `viewer_media` belongs to, so a late answer for another
    /// chat is dropped instead of shown.
    pub viewer_media_chat: Option<ChatId>,
    /// What each viewer item's download is doing, keyed by message id. The
    /// album reaches messages the transcript has not paged in, so their
    /// progress and their failure have nowhere else to live.
    pub viewer_media_state: HashMap<String, MediaState>,
    /// Message bodies registered for transcript copy formatting.
    pub copy_rows: std::sync::Arc<std::sync::Mutex<Vec<crate::transcript::Row>>>,
    /// Previous message-list rect used by the selection hook.
    pub selection_view: std::sync::Arc<std::sync::Mutex<Option<egui::Rect>>>,
    pub gif_query: String,
    pub gif_results: Vec<Gif>,
    /// Whether a GIF search is active.
    pub gif_pending: bool,
    pub gif_error: Option<GifError>,
    /// The list the sticker tab shows.
    pub sticker_shelf: StickerShelf,
    /// Text in the sticker search field.
    pub sticker_search: String,
    /// Emojis each listed sticker is tagged with.
    pub sticker_emojis: std::collections::HashMap<PathBuf, Vec<String>>,
    /// Listed stickers that play a sound, its track downloaded or not.
    pub sticker_sounds: std::collections::HashSet<PathBuf>,
    /// Text in the "New pack" field.
    pub sticker_pack_name: String,
    /// The picture being made into a sticker.
    pub sticker_draft: Option<crate::model::StickerDraft>,
    /// The creator's preview starts over from its trim on the next frame:
    /// a new source, or its sound starting.
    pub sticker_clock_reset: bool,
    /// The creator's sound preview while it loops with the picture: it
    /// starts over each time it ends, until stopped.
    sticker_preview_sound: Option<PathBuf>,
    /// The staged picture being cropped, while the cropper is open.
    pub picture_edit: Option<crate::model::PictureEdit>,
    /// A picture picked for a profile or group photo, while its round
    /// cropper is open.
    pub photo_crop: Option<crate::photo_crop::PhotoCrop>,
    /// The staged picture whose size was asked for, and whose cropper that
    /// answer may still open. A size that arrives for anything else has been
    /// overtaken by a cancellation or by another picture, and opening the
    /// cropper on it would take the window off whoever has it now.
    pub picture_inspecting: Option<AttachmentId>,
    /// Where the picture being written came from, by the attachment it will
    /// replace, so two edits in flight cannot swap their origins.
    pub picture_applying: std::collections::HashMap<AttachmentId, crate::model::PictureOrigin>,
    /// Where each cropped staged picture came from, by the attachment it
    /// replaced. Cropping it again starts from that original, and two pictures
    /// that happen to be written to the same file keep their own answer.
    pub picture_origins: std::collections::HashMap<AttachmentId, crate::model::PictureOrigin>,
    /// The pixels of a pasted picture being cropped again, keyed by the buffer
    /// they came from. Cropping a pasted picture leaves a file where the strip
    /// had the pixels, so the cropper has to draw from the buffer itself.
    pub picture_texture: Option<(usize, egui::TextureHandle)>,
    /// A pack shared in a chat, being viewed: the pack and its publisher.
    pub sticker_preview: Option<(StickerPack, String)>,
    /// Whether the viewed pack is still downloading.
    pub sticker_preview_pending: bool,
    /// A pack just created here, selected once the backend lists it.
    sticker_pack_created: Option<String>,
    /// The wheel step, and on Linux the touchpad's scale, glide and axis
    /// lock.
    pub(crate) scrolling: fastframe_scroll::Scrolling,
    /// Keeps a scroll gesture with the pane it began over.
    pub scroll_route: ScrollRoute,

    pub page: Page,
    pub dialog: Option<Dialog>,
    /// Places visited in this window, for the mouse's back and forward
    /// buttons. Cleared when the account on screen changes.
    nav_history: History,
    /// The two most recently opened chats in the account on screen, newest
    /// first. Ctrl+Tab toggles between them.
    recent_chats: Vec<ChatId>,
    /// Chat filter in the forwarding destination dialog.
    pub forward_search: String,
    /// Recipients chosen in the forwarding dialog, all chats of the account
    /// on screen, in the order they were picked.
    pub forward_recipients: Vec<ChatId>,
    /// Whether the forwarding dialog shows its recipients for confirmation.
    pub forward_reviewing: bool,
    /// How many recipients the forwarding dialog's messages may have.
    pub forward_limit: usize,
    /// The group name being typed in the group info dialog.
    pub group_name_edit: Option<String>,
    /// The group description being edited in the info panel.
    pub group_description_edit: Option<String>,
    /// The new-contact dialog's "Save to phone" box.
    pub new_contact_to_phone: bool,
    pub sidebar_visible: bool,
    /// The snow of the open chat while the festive look is on.
    pub(crate) snow: Option<Box<crate::ui::snow::Snow>>,
    /// Demo/test: keep this starred row's context menu open.
    #[cfg(any(test, feature = "demo"))]
    pub open_list_menu: Option<(ChatId, String)>,
    /// Name typed in the label manager.
    pub label_name: String,
    /// Colour the manager will use for the next label.
    pub label_color: String,
    /// Whether the label being made goes to the phone as a WhatsApp list.
    pub label_synced: bool,
    /// Label being renamed, with the name being typed.
    pub label_editing: Option<(String, String)>,
    /// Label the chat list shows; `None` shows every chat.
    pub label_filter: Option<String>,
    /// Chats opened from the Unread list, kept there until the filter changes.
    unread_kept: HashSet<ChatId>,
    pub toasts: Vec<Toast>,
    pub actions: Vec<Action>,
    /// Invalidates editor history when a composer closes and reopens before
    /// another frame, including a new session reusing the same account id.
    composer_undo_epoch: u64,
    /// Text a link put in the composer, with the chat it belongs to. Text the
    /// reader never changed is not their draft, so a chat they leave does not
    /// store it in place of the one they wrote.
    prefilled: Option<(ChatId, String)>,
    /// Actions queued by a backend event, applied on that account after the frame.
    deferred_account_actions: Vec<(AccountId, Action)>,
    /// Set while the events of an account that is not on screen are being
    /// applied: they update that account only, never the window's composer,
    /// dialogs, playback, or read state.
    events_hidden: bool,
    /// A newer release than this build, once GitHub has said so.
    pub update: Option<crate::updates::Release>,
    last_update_check: Option<Instant>,
    /// When the media caches were last cleaned up on their own; `None` runs
    /// the cleanup on the next frame.
    last_cache_prune: Option<Instant>,
    /// The check the reader asked for from Settings, and what it found.
    pub update_check: crate::updates::Check,
    /// The benchmark About runs, under way or with its results.
    pub benchmark: Option<crate::benchmark::Benchmark>,
    /// Whether About shows what sharing the benchmark's results would send.
    pub benchmark_share: bool,
    pub show_update: bool,
    pub update_download: crate::updates::DownloadState,
    pub update_support: Option<Result<crate::updates::Installation, String>>,
    update_inspecting: bool,
    pub update_arguments: Vec<String>,
    /// Whether to scroll the conversation to its newest message.
    pub scroll_to_bottom: bool,
    /// One-shot: an explicit jump (Ctrl+End, or the return-to-bottom button)
    /// must reach the bottom even while a message bubble retains keyboard
    /// focus, unlike `scroll_to_bottom` set for other reasons (opening a
    /// chat, sending a message), which still defers to that focus so it is
    /// not pulled out from under a keyboard-navigating reader.
    pub scroll_to_bottom_forced: bool,
    /// A pending page-relative scroll for the open chat, consumed by its
    /// message list on the next frame.
    pub scroll_page: Option<Scroll>,
    /// Whether the conversation was at the bottom last frame.
    pub at_bottom: bool,
    /// Message id to scroll into view.
    pub scroll_anchor: Option<String>,
    /// A message reached from a quote or a search result, which flashes
    /// once it is in view so the eye finds it.
    pub jump_highlight: Option<JumpHighlight>,
    pub focus_composer: bool,
    /// Puts the composer caret after the restored draft when focus returns.
    pub composer_caret_end: bool,
    pub focus_search: bool,
    /// What the Settings page is filtered by.
    pub settings_search: String,
    /// The settings category shown beside the list of them.
    pub settings_section: usize,
    pub focus_settings_search: bool,
    pub quit_requested: bool,
    pub window_focused: bool,
    /// A notification went out this frame: highlight the taskbar entry of a
    /// window that is open but not focused.
    wants_attention: bool,
    /// The live call, or the outcome of the one that just ended. One call at
    /// a time across every account: there is one microphone.
    pub call: Option<crate::calls::CallUpdate>,
    /// The account the call is on, which need not be the one on screen.
    pub call_account: Option<AccountId>,
    /// When a finished call's surface should disappear.
    call_surface_until: Option<Instant>,
    /// The microphones and speakers the call screen offers.
    pub call_devices: crate::calls::DeviceList,
    /// Whether the call screen shows its device pickers.
    pub call_devices_open: bool,
    /// The microphones Settings offers.
    pub microphones: crate::voice_input::DeviceScan,
    /// The microphone Settings is listening to, while its check runs.
    pub mic_check: Option<crate::voice_input::MicCheck>,
    /// The cameras Settings offers.
    pub cameras: crate::voice_input::DeviceScan,
    /// The camera Settings is looking through, while its preview is open.
    pub camera_check: Option<crate::camera_check::CameraCheck>,
    /// Settings' camera preview panel, the view's own.
    pub camera_preview: CameraPreview,
    /// Push to talk's key and button, and what the call was last told.
    pub push_to_talk: crate::voice_input::PushToTalk,
    /// Whether the full call screen is put aside so a chat can be read while
    /// the call runs. The call itself is untouched; a bar offers the way back.
    pub call_surface_hidden: bool,
    /// Whether the call surface has taken the whole screen. A window state:
    /// leaving it never touches the call, and a call that ends puts the
    /// window back itself.
    pub call_fullscreen: bool,
    /// The live call floating in a window of its own (picture in picture),
    /// drawn by `ui::call_pip`. `None` while it is not.
    pub call_pip: Option<CallPip>,
    /// Whether the main window had the focus at the last tick, so losing it
    /// over a video call's screen floats the call.
    call_pip_root_focused: Option<bool>,
    /// The incoming call the desktop was told about, so its notification can
    /// be taken back once it is answered or given up.
    call_notified: Option<u64>,
    /// The incoming call (by generation) whose notification may sound, so
    /// its ringtone plays: notifications on, a sound chosen, and a chat that
    /// is not muted, archived or locked.
    call_rings: Option<u64>,
    /// The incoming call (by generation) whose Accept was clicked. Answering
    /// takes seconds, and the call keeps ringing on screen until it is up, so
    /// Accept stays disabled meanwhile and a second click is not sent.
    call_answering: Option<u64>,
    /// The ringback and ringtone, played on the default output in the real
    /// app and only tracked in tests and demos.
    call_tones: crate::call_tones::Tones,
    /// The call the reader hung up or declined here: it left the screen at
    /// once, and the worker's last updates about it are not drawn again.
    call_dismissed: Option<u64>,
    /// Set when the reader hangs up a call still being placed, so the worker
    /// does not send its offer.
    call_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// When the call on screen was placed here, while the worker has not
    /// said anything about it yet.
    call_placed: Option<Instant>,
    /// A placed or linked call waiting for macOS to grant microphone or camera access.
    call_access: Option<calls::PendingCallAccess>,
    /// The newest camera preview and peer picture of a video call.
    pub call_local_frame: Option<std::sync::Arc<egui::ColorImage>>,
    pub call_remote_frame: Option<std::sync::Arc<egui::ColorImage>>,
    /// The textures those pictures are drawn through, updated in place rather
    /// than made afresh for every frame.
    pub call_local_texture: Option<CallTexture>,
    pub call_remote_texture: Option<CallTexture>,
    /// The newest picture of each group member whose video is arriving, by chat id, and the
    /// texture each is drawn through.
    pub call_member_frames: HashMap<String, std::sync::Arc<egui::ColorImage>>,
    pub call_member_textures: HashMap<String, CallTexture>,
    /// Whether ZapFast starts at login, when this installation supports it.
    pub start_with_system: Option<bool>,
    /// The read or change of the login item running on its thread.
    login_item: crate::autostart::LoginItem,
    /// Cross-thread window repaint handle.
    waker: Waker,
    tray: Option<fastframe_tray::Tray>,
    /// Sleep and wake as the system reports them. Tests and demo runs get a
    /// fixed one that reads nothing from the machine.
    power: fastframe_power::Power,
    /// Last observed `power.conditions().online`, so a false -> true recovery
    /// after sleep or a drop nudges every account to reconnect immediately.
    network_online: bool,
    /// The desktop portal's light or dark preference, which winit does not
    /// report on Linux. Tests and demo runs read none.
    #[cfg(target_os = "linux")]
    system_appearance: Option<crate::appearance::SystemAppearance>,
    /// Stands in for whether a panel shows the tray item, which tests cannot
    /// spawn.
    #[cfg(test)]
    test_tray_shown: Option<bool>,
    /// Stands in for the compositor raising the window, so tests never run
    /// its command line tool.
    #[cfg(test)]
    test_raised: bool,
    /// Whether the tray menu offers "Lock Zeus": whether an app lock
    /// password was set when it last changed.
    tray_lockable: bool,
    /// The unread level the tray icon shows (`util::tray_badge_level`).
    tray_badge: u32,
    /// Whether the app is running without a window.
    pub window_hidden: bool,
    /// Whether the window exists but nothing of it is on screen: minimized,
    /// fully covered by other windows, or hidden with the app (Cmd+H). The
    /// open chat is not being read then, so its messages notify.
    pub window_unseen: bool,
    /// Whether window close should keep the process running.
    pub hide_intent: bool,
    /// Whether a headless app should create a window.
    pub wants_show: bool,
    /// A hidden start whose tray item no panel shows yet waits until then
    /// for one to appear, and shows the window if none has (#429).
    tray_wait: Option<Instant>,
    /// Whether this session draws through Wayland, where a compositor ignores
    /// a programmatic focus or unminimize request and the window is closed and
    /// reopened instead.
    wayland: bool,
    /// Whether the current window close should reopen a fresh one at once
    /// (`Closed::Reopen`) rather than stop drawing.
    reopen: bool,
    /// Requests received from later launches.
    control_commands: Option<std::sync::Arc<std::sync::Mutex<Vec<ControlCommand>>>>,
    /// Chats and messages from clicked notifications.
    notification_opens: std::sync::Arc<std::sync::Mutex<Vec<crate::notify::NotificationTarget>>>,
    notifications: crate::notify::Notifications,
    /// Unread count on the taskbar icon, where the desktop reads it. `None`
    /// for demo and test runs, which must not touch the real taskbar.
    badge: Option<crate::notify::Badge>,
    /// The app lock: whether the window shows only the lock screen, the
    /// inactivity count, and the Settings password form.
    pub app_lock: crate::app_lock::AppLock,
    /// Spoken announcements for screen readers, emitted every frame.
    pub announcer: crate::announcer::Announcer,
    /// Whether "Connection lost" was announced, so the way back is announced
    /// too while the startup connection stays silent.
    announced_offline: bool,
    /// "Connecting" is spoken once per offline episode, not on every retry.
    announced_connecting: bool,
}

/// A message that flashes after a jump to it, as WhatsApp does.
#[derive(Clone, Debug, PartialEq)]
pub struct JumpHighlight {
    pub chat: ChatId,
    pub message: String,
    /// When the message came into view, in egui's input time; `None` until
    /// then.
    pub since: Option<f64>,
    /// Whether the view glides to the message. A jump from the pinned line
    /// cuts straight to it instead.
    pub glide: bool,
}

impl JumpHighlight {
    /// How long the flash lasts, in seconds.
    pub const DURATION: f64 = 2.0;

    pub fn new(chat: ChatId, message: String) -> Self {
        Self {
            chat,
            message,
            since: None,
            glide: true,
        }
    }

    /// A jump that lands on the message at once, without a glide.
    pub fn cut(chat: ChatId, message: String) -> Self {
        Self {
            glide: false,
            ..Self::new(chat, message)
        }
    }

    /// The flash's strength `elapsed` seconds after the message came into
    /// view: a quick rise, a hold, then a fade to nothing.
    pub fn strength(elapsed: f64) -> f32 {
        const RISE: f64 = 0.15;
        const HOLD: f64 = 0.9;
        let strength = if elapsed < 0.0 {
            0.0
        } else if elapsed < RISE {
            elapsed / RISE
        } else if elapsed < HOLD {
            1.0
        } else {
            1.0 - (elapsed - HOLD) / (Self::DURATION - HOLD)
        };
        strength.clamp(0.0, 1.0) as f32
    }
}

/// Attachments and their quote belong to one chat in one account.
#[derive(Default)]
pub(crate) struct AttachmentDraft {
    /// Kept with their names, so what is remembered about a picture survives
    /// a switch and cropping it again still starts from its original rather
    /// than from the crop that came out of it.
    pub(crate) pending: Vec<Staged>,
    pub(crate) view_once: bool,
    quoting: Option<crate::model::ReplyTarget>,
}

/// What the composer held when an edit of a sent message took its place:
/// the text, its mentions, and the attachments with the reply they carry.
#[derive(Default)]
struct EditStash {
    text: String,
    mentions: Vec<ComposerMention>,
    attachments: AttachmentDraft,
}

/// Localizes known number-lookup failures while preserving unknown failure details.
fn contact_failure_message(locale: crate::i18n::Locale, error: &str) -> String {
    match error {
        "Could not check the number. Please try again." => {
            crate::i18n::gettext(locale, "Could not check the number. Please try again.")
                .into_owned()
        }
        "This number is not on WhatsApp" => {
            crate::i18n::gettext(locale, "This number is not on WhatsApp").into_owned()
        }
        "Not connected to WhatsApp" => {
            crate::i18n::gettext(locale, "Not connected to WhatsApp").into_owned()
        }
        "Enter a valid international phone number" => {
            crate::i18n::gettext(locale, "Enter a valid international phone number").into_owned()
        }
        _ => error.to_owned(),
    }
}

/// Attachment pending in the composer.
pub enum Pending {
    /// Clipboard image as straight-alpha RGBA and optional preview.
    Picture {
        width: usize,
        height: usize,
        rgba: std::sync::Arc<Vec<u8>>,
        texture: Option<egui::TextureHandle>,
    },
    File(PathBuf),
    /// A file to send as a document with its own bytes, even a picture.
    Document(PathBuf),
}

/// What names a staged attachment. It is handed out when the attachment is
/// staged and never changes afterwards, so work that finishes later can say
/// which attachment it belongs to instead of which place in the strip it sat
/// in when the work started.
pub type AttachmentId = u64;

/// One attachment in the strip, with the identity it keeps while it is staged.
pub struct Staged {
    pub id: AttachmentId,
    pub item: Pending,
}

impl App {
    /// Stages an attachment and answers with the identity the backend names
    /// when it is done with it.
    pub fn stage(&mut self, item: Pending) -> AttachmentId {
        let id = self.next_attachment_id();
        self.pending.push(Staged { id, item });
        id
    }

    /// Whether exactly one staged photo can be sent with WhatsApp's view-once
    /// restriction. Documents and batches cannot carry this option.
    pub(crate) fn pending_supports_view_once(&self) -> bool {
        matches!(
            self.pending.as_slice(),
            [Staged {
                item: Pending::Picture { .. },
                ..
            }]
        ) || matches!(
            self.pending.as_slice(),
            [Staged { item: Pending::File(path), .. }]
                if Pending::is_view_once_photo_file(path)
        )
    }

    fn set_pending_view_once(&mut self, view_once: bool) {
        self.pending_view_once = view_once && self.pending_supports_view_once();
    }

    /// The identity for the next attachment, whether it lands in the composer
    /// or in a chat's draft.
    pub(crate) fn next_attachment_id(&mut self) -> AttachmentId {
        let id = self.next_pending_id;
        self.next_pending_id += 1;
        id
    }

    /// Where a staged attachment sits now, if it is still staged at all. Where
    /// it sits moves when another attachment is removed, so nothing holds on to
    /// the answer.
    pub fn staged_at(&self, id: AttachmentId) -> Option<usize> {
        self.pending.iter().position(|staged| staged.id == id)
    }

    /// Forgets what was remembered about attachments that are no longer staged,
    /// so neither map keeps an entry for every picture ever cropped, and a
    /// removed picture's original does not outlive it. Attachments waiting in
    /// a chat's draft are still kept, so what is remembered about them stays
    /// with them until that draft goes. What is remembered is shared by every
    /// account, while drafts are not, so all of them are looked at rather than
    /// the one on screen: a picture waiting in another account is still a
    /// picture, and coming back to it must still know where it came from.
    pub fn forget_unstaged_pictures(&mut self) {
        let mut live: Vec<AttachmentId> = self.pending.iter().map(|staged| staged.id).collect();
        for account in &self.accounts {
            for draft in account.attachment_drafts.values() {
                live.extend(draft.pending.iter().map(|staged| staged.id));
            }
        }
        // Attachments set aside while an edit holds the composer come back.
        if let Some(stash) = &self.edit_stash {
            live.extend(stash.attachments.pending.iter().map(|staged| staged.id));
        }
        self.picture_origins.retain(|id, _| live.contains(id));
        self.picture_applying.retain(|id, _| live.contains(id));
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// A display-name mention selected in the composer and captured with a send.
pub struct ComposerMention {
    id: String,
    name: String,
}

impl Pending {
    /// Whether the composer can preview the file as an image.
    pub fn is_picture_file(path: &std::path::Path) -> bool {
        mime_guess2::from_path(path)
            .first()
            .is_some_and(|mime| mime.type_() == "image")
    }

    /// Whether this file can be decoded and sent as a WhatsApp view-once photo.
    pub fn is_view_once_photo_file(path: &std::path::Path) -> bool {
        mime_guess2::from_path(path)
            .first_raw()
            .is_some_and(|mime| matches!(mime, "image/jpeg" | "image/png" | "image/webp"))
    }
}

/// Whether this session draws through Wayland, where a compositor ignores an
/// app's request to focus or unminimize one of its own windows: winit's
/// Wayland `focus_window` is a no-op and `set_minimized(false)` only warns.
/// Mirrors winit's own choice: Wayland when either variable is non-empty.
#[cfg(target_os = "linux")]
fn wayland_session() -> bool {
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
        .into_iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

/// Wayland is Linux-only; elsewhere a window focuses and restores normally.
#[cfg(not(target_os = "linux"))]
fn wayland_session() -> bool {
    false
}

/// The app outlives its window: closing it with "keep running" on hides
/// ZapFast, and the tray, a notification or another launch brings it back.
impl fastframe_shell::Resident for App {
    fn closed(&self) -> fastframe_shell::Closed {
        if self.quit_requested {
            fastframe_shell::Closed::Quit
        } else if self.reopen {
            // The window was closed only to make a fresh one, which is how a
            // Wayland session brings a minimized or covered window forward.
            fastframe_shell::Closed::Reopen
        } else if self.hide_intent {
            fastframe_shell::Closed::Hide
        } else {
            fastframe_shell::Closed::Quit
        }
    }

    fn window_gone(&mut self) {
        App::window_gone(self);
    }

    fn headless_frame(&mut self, ctx: &egui::Context) -> fastframe_shell::Headless {
        self.background_frame(ctx);
        self.check_tray_wait(Instant::now());
        if self.quit_requested {
            fastframe_shell::Headless::Quit
        } else if self.wants_show {
            fastframe_shell::Headless::Show
        } else {
            fastframe_shell::Headless::Wait
        }
    }

    /// Without a tray there is no way back to a hidden window, so show it.
    /// A tray item no panel shows yet may only be early: a start at login
    /// can beat the desktop's tray watcher (GNOME's AppIndicator extension
    /// loads after the session's autostart apps), so the window waits
    /// `TRAY_WAIT` for a panel before it shows.
    fn start_hidden(&mut self) -> bool {
        if !self.has_tray() || !self.settings.keep_running_in_background {
            return false;
        }
        if !self.tray_shown() {
            self.tray_wait = Some(Instant::now() + TRAY_WAIT);
        }
        App::start_hidden(self);
        true
    }

    fn shutdown(&mut self) {
        App::shutdown(self);
    }
}

/// How long a hidden start waits for a panel to show the tray item.
const TRAY_WAIT: Duration = Duration::from_secs(30);

/// How long quitting waits for the accounts' runtimes to finish their
/// work and disconnect.
const QUIT_WAIT: Duration = Duration::from_secs(10);

const TRAY_SHOW: &str = "show";
const TRAY_LOCK: &str = "lock";
const TRAY_QUIT: &str = "quit";
const TRAY_QUIT_COMPLETELY: &str = "quit-completely";

/// What a tray click asks for: a left click on Linux, or the menu's first
/// entry, toggles the window; a left click on Windows and a Dock click on
/// macOS show it. Clicking the macOS menu-bar icon opens its menu.
fn tray_action(event: fastframe_tray::Event, window_hidden: bool) -> Option<Action> {
    use fastframe_tray::Event;
    Some(match event {
        Event::Show => Action::ShowWindow,
        Event::Toggle | Event::Menu(TRAY_SHOW) if window_hidden => Action::ShowWindow,
        Event::Toggle | Event::Menu(TRAY_SHOW) => Action::HideWindow,
        Event::Menu(TRAY_LOCK) => Action::LockApp,
        Event::Menu(TRAY_QUIT) => Action::Quit,
        Event::Menu(TRAY_QUIT_COMPLETELY) => Action::QuitCompletely,
        Event::Menu(_) => return None,
    })
}

/// The tray item: ZapFast's icon, and a menu to show or hide the window,
/// to lock it while an app lock password is set, to quit to the tray, and to
/// quit completely. The title and the menu never name a chat, so they are safe
/// while locked.
///
/// "Lock Zeus" is always in the menu, hidden without a password;
/// `App::sync_tray` shows or hides it as the password is set or removed.
fn tray_config(lockable: bool) -> fastframe_tray::Config {
    use fastframe_tray::MenuItem;
    fastframe_tray::Config {
        id: crate::brand::ID,
        title: "Zeus".into(),
        icon: crate::util::app_icon_rgba,
        template_icon: Some(crate::util::tray_template_rgba),
        // The icon changes with the unread count, which a host that has the
        // installed icon's name would draw instead.
        themed_icon: false,
        menu: vec![
            MenuItem::action(TRAY_SHOW, "Show or hide Zeus"),
            MenuItem::action(TRAY_LOCK, "Lock Zeus").visible(lockable),
            MenuItem::Separator,
            MenuItem::action(TRAY_QUIT, "Quit"),
            MenuItem::action(TRAY_QUIT_COMPLETELY, "Quit completely"),
        ],
    }
}

/// Process-level app services.
#[derive(Clone, Copy, Debug)]
pub struct AppOptions {
    /// Registers the system-tray item.
    pub tray: bool,
}

impl Default for AppOptions {
    fn default() -> Self {
        Self { tray: true }
    }
}

impl std::ops::Deref for App {
    type Target = Account;

    fn deref(&self) -> &Account {
        &self.accounts[self.active]
    }
}

impl std::ops::DerefMut for App {
    fn deref_mut(&mut self) -> &mut Account {
        &mut self.accounts[self.active]
    }
}

impl App {
    pub fn new(
        waker: &Waker,
        dirs: AppDirs,
        mut settings: Settings,
        options: AppOptions,
    ) -> std::io::Result<Self> {
        // A proxy sign-in moves out of settings.json into the OS keyring, and
        // the file is written again without it.
        let proxy_keyring = crate::proxy::Keyring::for_profile(&dirs.config);
        if settings.load_proxy_credentials(&proxy_keyring)
            && let Err(error) = settings.save(&dirs.settings_file())
        {
            log::warn!("could not remove the proxy sign-in from the settings file: {error}");
        }
        crate::proxy::configure(&settings.proxy_url());
        let mut roster = AccountRoster::load(&dirs.accounts_file())?;
        if roster.order.is_empty() {
            roster = AccountRoster::default();
        }
        let mut accounts = Vec::new();
        for id in &roster.order {
            let Some(id) = AccountId::parse(id) else {
                continue;
            };
            accounts.push(Account::spawn(&dirs, id, &settings, waker)?);
        }
        if accounts.is_empty() {
            accounts.push(Account::spawn(&dirs, AccountId::first(), &settings, waker)?);
            roster = AccountRoster::default();
        }
        let active = roster
            .order
            .iter()
            .position(|id| id == &roster.active)
            .unwrap_or(0)
            .min(accounts.len() - 1);
        let mut app = Self::with_accounts(dirs, settings, roster, accounts, active, waker.clone());
        app.proxy_keyring = proxy_keyring;
        app.pauses_media = true;
        app.call_tones = crate::call_tones::Tones::new(true);
        app.badge = Some(crate::notify::Badge::new(fastframe_desktop::desktop_entry(
            crate::brand::ID,
        )));
        app.custom_themes
            .enable_desktop_themes(crate::theme::DESKTOP_THEMES);
        app.load_custom_themes();
        // Reading the desktop's font settings may wait on D-Bus; keep it off
        // the first frame.
        let text_waker = waker.clone();
        std::thread::Builder::new()
            .name("text-rendering".into())
            .spawn(move || crate::theme::follow_text_rendering(move || text_waker.wake()))
            .ok();
        let power_waker = waker.clone();
        app.power = fastframe_power::Power::spawn(move || power_waker.wake());
        app.network_online = app.power.conditions().online;
        #[cfg(target_os = "linux")]
        {
            let appearance_waker = waker.clone();
            app.system_appearance = Some(crate::appearance::SystemAppearance::spawn(move || {
                appearance_waker.wake()
            }));
        }
        if options.tray {
            let waker = waker.clone();
            app.tray =
                fastframe_tray::Tray::spawn(tray_config(app.tray_lockable), move || waker.wake());
        }
        // The clock preference may wait on the desktop portal on Linux; keep
        // it off the first frame.
        std::thread::Builder::new()
            .name("clock-format".into())
            .spawn(|| {
                crate::util::twelve_hour_clock();
            })
            .ok();
        let folder = app.settings.download_folder.clone();
        app.send_call_input();
        for account in &app.accounts {
            account
                .backend
                .send(Command::SetDownloadFolder(folder.clone()));
            account.backend.send(Command::SetKeepChatsArchived(
                app.settings.keep_chats_archived,
            ));
        }
        app.send_scheduled_setting();
        let login_waker = waker.clone();
        app.login_item.read(move || login_waker.wake());
        let _ = app.roster.save_to(&app.files, &app.dirs.accounts_file());
        Ok(app)
    }

    /// Single-instance guard used by later launches.
    pub fn set_remote_control(&mut self, guard: &Guard) {
        self.control_commands = Some(guard.commands());
    }

    /// Creates a disconnected app and event sender for demos and tests.
    pub fn headless(dirs: AppDirs, settings: Settings) -> (Self, std::sync::mpsc::Sender<Event>) {
        let (account, events) = Account::detached(
            &dirs,
            AccountId::first(),
            crate::settings::AccountSettings::from_legacy(&settings),
        )
        .expect("test account folders");
        let roster = AccountRoster {
            active: account.id.0.clone(),
            ..AccountRoster::default()
        };
        let app = Self::with_accounts(dirs, settings, roster, vec![account], 0, Waker::default());
        (app, events)
    }

    /// Starts without a window (`--start-hidden`). The link and the archive
    /// start now: they otherwise wait for a first frame, which a hidden start
    /// only draws once the tray or another launch shows the window.
    pub fn start_hidden(&mut self) {
        self.hide_intent = true;
        // No window will attach the tray, which makes the macOS item; make
        // it now without bringing ZapFast forward.
        if let Some(tray) = &mut self.tray {
            tray.create_item();
        }
        for account in &mut self.accounts {
            if let Some(startup) = account.backend.take_startup() {
                let _ = startup.send(());
            }
        }
    }

    #[cfg_attr(not(test), expect(dead_code))]
    fn with_backend(dirs: AppDirs, settings: Settings, backend: Backend, waker: Waker) -> Self {
        let (account, _) = {
            let id = AccountId::first();
            let account_dirs = dirs.account(&id);
            let _ = account_dirs.ensure();
            (
                Account::new(
                    id,
                    account_dirs,
                    crate::settings::AccountSettings::from_legacy(&settings),
                    backend,
                ),
                (),
            )
        };
        let roster = AccountRoster {
            active: account.id.0.clone(),
            ..AccountRoster::default()
        };
        Self::with_accounts(dirs, settings, roster, vec![account], 0, waker)
    }

    fn with_accounts(
        dirs: AppDirs,
        settings: Settings,
        roster: AccountRoster,
        mut accounts: Vec<Account>,
        active: usize,
        waker: Waker,
    ) -> Self {
        // Each account still remembers its last chat. A fresh start opens
        // one only when asked; the default is the list with no chat.
        if !settings.restore_last_chat {
            for account in &mut accounts {
                account.open_chat = None;
            }
        }
        // Until the window says, a theme that follows the system starts dark.
        let palette = settings.palette(settings.mode != crate::chat_themes::Mode::Light);
        let locale = crate::i18n::resolve(settings.interface_language);
        // With a password set, ZapFast starts locked.
        let app_lock = crate::app_lock::AppLock::new(settings.app_lock_hash.is_some());
        let tray_lockable = settings.app_lock_hash.is_some();
        let mut app = Self {
            dirs,
            settings,
            locale,
            settings_dirty: false,
            last_settings_save: Instant::now(),
            proxy_keyring: crate::proxy::Keyring::unavailable(),
            files: fastframe_file::Writer::new(),
            clipboard_reader: ClipboardReader::default(),
            roster,
            accounts,
            active,
            adding_account: false,
            setup_step: crate::ui::setup::Step::default(),
            account_before_adding: None,
            account_menu: false,
            palette,
            custom_themes: theme::Catalog::default(),
            applied_dark: None,
            theme_transition: fastframe_theme::Transition::default(),
            theme_reveal: crate::theme_reveal::Reveal::default(),
            reveal_theme_changes: !cfg!(test),
            zoom_applied: false,
            atlas_watch: AtlasWatch::default(),
            #[cfg(target_os = "macos")]
            gpu_idle: crate::gpu_idle::GpuIdle::default(),
            wallpaper_image: crate::wallpaper::CustomImage::default(),
            scroll_chats_to_top: false,
            stale_images: Vec::new(),
            stale_avatars: Vec::new(),
            removed_avatars: Vec::new(),
            viewer_picture: None,
            composer: String::new(),
            composer_preview: None,
            preview_typed_at: None,
            preview_seen: None,
            preview_staged: false,
            composer_mentions: Vec::new(),
            emoji_start: None,
            emoji_selected: 0,
            mention_start: None,
            mention_selected: 0,
            reply_to: None,
            editing: None,
            edit_stash: None,
            unsent_voice: None,
            composing: false,
            last_keystroke: None,
            chat_search_open: false,
            info: None,
            info_media: None,
            info_media_pending: false,
            info_media_stale: false,
            info_textures: HashSet::new(),
            info_uris: Vec::new(),
            info_released: Vec::new(),
            info_media_request: 0,
            info_media_failed: false,
            info_members: None,
            info_invite: None,
            info_focus: None,
            chat_search: String::new(),
            chat_search_hits: Vec::new(),
            chat_search_truncated: false,
            chat_search_pending: false,
            chat_search_send_at: None,
            search_send_at: None,
            chat_search_selected: None,
            chat_search_day: None,
            chat_search_month: crate::util::today(),
            chat_search_calendar: false,
            focus_chat_search: false,
            locked_folder: false,
            chat_lock_session: None,
            chat_lock_entry: String::new(),
            chat_lock_confirm: String::new(),
            chat_lock_error: false,
            new_chat_search: String::new(),
            chat_lock_check: Default::default(),
            message_receipts: None,
            receipts_watch: None,
            invite: None,
            unread_divider: None,
            selection: None,
            selection_anchor: None,
            sweep: None,
            dropping: false,
            paste_keys: PasteKeys::default(),
            picker: None,
            pop_out: None,
            bubbles: Bubbles::default(),
            picker_anchor: None,
            picker_search: String::new(),
            picker_recent: None,
            picker_focus: false,
            reaction_target: None,
            reaction_anchor: None,
            reaction_beside_menu: false,
            open_message_menu: None,
            #[cfg(any(test, feature = "demo"))]
            open_chat_menu: None,
            #[cfg(any(test, feature = "demo"))]
            demo_carry: None,
            #[cfg(any(test, feature = "demo"))]
            demo_popup: None,
            demo_pdf_search: None,
            demo_pdf_selection: None,
            #[cfg(any(test, feature = "demo"))]
            open_header_menu: None,
            #[cfg(any(test, feature = "demo"))]
            open_member_menu: None,
            #[cfg(any(test, feature = "demo"))]
            open_selection_delete_menu: false,
            emoji_jump: None,
            pending: Vec::new(),
            pending_view_once: false,
            next_pending_id: 0,
            composer_tools_open: false,
            demo_spelling_menu: false,
            player: Player::new(waker.clone()),
            video: crate::video::Player::new(waker.clone()),
            video_chat: None,
            video_wanted: None,
            voice_chat: None,
            voice_clip_chat: None,
            voice_wanted: None,
            recording: None,
            media_hold: None,
            pauses_media: false,
            image_preview: None,
            pdf_viewer: None,
            reader: None,
            pdf_retired: None,
            pdf_places: HashMap::new(),
            markdown_viewer: None,
            markdown_retired: None,
            doc_windows: Vec::new(),
            doc_window_next: 1,
            doc_window_last: 0,
            motion_playing: None,
            sticker_sound_wanted: None,
            sticker_view: None,
            viewer_media: Vec::new(),
            viewer_media_chat: None,
            viewer_media_state: HashMap::new(),
            copy_rows: Default::default(),
            selection_view: Default::default(),
            gif_query: String::new(),
            gif_results: Vec::new(),
            gif_pending: false,
            gif_error: None,
            sticker_shelf: StickerShelf::default(),
            sticker_search: String::new(),
            sticker_emojis: std::collections::HashMap::new(),
            sticker_sounds: std::collections::HashSet::new(),
            sticker_pack_name: String::new(),
            sticker_pack_created: None,
            sticker_preview: None,
            sticker_preview_pending: false,
            sticker_draft: None,
            sticker_clock_reset: false,
            sticker_preview_sound: None,
            picture_edit: None,
            photo_crop: None,
            picture_inspecting: None,
            picture_applying: Default::default(),
            picture_origins: Default::default(),
            picture_texture: None,
            scrolling: fastframe_scroll::Scrolling::default(),
            scroll_route: ScrollRoute::default(),
            page: Page::Chats,
            dialog: None,
            nav_history: History::default(),
            recent_chats: Vec::new(),
            forward_search: String::new(),
            forward_recipients: Vec::new(),
            forward_reviewing: false,
            forward_limit: crate::model::FORWARD_LIMIT,
            group_name_edit: None,
            group_description_edit: None,
            new_contact_to_phone: true,
            sidebar_visible: true,
            snow: None,
            #[cfg(any(test, feature = "demo"))]
            open_list_menu: None,
            label_name: String::new(),
            label_color: crate::archive::DEFAULT_COLOR.to_owned(),
            label_synced: true,
            label_editing: None,
            label_filter: None,
            unread_kept: HashSet::new(),
            toasts: Vec::new(),
            actions: Vec::new(),
            composer_undo_epoch: 0,
            prefilled: None,
            deferred_account_actions: Vec::new(),
            events_hidden: false,
            update: None,
            last_update_check: None,
            last_cache_prune: None,
            update_check: crate::updates::Check::default(),
            benchmark: None,
            benchmark_share: false,
            show_update: false,
            update_download: Default::default(),
            update_support: None,
            update_inspecting: false,
            update_arguments: Vec::new(),
            scroll_to_bottom: true,
            scroll_to_bottom_forced: false,
            scroll_page: None,
            at_bottom: true,
            scroll_anchor: None,
            jump_highlight: None,
            focus_composer: false,
            composer_caret_end: false,
            focus_search: false,
            settings_search: String::new(),
            settings_section: 0,
            focus_settings_search: false,
            quit_requested: false,
            window_focused: false,
            wants_attention: false,
            call: None,
            call_account: None,
            call_surface_until: None,
            call_devices: crate::calls::DeviceList::default(),
            call_devices_open: false,
            microphones: crate::voice_input::DeviceScan::default(),
            mic_check: None,
            cameras: crate::voice_input::DeviceScan::default(),
            camera_check: None,
            camera_preview: CameraPreview::default(),
            push_to_talk: crate::voice_input::PushToTalk::default(),
            call_surface_hidden: false,
            call_fullscreen: false,
            call_pip: None,
            call_pip_root_focused: None,
            call_notified: None,
            call_rings: None,
            call_answering: None,
            call_tones: Default::default(),
            call_dismissed: None,
            call_cancel: None,
            call_placed: None,
            call_access: None,
            call_local_frame: None,
            call_remote_frame: None,
            call_local_texture: None,
            call_remote_texture: None,
            call_member_frames: HashMap::new(),
            call_member_textures: HashMap::new(),
            start_with_system: None,
            login_item: Default::default(),
            waker,
            tray: None,
            power: fastframe_power::Power::fixed(Default::default()),
            network_online: true,
            #[cfg(target_os = "linux")]
            system_appearance: None,
            #[cfg(test)]
            test_tray_shown: None,
            #[cfg(test)]
            test_raised: false,
            tray_lockable,
            tray_badge: 0,
            window_hidden: false,
            window_unseen: false,
            hide_intent: false,
            wants_show: false,
            tray_wait: None,
            wayland: wayland_session(),
            reopen: false,
            control_commands: None,
            notification_opens: Default::default(),
            notifications: Default::default(),
            badge: None,
            app_lock,
            announcer: Default::default(),
            announced_offline: false,
            announced_connecting: false,
        };
        // A hand-edited speed snaps to a supported one, so a speed control
        // always shows the speed that plays.
        app.settings.voice_speed = app.player.set_speed(app.settings.voice_speed);
        // The chip comes back with its account; a label is the window's.
        app.label_filter = app.remembered_label();
        app
    }

    pub fn account(&self) -> &Account {
        &self.accounts[self.active]
    }

    pub fn account_mut(&mut self) -> &mut Account {
        &mut self.accounts[self.active]
    }

    pub fn any_linked(&self) -> bool {
        self.accounts.iter().any(Account::is_linked)
    }

    /// Whether more than one number is (or is being) linked here, so the
    /// window names which one it shows.
    pub fn has_several_accounts(&self) -> bool {
        self.accounts.len() >= 2
    }

    /// Unread chats across every account, for the taskbar and the tray.
    pub fn unread_chat_count_everywhere(&self) -> u32 {
        self.accounts
            .iter()
            .map(Account::unread_chat_count)
            .fold(0, u32::saturating_add)
    }

    /// The unread chat count the app's icons wear (taskbar, Dock and tray):
    /// unread chats in the accounts whose desktop notifications are on. An
    /// account with them off adds nothing, so with every account quiet the
    /// icons carry no badge at all.
    pub fn icon_badge_count(&self) -> u32 {
        self.accounts
            .iter()
            .filter(|account| account.settings.notifications)
            .map(Account::unread_chat_count)
            .fold(0, u32::saturating_add)
    }

    /// Unread chats in the accounts that are not on screen, for the mark on
    /// the account switcher.
    pub fn unread_chat_count_elsewhere(&self) -> u32 {
        self.accounts
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != self.active)
            .map(|(_, account)| account.unread_chat_count())
            .fold(0, u32::saturating_add)
    }

    fn save_roster(&mut self) {
        self.roster.active = self.account().id.0.clone();
        self.roster.order = self
            .accounts
            .iter()
            .map(|account| account.id.0.clone())
            .collect();
        if let Err(error) = self.roster.save_to(&self.files, &self.dirs.accounts_file()) {
            log::warn!("could not save accounts.json: {error}");
        }
    }

    /// Text a link put in the composer, and the reader never changed. It is
    /// not their unsent text, so no path that saves the composer may keep it:
    /// the draft they wrote stays theirs.
    fn is_untouched_prefill(&self, chat: &str, text: &str) -> bool {
        self.prefilled
            .as_ref()
            .is_some_and(|(prefilled_chat, prefilled)| prefilled_chat == chat && prefilled == text)
    }

    /// Parks the current account's text, mentions and attachments before switching accounts.
    fn park_composer(&mut self) {
        if let Some(previous) = self.open_chat.clone() {
            // An unfinished edit is dropped; the draft it set aside is kept.
            self.end_edit();
            self.save_attachment_draft(&previous);
            let draft = std::mem::take(&mut self.composer);
            if self.is_untouched_prefill(&previous, &draft) {
                // A link's text is not the reader's, so the draft they wrote
                // stays exactly as it was.
                self.composer_mentions.clear();
            } else if draft.trim().is_empty() {
                self.drafts.remove(&previous);
                self.draft_mentions.remove(&previous);
                self.composer_mentions.clear();
            } else {
                let mentions = std::mem::take(&mut self.composer_mentions);
                self.drafts.insert(previous.clone(), draft);
                self.draft_times
                    .insert(previous.clone(), crate::util::now());
                self.draft_mentions.insert(previous.clone(), mentions);
            }
            self.stop_composing(&previous);
            let text = self.drafts.get(&previous).map_or("", String::as_str);
            self.store_draft(&previous, text);
        }
        self.picker = None;
        self.pending.clear();
        self.pending_view_once = false;
        self.forget_unstaged_pictures();
        self.reply_to = None;
        self.editing = None;
        self.recording = None;
        self.emoji_start = None;
        self.mention_start = None;
    }

    /// Restores the active account's remembered chat draft into the window composer.
    fn restore_composer(&mut self) {
        // Whatever the composer held is not a link's text any more.
        self.prefilled = None;
        if let Some(id) = self.open_chat.clone() {
            self.open_draft_priority = self.parked_draft(&id);
            self.composer = self.drafts.remove(&id).unwrap_or_default();
            self.composer_caret_end = !self.composer.is_empty();
            self.composer_mentions = self.draft_mentions.remove(&id).unwrap_or_default();
            let attachments = self.attachment_drafts.remove(&id).unwrap_or_default();
            self.pending = attachments.pending;
            self.pending_view_once = attachments.view_once;
            self.reply_to = attachments.quoting;
        } else {
            self.composer.clear();
            self.composer_mentions.clear();
            self.pending_view_once = false;
        }
        self.focus_composer = self.open_chat.is_some();
    }

    fn switch_account(&mut self, id: &AccountId) {
        let Some(index) = self.accounts.iter().position(|account| &account.id == id) else {
            return;
        };
        if index == self.active {
            return;
        }
        // An account left before it was linked was never really added.
        let abandoned =
            (self.adding_account && !self.is_linked()).then(|| self.account().id.clone());
        self.park_composer();
        self.clear_account_ui();
        self.active = index;
        self.adding_account = false;
        if let Some(abandoned) = abandoned {
            self.remove_account(abandoned);
        }
        self.restore_composer();
        // Labels belong to their account: show the one this account showed.
        self.label_filter = self.remembered_label();
        // The Calls tab stays open on the other account's calls.
        if self.page == Page::Calls {
            self.backend.send(Command::LoadCallLog);
        } else {
            self.page = Page::Chats;
        }
        self.save_roster();
        self.wallpaper_image.reload();
        self.report_presence();
        // Chats belong to the account that owns them; another account's chat
        // cannot be restored into this one.
        self.nav_history.clear();
    }

    /// Drops App-owned pointers into the previous account's chats and media.
    fn clear_account_ui(&mut self) {
        self.recent_chats.clear();
        self.invalidate_composer_undo();
        // The pop-out and the bubbles show the previous account's chats.
        self.pop_out = None;
        self.bubbles.clear();
        self.forward_recipients.clear();
        self.forward_reviewing = false;
        // The locked folder and the picker show the previous account's chats
        // and stickers.
        if self.locked_folder {
            self.close_locked_folder();
        }
        self.sticker_shelf = StickerShelf::default();
        self.sticker_emojis.clear();
        self.sticker_pack_created = None;
        self.account_menu = false;
        // The info panel shows the previous account's chat and its listing.
        self.close_info();
        self.chat_search_open = false;
        self.chat_search.clear();
        self.chat_search_hits.clear();
        self.chat_search_selected = None;
        self.chat_search_pending = false;
        self.selection = None;
        self.selection_anchor = None;
        self.sweep = None;
        self.reply_to = None;
        self.editing = None;
        self.reaction_target = None;
        self.reaction_anchor = None;
        self.picker = None;
        self.pending.clear();
        self.pending_view_once = false;
        self.forget_unstaged_pictures();
        self.invite = None;
        self.message_receipts = None;
        self.receipts_watch = None;
        self.unread_divider = None;
        self.scroll_anchor = None;
        self.dialog = None;
        self.player.stop();
        self.video.stop();
        self.video_chat = None;
        self.video_wanted = None;
        self.motion_playing = None;
        self.voice_chat = None;
        self.voice_clip_chat = None;
        self.voice_wanted = None;
        self.recording = None;
        self.image_preview = None;
        self.pdf_viewer = None;
        self.close_documents(|_| true);
        self.viewer_media.clear();
        self.viewer_media_chat = None;
        self.viewer_media_state.clear();
        // The offline episode announced was the previous account's link.
        self.announced_offline = false;
        self.announced_connecting = false;
        // Messages and typing spoken for the previous account are not
        // left readable in the tree.
        self.announcer.forget_private();
    }

    fn add_account(&mut self) {
        let id = self.roster.allocate();
        let account = if self
            .accounts
            .iter()
            .all(|account| account.backend.is_offline())
        {
            match Account::detached(&self.dirs, id, crate::settings::AccountSettings::default()) {
                Ok((account, _)) => account,
                Err(error) => {
                    self.toast_error(format!("Could not add an account: {error}"));
                    return;
                }
            }
        } else {
            match Account::spawn(&self.dirs, id, &self.settings, &self.waker) {
                Ok(account) => account,
                Err(error) => {
                    self.toast_error(format!("Could not add an account: {error}"));
                    return;
                }
            }
        };
        account.backend.send(self.call_input());
        account.backend.send(Command::SetDownloadFolder(
            self.settings.download_folder.clone(),
        ));
        account.backend.send(Command::SetKeepChatsArchived(
            self.settings.keep_chats_archived,
        ));
        account.backend.send(Command::SetScheduledMessages(
            self.settings.scheduled_messages,
        ));
        self.account_before_adding = Some(self.account().id.clone());
        self.park_composer();
        self.clear_account_ui();
        self.accounts.push(account);
        self.active = self.accounts.len() - 1;
        self.adding_account = true;
        self.page = Page::Chats;
        self.restore_composer();
        self.save_roster();
        self.report_presence();
        self.nav_history.clear();
    }

    /// Unlinks an account and, once its backend has stopped, deletes its
    /// folders. The last account is only unlinked: the window always shows
    /// one, even if it is waiting to be linked.
    fn remove_account(&mut self, id: AccountId) {
        let Some(index) = self.accounts.iter().position(|account| account.id == id) else {
            return;
        };
        if self.accounts.len() <= 1 {
            self.accounts[index].backend.send(Command::Unlink);
            return;
        }
        self.accounts[index].backend.send(Command::RemoveAccount);
    }

    fn finish_removed(&mut self, index: usize) {
        if self.accounts.len() <= 1 {
            // Another removal got there first. Keep this one listed and
            // linkable instead of leaving the window on a stopped backend.
            self.accounts[index].backend.send(Command::Unlink);
            return;
        }
        let removing_active = index == self.active;
        if removing_active {
            self.park_composer();
            self.clear_account_ui();
        }
        self.accounts[index].backend.shutdown();
        // The backend ends its call on the way out; the surface goes with it.
        let removed = self.accounts[index].id.clone();
        self.forget_call_of(&removed);
        let dirs = self.accounts[index].dirs.clone();
        // The key outlives the archive only by mistake: forget it once the
        // archive is gone, never before.
        let key = crate::archive::archive_key_identity(&dirs.archive_db()).ok();
        let state_error = std::fs::remove_dir_all(&dirs.state).err();
        let cache_error = std::fs::remove_dir_all(&dirs.cache)
            .err()
            .filter(|error| error.kind() != std::io::ErrorKind::NotFound);
        if let Some(identity) = key
            && !dirs.archive_db().exists()
            && cfg!(not(test))
            && let Err(error) = crate::archive::forget_archive_key(&identity)
        {
            log::warn!("could not delete a removed account's archive key: {error:#}");
        }
        self.accounts.remove(index);
        if index < self.active {
            self.active -= 1;
        } else if self.active >= self.accounts.len() {
            self.active = self.accounts.len() - 1;
        }
        if removing_active {
            self.adding_account = false;
            self.restore_composer();
            self.page = Page::Chats;
            self.wallpaper_image.reload();
            self.nav_history.clear();
        }
        self.save_roster();
        self.report_presence();
        if let Some(error) = state_error.or(cache_error) {
            let message =
                crate::i18n::gettext(self.locale, "Could not delete the removed account's files");
            self.toast_error(format!("{message}: {error}"));
        }
    }

    /// Updates the linked app while no window exists.
    pub fn window_gone(&mut self) {
        // Its window goes with the main one.
        self.pop_out = None;
        self.flush_open_draft();
        self.clear_chat_lock_entry();
        if self.dialog == Some(Dialog::UnlockLockedChats) {
            self.dialog = None;
        }
        if self.locked_folder || self.secret_code_matched() {
            self.close_locked_folder();
            self.search.clear();
            self.search_hits.clear();
        }
        self.trim_open_conversations();
        self.window_hidden = true;
        self.window_focused = false;
        let hiding = self.hide_intent;
        self.hide_intent = false;
        self.wants_show = false;
        // Quit and Close Window with background mode on leave the Dock on
        // macOS. The process stays linked in the menu-bar tray instead.
        if hiding {
            fastframe_dock::set_dock_icon_visible(false);
        }
        // The window is gone with the full screen it was in; a new one starts
        // at its normal size.
        self.call_fullscreen = false;
        // The floating call window is a viewport of the old window and went
        // with it; a new window starts without one.
        self.call_pip = None;
        self.call_pip_root_focused = None;
        // Wayland's clipboard belongs to the client that made the selection,
        // and this one stops answering for it with its window: eframe keeps
        // the event loop for the next window without dispatching it, so other
        // apps would wait for their own timeout on a paste. Hand the text to
        // a source that keeps serving it (see `crate::clipboard`).
        #[cfg(target_os = "linux")]
        if let Some(clipboard) = self.clipboard_reader.wayland.take() {
            crate::clipboard::keep_after_window(clipboard);
        }
    }

    /// The part of the festive season on show: `None` out of season or with
    /// the look off in Settings.
    pub fn festive(&self) -> Option<crate::festive::Season> {
        crate::festive::season().filter(|_| self.settings.festive)
    }

    /// What the conversation shows behind its bubbles, for the chat and the
    /// wallpaper preview alike.
    pub fn wallpaper(&self) -> crate::wallpaper::Look {
        let mut color = self.settings.wallpaper_background(&self.palette);
        if self.palette.vibrant() {
            color = self.palette.vibrant_chat(color);
        }
        crate::wallpaper::Look {
            color,
            // Messages draws its conversations on a plain background.
            doodles: self.settings.show_wallpaper
                && self.palette.look != crate::theme::BubbleStyle::Messages,
            // Doodles someone picked stay theirs.
            style: match self.settings.doodle_style {
                crate::settings::DoodleStyle::Classic if self.festive().is_some() => {
                    crate::settings::DoodleStyle::Festive
                }
                style => style,
            },
            intensity: self.settings.doodle_intensity,
            density: self.settings.doodle_density,
            accent: crate::wallpaper::doodle_accent(
                self.settings.doodle_color,
                self.settings.doodle_custom,
                self.palette.accent,
                self.palette.dark,
            ),
            whatsapp: self.palette.whatsapp,
            image: self
                .wallpaper_path()
                .is_some()
                .then(|| self.wallpaper_image.ready())
                .flatten(),
        }
    }

    /// The wallpaper picture on screen: the open chat's own, else the
    /// account's. One is decoded at a time, so a split's other pane shows
    /// the open chat's too.
    pub fn wallpaper_path(&self) -> Option<&std::path::Path> {
        let settings = &self.account().settings;
        self.open_chat
            .as_deref()
            .and_then(|chat| settings.chat_wallpapers.get(chat))
            .or(settings.wallpaper_image.as_ref())
            .map(std::path::PathBuf::as_path)
    }

    /// Whether window close keeps the app in the tray.
    pub fn hides_to_tray(&self) -> bool {
        self.tray_shown() && self.settings.keep_running_in_background
    }

    /// Asks the compositor to bring the existing window forward, which niri
    /// can do on Wayland; see [`fastframe_shell::window::raise_on_compositor`].
    fn raise_on_compositor(&self) -> bool {
        #[cfg(test)]
        return self.test_raised;
        #[cfg(not(test))]
        fastframe_shell::window::raise_on_compositor()
    }

    /// Whether a panel shows the tray item now, so a hidden window can be
    /// brought back from it. On Linux the item exists before a panel shows
    /// it (ZapFast started at login before the panel), and on a desktop
    /// without one it never is.
    fn tray_shown(&self) -> bool {
        #[cfg(test)]
        if let Some(shown) = self.test_tray_shown {
            return shown;
        }
        self.tray
            .as_ref()
            .is_some_and(fastframe_tray::Tray::is_shown)
    }

    /// Whether there is a tray item at all, shown by a panel or not.
    fn has_tray(&self) -> bool {
        #[cfg(test)]
        if self.test_tray_shown.is_some() {
            return true;
        }
        self.tray.is_some()
    }

    /// Ends a hidden start's wait for a panel: a panel showing the tray item
    /// keeps the window hidden, and none by the deadline shows it, since
    /// nothing else could bring it back.
    fn check_tray_wait(&mut self, now: Instant) {
        let Some(deadline) = self.tray_wait else {
            return;
        };
        if self.tray_shown() {
            self.tray_wait = None;
        } else if now >= deadline {
            log::info!("no panel showed the tray item; showing the window");
            self.tray_wait = None;
            self.wants_show = true;
        }
    }

    fn handle_tray(&mut self) {
        self.sync_tray();
        let Some(events) = self.tray.as_ref().map(fastframe_tray::Tray::events) else {
            return;
        };
        let hidden = self.window_hidden;
        self.actions.extend(
            events
                .into_iter()
                .filter_map(|event| tray_action(event, hidden)),
        );
    }

    /// Offers "Lock Zeus" in the tray exactly while an app lock password
    /// is set, so setting or removing one changes the menu at once.
    fn sync_tray(&mut self) {
        let lockable = self.settings.app_lock_hash.is_some();
        if lockable != self.tray_lockable {
            self.tray_lockable = lockable;
            if let Some(tray) = &mut self.tray {
                tray.set_visible(TRAY_LOCK, lockable);
            }
        }
        // The same count as the taskbar's; a new icon only when it shows.
        let count = self.icon_badge_count();
        let level = crate::util::tray_badge_level(count);
        if level != self.tray_badge
            && let Some(tray) = &mut self.tray
        {
            let (icon, template) = crate::util::tray_icons(count);
            tray.set_icon(icon, Some(template));
            self.tray_badge = level;
        }
    }

    fn handle_control_commands(&mut self) {
        let Some(queue) = &self.control_commands else {
            return;
        };
        let commands: Vec<ControlCommand> =
            std::mem::take(&mut *queue.lock().unwrap_or_else(|p| p.into_inner()));
        for command in commands {
            match command {
                ControlCommand::Show => self.actions.push(Action::ShowWindow),
                ControlCommand::ReloadThemes => self.actions.push(Action::ReloadThemes),
                ControlCommand::Quit => self.actions.push(Action::QuitCompletely),
                ControlCommand::Ping => {}
                ControlCommand::OpenInvite(code) => {
                    self.actions.push(Action::ShowWindow);
                    self.actions
                        .push(Action::OpenUrl(format!("https://chat.whatsapp.com/{code}")));
                }
                ControlCommand::OpenChat(request) => {
                    // The chat is only visible in a window, so a run
                    // started into the tray shows one first.
                    self.actions.push(Action::ShowWindow);
                    self.actions.push(Action::StartChat {
                        dismiss_dialog: true,
                        name: request.display_name(),
                        id: request.chat.clone(),
                    });
                    if let Some(text) = request.text {
                        self.actions.push(Action::PrefillComposer {
                            chat: request.chat.clone(),
                            text,
                        });
                    }
                }
            }
        }
    }

    /// Opens the messages announced by clicked notifications, creating a
    /// window when needed. The click carries the message, so the reader lands
    /// on what the notification showed, not on the end of the chat.
    fn handle_notification_opens(&mut self) {
        let opened: Vec<crate::notify::NotificationTarget> = std::mem::take(
            &mut *self
                .notification_opens
                .lock()
                .unwrap_or_else(|p| p.into_inner()),
        );
        for target in opened {
            // Behind the app lock nothing changes yet: the message, with its
            // account, opens once unlocked.
            if self.app_lock.is_locked() {
                self.app_lock
                    .defer(crate::app_lock::Deferred::Message(target));
                self.actions.push(Action::ShowWindow);
                continue;
            }
            self.switch_account(&target.account);
            match target.message {
                Some(message) => self
                    .actions
                    .push(scheduled::notification_open(target.chat, message)),
                // A call's notification brings the window up, where the call
                // is waiting.
                None => self.actions.push(Action::ReturnToCall),
            }
            self.actions.push(Action::ShowWindow);
        }
    }

    fn clear_chat_notifications(&mut self, chat: &str) {
        let account = self.account().id.clone();
        self.notifications.clear(&account, chat);
    }

    /// The chat was looked at, so its next message may notify at once.
    fn reset_notification_throttle(&mut self, chat: &str) {
        let account = self.account().id.clone();
        self.notifications.reset_throttle(&account, chat);
    }

    /// Sends a desktop notification for an unseen incoming message.
    fn maybe_notify(&mut self, chat_id: &str, message: &Message) {
        if !self.account().settings.notifications || self.power.conditions().display_off {
            return;
        }
        let Some(chat) = self.chat(chat_id) else {
            return;
        };
        let now = crate::util::now();
        if !notification_eligible(chat, now, message.timestamp) {
            return;
        }
        let reading = !self.events_hidden
            && !self.window_hidden
            && !self.window_unseen
            && !self.app_lock.is_locked()
            && (self.window_focused || WINDOW_COVER_REPORTED)
            && self.chat_view()
            && self.on_screen(chat_id);
        // An open, visible chat is on screen even when another window has the
        // focus: its message is already there to see, so nothing pops up. A
        // window minimized, fully covered or hidden with the app (Cmd+H) shows
        // nothing, so the open chat's messages notify then. Where a covered
        // window goes unreported, only the focused window counts as read.
        // Nor does a locked window: the lock screen covers the chat that was
        // open, so its messages notify, without their content.
        if reading {
            return;
        }
        // A chat chosen to bubble floats up as its picture, while Zeus is in
        // the background, however often its bubble was closed before.
        if !self.window_focused || self.window_hidden || self.window_unseen {
            self.auto_bubble(chat_id);
        }
        let Some(chat) = self.chat(chat_id) else {
            return;
        };
        // A limited chat notifies once, then waits; opening it ends the wait.
        // A mention of us or a reply to us always notifies and leaves the wait alone.
        let for_us = chat.is_group() && self.addresses_us(message);
        let limited = !for_us
            && self
                .account()
                .settings
                .limit_notifications
                .applies(chat.is_group());
        let account = self.account().id.clone();
        // A flood of messages, as when the app opens, sounds once and shows
        // one notification per chat. Mentions of us still get through.
        let mut quiet = false;
        if self.settings.notification_cooldown {
            match self
                .notifications
                .burst(&account, chat_id, std::time::Instant::now())
            {
                crate::notify::Burst::Skip if !for_us => return,
                crate::notify::Burst::Show { sound: false } => quiet = true,
                _ => {}
            }
        }
        if !self
            .notifications
            .allow(&account, chat_id, std::time::Instant::now(), limited)
        {
            return;
        }
        let Some(chat) = self.chat(chat_id) else {
            return;
        };
        if self.app_lock.is_locked() || !self.settings.notification_content {
            self.notify_without_content(chat_id, chat.is_group(), &message.id, limited, quiet);
            return;
        }
        let (name, is_group) = (self.chat_title(chat), chat.is_group());
        let chat_sound = chat.notification_sound.clone();
        let sender = self.display_name_or(&message.sender, message.sender_name.as_deref());
        let (title, body) =
            crate::notify::lines(&name, is_group, &sender, &self.message_text(message));
        // Prefer the chat picture, then the sender picture. Cached files work
        // before the chat list loads; new requests help later notifications.
        let sender = message.sender.clone();
        let picture = self
            .avatar(chat_id)
            .or_else(|| self.cached_avatar(chat_id))
            .or_else(|| self.avatar(&sender))
            .or_else(|| self.cached_avatar(&sender));
        let waker = self.waker.clone();
        let mut sound = notification_sound(&self.settings, chat_sound, is_group, for_us);
        if quiet && !for_us {
            sound = NotificationSound::None;
        }
        self.notifications.show(
            title,
            body,
            picture,
            sound,
            crate::notify::NotificationTarget {
                account: self.account().id.clone(),
                chat: chat_id.to_owned(),
                message: Some(message.id.clone()),
            },
            std::sync::Arc::clone(&self.notification_opens),
            move || waker.wake(),
            limited,
        );
        self.wants_attention = true;
    }

    /// Sends a quiet desktop notification for someone's reaction to one of
    /// our messages: "Asad reacted 😂 to "…"", as WhatsApp words it. It is
    /// not a ping: it plays no sound, asks for no attention, floats up no
    /// bubble and leaves the unread count alone. It follows the same switches
    /// as a message's: notifications off, a muted, archived or locked chat,
    /// and a chat being read show nothing, and the app lock or hidden
    /// notification content leaves only "New reaction". A chat whose
    /// notifications are limited shows none, so a reaction never uses up the
    /// one notification its next message may give.
    fn maybe_notify_reaction(
        &mut self,
        chat_id: &str,
        message: &Message,
        sender: &str,
        emoji: &str,
        at: i64,
    ) {
        if !self.account().settings.notifications || self.power.conditions().display_off {
            return;
        }
        let Some(chat) = self.chat(chat_id) else {
            return;
        };
        let now = crate::util::now();
        if chat.archived || chat.muted(now) || chat.locked || now - at > 60 {
            return;
        }
        if self
            .account()
            .settings
            .limit_notifications
            .applies(chat.is_group())
        {
            return;
        }
        let reading = !self.events_hidden
            && !self.window_hidden
            && !self.window_unseen
            && !self.app_lock.is_locked()
            && (self.window_focused || WINDOW_COVER_REPORTED)
            && self.chat_view()
            && self.on_screen(chat_id);
        if reading {
            return;
        }
        let target = crate::notify::NotificationTarget {
            account: self.account().id.clone(),
            chat: chat_id.to_owned(),
            message: Some(message.id.clone()),
        };
        let waker = self.waker.clone();
        if self.app_lock.is_locked() || !self.settings.notification_content {
            let (title, body) = crate::notify::locked_reaction_lines(self.locale);
            self.notifications.show(
                title,
                body,
                None,
                NotificationSound::None,
                target,
                std::sync::Arc::clone(&self.notification_opens),
                move || waker.wake(),
                false,
            );
            return;
        }
        let name = self.chat_title(chat);
        let who = self.display_name_or(sender, None);
        let who = self.short_name(sender, &who);
        let body =
            crate::notify::reaction_line(self.locale, who, emoji, &self.message_text(message));
        let picture = self
            .avatar(sender)
            .or_else(|| self.cached_avatar(sender))
            .or_else(|| self.avatar(chat_id))
            .or_else(|| self.cached_avatar(chat_id));
        self.notifications.show(
            name,
            body,
            picture,
            NotificationSound::None,
            target,
            std::sync::Arc::clone(&self.notification_opens),
            move || waker.wake(),
            false,
        );
    }

    /// Announces a message while the app lock is on, or with notification
    /// content turned off: "New message" from ZapFast, without the chat, the
    /// sender, the text or a picture, so the desktop shows nothing the lock
    /// screen hides. A chat's own sound and the mention sound would tell who
    /// wrote, so only the message sound plays, still silent for groups when
    /// group sounds are off. The click target stays inside ZapFast: it opens
    /// the message, once unlocked behind the lock.
    fn notify_without_content(
        &mut self,
        chat_id: &str,
        is_group: bool,
        message: &str,
        limited: bool,
        quiet: bool,
    ) {
        self.wants_attention = true;
        let (title, body) = crate::notify::locked_lines(self.locale);
        let mut sound = notification_sound(&self.settings, None, is_group, false);
        if quiet {
            sound = NotificationSound::None;
        }
        let waker = self.waker.clone();
        self.notifications.show(
            title,
            body,
            None,
            sound,
            crate::notify::NotificationTarget {
                account: self.account().id.clone(),
                chat: chat_id.to_owned(),
                message: Some(message.to_owned()),
            },
            std::sync::Arc::clone(&self.notification_opens),
            move || waker.wake(),
            limited,
        );
    }

    /// Every id a member list may name us by: the phone number and, before
    /// the worker knows the pair, the privacy id.
    pub fn our_ids(&self) -> Vec<&str> {
        [self.me.as_deref(), self.me_lid.as_deref()]
            .into_iter()
            .flatten()
            .collect()
    }

    /// Whether a message mentions us or replies to one of our messages. A
    /// mention may name us by phone number or by privacy id; the worker files
    /// both under the phone number once it knows the pair, and the raw token
    /// keeps the privacy id recognisable before then.
    fn addresses_us(&self, message: &Message) -> bool {
        let ours: Vec<&str> = [self.me.as_deref(), self.me_lid.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        let is_us = |id: &str| ours.contains(&id);
        let mentioned = message
            .mentions
            .iter()
            .any(|mention| crate::mentions::names_us(mention, &ours));
        mentioned
            || message
                .quoted
                .as_ref()
                .is_some_and(|quoted| is_us(&quoted.sender))
    }

    /// Binds attachment paste to the new window's existing Wayland data device.
    #[cfg(target_os = "linux")]
    pub fn attach_clipboard(&mut self, display: Option<raw_window_handle::RawDisplayHandle>) {
        self.clipboard_reader.wayland = match display {
            Some(raw_window_handle::RawDisplayHandle::Wayland(display)) => {
                winit::platform::wayland::Clipboard::for_display(display.display)
            }
            _ => None,
        };
    }

    /// Initializes a newly created window.
    pub fn attach(&mut self, ctx: &egui::Context) {
        // The Dock icon belongs to a window on macOS. A hidden app lives in
        // the menu-bar tray only.
        fastframe_dock::set_dock_icon_visible(true);
        // A window is here, so a hidden start's wait for a panel is over.
        self.tray_wait = None;
        // Each window starts with a graphics device of its own.
        #[cfg(target_os = "macos")]
        self.gpu_idle.new_window();
        // Register transcript copy formatting once per egui context.
        ctx.add_plugin(crate::transcript::CopyAnnotator {
            rows: std::sync::Arc::clone(&self.copy_rows),
        });
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::new("copy-rows"),
                std::sync::Arc::clone(&self.copy_rows),
            );
        });
        // Stops the input method's empty preedits echoing every frame while
        // a field has focus on Wayland (#1153).
        ctx.add_plugin(crate::ime::ImeEcho::default());
        ctx.add_plugin(crate::ui::conversation::SelectionLeash::new(
            std::sync::Arc::clone(&self.selection_view),
        ));
        // Colour emoji in labels, menus, tooltips and text fields; message
        // bodies paint their own over placeholders, which it leaves alone.
        ctx.add_plugin(crate::emoji::plugin());
        // Last, so it cuts the cards' contents once everything has painted.
        ctx.add_plugin(crate::ui::rounded_clip::RoundedClip);
        crate::theme::set_font(ctx, self.settings.font);
        crate::motion::set_preference(self.settings.motion_preference);
        crate::theme::install(ctx);
        // Zoom stays in the settings, so egui must not change it behind the
        // app's back: the shortcuts below go through `Action::ZoomBy`.
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        // A keystroke that wraps the draft is applied in one pass, and the
        // bottom panel holding the composer only takes the new height in
        // the next: three passes keep it from showing a frame out of place.
        ctx.options_mut(|options| options.max_passes = std::num::NonZeroUsize::new(3).unwrap());
        // Load and index the color emoji font outside the frame loop.
        std::thread::Builder::new()
            .name("emoji-font".into())
            .spawn(crate::emoji::warm_up)
            .ok();
        self.applied_dark = None;
        self.theme_transition = fastframe_theme::Transition::default();
        self.zoom_applied = false;
        self.window_hidden = false;
        self.paste_keys = PasteKeys::default();
        self.hide_intent = false;
        self.wants_show = false;
        self.reopen = false;
        self.refocus_composer(ctx);
        // Before the tray: muda keeps the first menu handler it is given, and
        // the tray installs one when it makes its item on the first window.
        // Ours hands the tray its own events (#215).
        #[cfg(target_os = "macos")]
        crate::macos::attach(ctx, &self.waker);
        if let Some(tray) = &mut self.tray {
            tray.attach();
        }
    }

    pub fn is_connected(&self) -> bool {
        self.link.is_connected()
    }

    /// How the chat list is drawn right now. Hiding it leaves a column of
    /// avatars with unread badges.
    pub fn sidebar_mode(&self) -> SidebarDisplayMode {
        if self.sidebar_visible {
            SidebarDisplayMode::Expanded
        } else {
            SidebarDisplayMode::CollapsedIconsOnly
        }
    }

    /// Whether the device has linked data, including while offline.
    pub fn is_linked(&self) -> bool {
        matches!(
            self.link,
            LinkStatus::Connected | LinkStatus::Connecting | LinkStatus::Disconnected { .. }
        ) || (!self.chats.is_empty() && !matches!(self.link, LinkStatus::LoggedOut))
    }

    pub fn chat(&self, id: &str) -> Option<&Chat> {
        self.chats.iter().find(|chat| chat.id == id)
    }

    /// The speed voice messages play at in `chat`: its own, else the one in
    /// Settings.
    pub fn voice_speed_in(&self, chat: Option<&str>) -> f32 {
        chat.and_then(|chat| self.chat(chat))
            .and_then(|chat| chat.voice_speed)
            .unwrap_or(self.settings.voice_speed)
    }

    pub fn chat_mut(&mut self, id: &str) -> Option<&mut Chat> {
        self.chats.iter_mut().find(|chat| chat.id == id)
    }

    /// The other chat in the two most recently visited chats, if it is still
    /// present and accessible in this account.
    pub(crate) fn other_recent_chat(&self) -> Option<ChatId> {
        let current = self.open_chat.as_deref()?;
        self.recent_chats
            .iter()
            .find(|id| {
                id.as_str() != current
                    && self
                        .chat(id)
                        .is_some_and(|chat| !chat.locked || self.locked_folder_open())
            })
            .cloned()
    }

    /// Drops every trace of a chat that no longer exists. Unlike hiding a
    /// locked chat this discards the draft, because there is nothing left to
    /// send it to, and it clears `last_chat` so a restart does not reopen it.
    fn forget_chat(&mut self, id: &str) {
        self.leave_chat(id);
        self.chats.retain(|chat| chat.id != id);
        self.recent_chats.retain(|recent| recent != id);
        self.conversations.remove(id);
        self.left_chats.retain(|left| left != id);
        self.phone_history.remove(id);
        // The recorded places belong to the account on screen, and chat ids
        // repeat across accounts.
        if !self.events_hidden {
            self.nav_history.forget(id);
        }
        self.drafts.remove(id);
        self.draft_mentions.remove(id);
        self.attachment_drafts.remove(id);
        self.typing.remove(id);
        self.unread_kept.remove(id);
        if self.scroll_chat_into_view.as_deref() == Some(id) {
            self.scroll_chat_into_view = None;
        }
        if self.settings.last_chat.as_deref() == Some(id) {
            self.settings.last_chat = None;
        }
        if self.account().settings.last_chat.as_deref() == Some(id) {
            self.account_mut().settings.last_chat = None;
            self.account_mut().mark_settings_dirty();
        }
    }

    /// Takes everything on screen away from a chat the user can no longer
    /// reach, whether it was locked or deleted: its notifications, search
    /// hits and dialogs, and, when it is open, the conversation with its
    /// composer, recording and playback. Keeping a draft is up to the caller.
    fn leave_chat(&mut self, id: &str) {
        if !self.events_hidden && self.open_chat.as_deref() == Some(id) {
            self.invalidate_composer_undo();
        }
        self.clear_chat_notifications(id);
        self.search_hits.retain(|message| message.chat != id);
        // A locked or deleted chat keeps none of its pinned words on screen.
        self.pins.remove(id);
        self.chat_pins.remove(id);
        // A pane that loses its chat leaves the other chat open alone.
        self.forget_split_of(id);
        let promote = if self.open_chat.as_deref() == Some(id) {
            self.split.take()
        } else {
            None
        };
        if self.events_hidden {
            if self.open_chat.as_deref() == Some(id) {
                self.open_chat = None;
            }
            return;
        }
        if self.info.as_ref().is_some_and(|info| info.chat == id) {
            self.close_info();
        }
        if self.image_preview.as_ref().map(PreviewState::chat) == Some(id) {
            self.image_preview = None;
        }
        if self
            .pdf_viewer
            .as_ref()
            .is_some_and(|viewer| viewer.chat == id)
        {
            self.pdf_viewer = None;
        }
        self.close_documents(|doc_chat| doc_chat == id);
        if matches!(
            &self.dialog,
            Some(
                Dialog::CreatePoll(chat)
                    | Dialog::ScheduleMessage(chat)
                    | Dialog::ScheduledMessages(chat)
                    | Dialog::SendLocation(chat)
                    | Dialog::ConfirmDeleteChat(chat)
                    | Dialog::ConfirmClearChat(chat)
                    | Dialog::MemberTag(chat)
            ) if chat == id
        ) || matches!(
            &self.dialog,
            Some(Dialog::Forward { chat, .. } | Dialog::ConfirmDeleteMessage { chat, .. } | Dialog::ConfirmDeleteSelection { chat, .. })
                if chat == id
        ) {
            self.dialog = None;
            self.poll_creating = false;
        }
        if self
            .member_tag_draft
            .as_ref()
            .is_some_and(|draft| draft.chat == id)
        {
            self.member_tag_draft = None;
        }
        self.member_tag_saving.remove(id);
        if self.open_chat.as_deref() == Some(id) {
            self.stop_composing(id);
            self.set_open_chat(None);
            self.end_edit();
            self.composer.clear();
            self.composer_mentions.clear();
            self.pending.clear();
            self.pending_view_once = false;
            self.forget_unstaged_pictures();
            self.reply_to = None;
            self.editing = None;
            self.picker = None;
            self.reaction_target = None;
            self.reaction_anchor = None;
            self.emoji_start = None;
            self.mention_start = None;
            self.emoji_jump = None;
            self.dialog = None;
            self.recording = None;
            self.player.stop();
        }
        if let Some(split) = promote {
            let mut view = split.view;
            self.open_chat(split.other);
            view.swap_with(self);
        }
    }

    /// Whether the main pane can show the open chat: on the chat list's
    /// page, and on the Calls tab beside its history.
    pub fn chat_view(&self) -> bool {
        matches!(self.page, Page::Chats | Page::Calls)
    }

    /// Whether the open chat is the one picked from the Calls tab's history.
    pub fn call_picked(&self) -> bool {
        self.picked_call
            .as_ref()
            .is_some_and(|(chat, _)| self.open_chat.as_deref() == Some(chat.as_str()))
    }

    pub fn current_chat(&self) -> Option<&Chat> {
        self.open_chat
            .as_deref()
            .and_then(|id| self.chat(id))
            .filter(|chat| !chat.locked || self.locked_folder_open())
    }

    /// The label with this id, when it still exists.
    pub fn label(&self, id: &str) -> Option<&Label> {
        self.labels.iter().find(|label| label.id == id)
    }

    /// Whether a chat wears a label id.
    pub fn chat_wears(&self, chat: &Chat, label: &str) -> bool {
        chat.labels.iter().any(|worn| worn == label)
    }

    /// Unread chats wearing a label, counted the way the other chips count.
    ///
    /// Archived and locked chats are left out, because the label's chip does
    /// not list them.
    pub fn label_unread(&self, id: &str) -> usize {
        self.chats
            .iter()
            .filter(|chat| {
                !chat.archived && !chat.locked && chat.unread > 0 && self.chat_wears(chat, id)
            })
            .count()
    }

    /// Drops filters, edits and chat labels that point at labels which are
    /// gone, so a deleted label leaves the list before the chats reload.
    fn prune_labels(&mut self) {
        let known: Vec<String> = self.labels.iter().map(|label| label.id.clone()).collect();
        for chat in &mut self.chats {
            chat.labels.retain(|id| known.contains(id));
        }
        if self
            .label_filter
            .as_ref()
            .is_some_and(|id| !known.contains(id))
        {
            self.label_filter = None;
            // A deleted label is not shown at the next start either.
            self.remember_list_filter();
        }
        if self
            .label_editing
            .as_ref()
            .is_some_and(|(id, _)| !known.contains(id))
        {
            self.label_editing = None;
        }
    }

    /// Picks the label the chat list shows. A label is one more chip in the
    /// filter row, so it replaces the chip filter, and leaves the archive and
    /// the locked folder the way the other chips do.
    fn select_label(&mut self, label: Option<String>) {
        if self.locked_folder {
            self.close_locked_folder();
            self.search.clear();
            self.search_hits.clear();
        }
        self.label_filter = label;
        self.chat_filter = ChatFilter::All;
        self.show_archived = false;
        self.unread_kept.clear();
        self.remember_list_filter();
    }

    /// Keeps the chip or label the chat list shows for the next start.
    fn remember_list_filter(&mut self) {
        let key = crate::model::ListFilter::key(self.chat_filter, self.label_filter.as_deref());
        if self.account().settings.list_filter != key {
            self.account_mut().settings.list_filter = key;
            self.account_mut().mark_settings_dirty();
        }
    }

    /// The label the active account's chat list showed when it was last
    /// used, which waits for the account's labels to arrive.
    fn remembered_label(&self) -> Option<String> {
        match self
            .account()
            .settings
            .list_filter
            .as_deref()
            .and_then(crate::model::ListFilter::parse)
        {
            Some(crate::model::ListFilter::Label(label)) => Some(label),
            _ => None,
        }
    }

    /// Why a label name cannot be used, if it cannot. `except` is the label
    /// being renamed, which may keep its own name.
    /// How many labels of one kind there are: synced with the phone, or
    /// kept on this computer.
    pub fn label_count(&self, synced: bool) -> usize {
        self.labels
            .iter()
            .filter(|label| label.synced == synced)
            .count()
    }

    /// Why no more labels of this kind can be made, if they cannot.
    /// WhatsApp caps lists at twenty; Zeus caps its own labels the same.
    pub fn label_limit_refusal(&self, synced: bool) -> Option<String> {
        let (limit, message) = if synced {
            (
                crate::archive::SYNCED_LABEL_LIMIT,
                crate::i18n::gettext(
                    self.locale,
                    "Your phone has {limit} labels, the most WhatsApp allows.",
                ),
            )
        } else {
            (
                crate::archive::LABEL_LIMIT,
                crate::i18n::gettext(self.locale, "You have {limit} labels, the most Zeus keeps."),
            )
        };
        (self.label_count(synced) >= limit).then(|| message.replace("{limit}", &limit.to_string()))
    }

    fn label_name_refusal(&self, name: &str, except: Option<&str>) -> Option<String> {
        let taken = self.labels.iter().any(|label| {
            Some(label.id.as_str()) != except && label.name.to_lowercase() == name.to_lowercase()
        });
        taken.then(|| {
            crate::i18n::gettext(self.locale, "A label named “{name}” already exists.")
                .replace("{name}", name)
        })
    }

    /// Resolves an address-book, push, phone-number, or fallback name.
    pub fn display_name(&self, id: &str) -> String {
        self.display_name_or(id, None)
    }

    /// Resolves a consistent display name using settings and an optional
    /// message-provided fallback. Our own id becomes "You".
    /// The short name WhatsApp shows where space is short (a group's member
    /// line, the sender before a group's last message) for `id`, whose full
    /// display name is `name`: the first name saved with the contact, whole,
    /// as it can hold several words. Without one (a profile name, or a
    /// contact the phone has not sent since first names were kept) the first
    /// word of the name; a phone number and our own "You" stay whole.
    pub fn short_name<'a>(&'a self, id: &str, name: &'a str) -> &'a str {
        if self.me.as_deref() == Some(id) || name.starts_with('+') {
            return name;
        }
        if let Some(first) = self.contacts.get(id).and_then(Contact::first_name) {
            return first;
        }
        name.split_whitespace().next().unwrap_or(name)
    }

    pub fn display_name_or(&self, id: &str, hint: Option<&str>) -> String {
        if self.me.as_deref() == Some(id) {
            return "You".to_owned();
        }
        self.person_name(id, hint)
    }

    /// Resolves a mention name without replacing our own name with "You".
    pub fn mention_name(&self, id: &str) -> String {
        if id == crate::mentions::ALL_ID {
            return crate::mentions::ALL_USER.to_owned();
        }
        if self.me.as_deref() == Some(id) {
            return self
                .me_name
                .clone()
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "You".to_owned());
        }
        self.person_name(id, None)
    }

    /// Resolves the chat-list title.
    pub fn chat_title(&self, chat: &Chat) -> String {
        if chat.is_group()
            && (chat.name.trim().is_empty() || (chat.name == "Group" && !chat.group_subject_known))
        {
            let participants = self.participant_names(chat);
            return if participants.is_empty() {
                "Group".to_owned()
            } else {
                participants
            };
        }
        if self.me.as_deref() == Some(chat.id.as_str()) {
            return self.self_title();
        }
        if chat.is_group() {
            return chat.name.clone();
        }
        self.person_name(&chat.id, None)
    }

    /// The title of the chat `id`, as the chat list writes it, for places that
    /// hold only the id (a starred message). A chat not loaded falls back to
    /// the person's name.
    pub fn chat_title_of(&self, id: &str) -> String {
        match self.chat(id) {
            Some(chat) => self.chat_title(chat),
            None => self.display_name(id),
        }
    }

    /// Our own chat's title, "Name (You)" as on the phone, so searching for
    /// our own name finds it.
    pub fn self_title(&self) -> String {
        match self
            .me_name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
        {
            Some(name) => crate::i18n::gettext(self.locale, "{name} (You)").replace("{name}", name),
            None => crate::i18n::gettext(self.locale, "You").into_owned(),
        }
    }

    /// Whether a contact search for `needle`, already a search key, should
    /// offer the chat with ourselves: by our name, our number, "You" or
    /// "Message yourself", in English or the interface language.
    pub fn offers_self(&self, needle: &str) -> bool {
        let Some(me) = self.me.as_deref() else {
            return false;
        };
        // A locked chat stays out of every list but the locked one.
        if self.chat(me).is_some_and(|chat| chat.locked) {
            return false;
        }
        if needle.is_empty() {
            return true;
        }
        let yourself = crate::i18n::gettext(self.locale, "Message yourself");
        let you = crate::i18n::gettext(self.locale, "You");
        [
            self.self_title().as_str(),
            yourself.as_ref(),
            you.as_ref(),
            "Message yourself",
        ]
        .iter()
        .any(|text| crate::util::search_key(text).contains(needle))
            || crate::model::phone_of(me).is_some_and(|phone| phone.contains(needle))
    }

    fn person_name(&self, id: &str, hint: Option<&str>) -> String {
        let contact = self.contacts.get(id);
        let present = |name: Option<&str>| name.filter(|name| !name.is_empty()).map(str::to_owned);
        let saved = present(contact.and_then(|contact| contact.full_name.as_deref()));
        let called = present(contact.and_then(|contact| contact.push_name.as_deref()))
            .or_else(|| present(hint));
        // Saved names first, as WhatsApp does; a profile name wears a tilde.
        if let Some(name) = saved.or_else(|| called.map(|name| format!("~{name}"))) {
            return name;
        }
        // A name of digits alone is no name. When the id carries the number,
        // neither is one as `util::phone` grouped it when the chat was filed:
        // that is formatted afresh from the id.
        let phone = crate::model::phone_of(id);
        let number_only = |name: &str| match phone {
            Some(_) => crate::model::is_number_only(name),
            None => name.chars().all(|c| c.is_ascii_digit()),
        };
        if let Some(chat) = self.chat(id)
            && !chat.name.is_empty()
            && !number_only(&chat.name)
        {
            return chat.name.clone();
        }
        match phone {
            Some(digits) => crate::util::phone(digits),
            None => "Unknown".to_owned(),
        }
    }

    /// Resolves message mentions for markup.
    pub fn mention_list(&self, message: &Message) -> Vec<crate::markup::Mention> {
        message
            .mentions
            .iter()
            .map(|mention| crate::markup::Mention {
                user: mention.user.clone(),
                name: self.mention_name(&mention.id),
            })
            .collect()
    }

    /// Resolves `@user` tokens in previews without mention metadata.
    pub fn resolve_mention_tokens(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find('@') {
            out.push_str(&rest[..at]);
            out.push('@');
            let after = &rest[at + 1..];
            let digits = after
                .char_indices()
                .find(|(_, c)| !c.is_ascii_digit())
                .map_or(after.len(), |(index, _)| index);
            let id = format!("{}@s.whatsapp.net", &after[..digits]);
            let known = digits >= 5
                && (self.me.as_deref() == Some(id.as_str())
                    || self.contacts.contains_key(&id)
                    || self.chat(&id).is_some());
            if known {
                out.push_str(&self.mention_name(&id));
                rest = &after[digits..];
            } else {
                rest = after;
            }
        }
        out.push_str(rest);
        out
    }

    /// One-line plain-text message summary with resolved mentions.
    pub fn message_text(&self, message: &Message) -> String {
        match &message.content {
            Content::Text { text, .. } | Content::Interactive { text, .. } => {
                crate::markup::plain(text, &self.mention_list(message))
            }
            _ => self.preview_line(&message.summary_in(self.locale), message),
        }
    }

    /// Plain text taken from `message` (a caption summary, a matched line)
    /// with its mentions named as its body names them, including privacy-id
    /// mentions the contact list cannot resolve on its own; any other
    /// `@number` token of a known person is named too.
    pub fn preview_line(&self, text: &str, message: &Message) -> String {
        self.resolve_mention_tokens(&crate::markup::plain(text, &self.mention_list(message)))
    }

    /// Whether a direct chat uses a saved address-book name.
    pub fn is_saved_contact(&self, id: &str) -> bool {
        self.contacts.get(id).is_some_and(|contact| {
            contact
                .full_name
                .as_deref()
                .is_some_and(|name| !name.is_empty())
        })
    }

    /// Group members sorted by name, then phone number, with our id last.
    pub fn participant_list(&self, chat: &Chat) -> Vec<(String, String)> {
        let me = self.me.as_deref();
        let mut named = Vec::new();
        let mut numbers = Vec::new();
        for id in chat
            .participants
            .iter()
            .filter(|id| Some(id.as_str()) != me)
        {
            let name = self.display_name(id);
            if name.starts_with('+') || name == "Unknown" {
                numbers.push((id.clone(), name));
            } else {
                named.push((id.clone(), name));
            }
        }
        named.sort_by_key(|(_, name)| name.trim_start_matches('~').to_lowercase());
        numbers.sort_by(|a, b| a.1.cmp(&b.1));
        named.extend(numbers);
        if let Some(me) = me
            && chat.participants.iter().any(|id| id == me)
        {
            named.push((me.to_owned(), "You".to_owned()));
        }
        named
    }

    /// Group members matching the active composer mention query.
    ///
    /// Everyone is offered first when this group allows it and the query is a
    /// prefix of `@all` or of the language's own word.
    pub fn mention_candidates(&self, chat: &Chat, query: &str) -> Vec<(String, String)> {
        if !chat.is_group() {
            return Vec::new();
        }
        let needle = query.trim().to_lowercase();
        let digits: String = query.chars().filter(char::is_ascii_digit).collect();
        let mut found: Vec<(String, String)> = self
            .participant_list(chat)
            .into_iter()
            .filter(|(id, name)| {
                if self.me.as_deref() == Some(id) {
                    return false;
                }
                if needle.is_empty() {
                    return true;
                }
                name.trim_start_matches('~')
                    .to_lowercase()
                    .contains(&needle)
                    || (!digits.is_empty()
                        && id
                            .split('@')
                            .next()
                            .is_some_and(|user| user.contains(&digits)))
            })
            .collect();
        let alias = crate::mentions::everyone_alias(self.locale);
        if chat.can_mention_everyone() && crate::mentions::everyone_query_matches(query, &alias) {
            found.insert(
                0,
                (
                    crate::mentions::ALL_ID.to_owned(),
                    crate::mentions::ALL_USER.to_owned(),
                ),
            );
        }
        found
    }

    pub fn participant_names(&self, chat: &Chat) -> String {
        let me = self.me.as_deref();
        let mut names = Vec::new();
        let mut numbers = Vec::new();
        let mut seen = HashSet::new();
        for id in chat
            .participants
            .iter()
            .filter(|id| Some(id.as_str()) != me && seen.insert(id.as_str()))
        {
            let name = self.display_name(id);
            if name.starts_with('+') || name == "Unknown" {
                numbers.push(name);
            } else {
                names.push(self.short_name(id, name.trim_start_matches('~')).to_owned());
            }
        }
        names.sort_by_key(|name| name.to_lowercase());
        let mut counted = Vec::new();
        let mut iter = names.into_iter().peekable();
        while let Some(name) = iter.next() {
            let mut count = 1;
            while iter
                .peek()
                .is_some_and(|next| next.to_lowercase() == name.to_lowercase())
            {
                iter.next();
                count += 1;
            }
            counted.push(if count == 1 {
                name
            } else {
                format!("{name} x{count}")
            });
        }
        numbers.sort();
        counted.extend(numbers);
        if chat.participants.iter().any(|id| Some(id.as_str()) == me) {
            counted.push("You".to_owned());
        }
        counted.join(", ")
    }

    /// Whether the typed search text is the secret code that reveals the
    /// locked-chats folder.
    pub fn secret_code_matched(&self) -> bool {
        // Verifying runs a slow KDF, and this is read every frame, so the
        // answer is kept until the typed text or the stored verifier changes.
        let code = self.search.trim();
        let stored = &self.settings.chat_lock_code_hash;
        let mut cached = self.chat_lock_check.borrow_mut();
        if let Some((checked, against, matched)) = cached.as_ref()
            && checked == code
            && against == stored
        {
            return *matched;
        }
        let matched = self.settings.verifies_chat_lock_code(code);
        *cached = Some((code.to_owned(), stored.clone(), matched));
        matched
    }

    fn chat_lock_authenticated(&self) -> bool {
        self.chat_lock_session.is_some()
            && self.chat_lock_session == self.settings.chat_lock_code_hash
    }

    /// Search-code entry is retained for compatibility; the Locked tab uses
    /// a window-scoped session so the search field remains useful.
    pub fn locked_folder_open(&self) -> bool {
        self.locked_folder && (self.chat_lock_authenticated() || self.secret_code_matched())
    }

    pub fn locked_count(&self) -> usize {
        self.chats.iter().filter(|chat| chat.locked).count()
    }

    pub fn should_show_chat_lock_hint(&self) -> bool {
        self.locked_count() > 0
            && self.settings.chat_lock_code_hash.is_none()
            && !self.settings.chat_lock_hint_dismissed
    }

    /// A person never written to, left out of the list as on the phone. One
    /// the reader kept (pinned, a favorite, labeled, unread, locked, or with
    /// an unsent draft) stays listed.
    fn unlisted_stranger(&self, chat: &Chat) -> bool {
        chat.kind == crate::model::ChatKind::Direct
            && chat.never_messaged()
            && !chat.pinned
            && !chat.favorite
            && !chat.looks_unread()
            && chat.labels.is_empty()
            && !chat.locked
            && !self.has_draft(&chat.id)
    }

    /// Visible chats filtered by search, archive state, and the chat filter,
    /// with pins first, then parked drafts. The Favorites chip retains the
    /// phone's order below pins instead of promoting drafts.
    /// Locked chats only appear inside the locked folder.
    pub fn visible_chats(&self) -> Vec<&Chat> {
        self.visible_chat_indices()
            .into_iter()
            .map(|index| &self.chats[index])
            .collect()
    }

    /// `visible_chats` as positions in `chats`, so a list can copy just the
    /// rows it draws instead of every chat each frame.
    pub fn visible_chat_indices(&self) -> Vec<usize> {
        let needle = crate::util::search_key(self.search.trim());
        let locked = self.locked_folder_open();
        let filtering = !locked && needle.is_empty() && !self.show_archived;
        let mut indices: Vec<usize> = self
            .chats
            .iter()
            .enumerate()
            .filter(|(_, chat)| chat.locked == locked)
            .filter(|(_, chat)| locked || chat.archived == self.show_archived || !needle.is_empty())
            // Searching still finds people never written to, and one being
            // opened stays.
            .filter(|(_, chat)| {
                !needle.is_empty()
                    || self.open_chat.as_deref() == Some(chat.id.as_str())
                    || !self.unlisted_stranger(chat)
            })
            .filter(|(_, chat)| match &self.label_filter {
                // A label lists every chat wearing it, channels included,
                // because someone put each of them there.
                _ if !filtering => true,
                Some(label) => self.chat_wears(chat, label),
                None => {
                    self.chat_filter.matches(chat)
                        || (self.chat_filter == ChatFilter::Unread
                            && self.unread_kept.contains(&chat.id))
                }
            })
            // Inside the locked folder the typed text is the secret code,
            // not a query to match. Otherwise a search is a plain substring
            // match on the title, number or last message.
            .filter(|(_, chat)| {
                if (self.locked_folder && !self.chat_lock_authenticated()) || needle.is_empty() {
                    return true;
                }
                crate::util::search_key(&self.chat_title(chat)).contains(&needle)
                    || chat.phone().is_some_and(|phone| phone.contains(&needle))
                    || chat.last.as_ref().is_some_and(|last| {
                        crate::util::search_key(&last.summary).contains(&needle)
                    })
            })
            .map(|(index, _)| index)
            .collect();
        // The Favorites chip keeps the phone's order below the pinned chats.
        let favorites_order = self.favorites_order();
        indices.sort_by(|&a, &b| {
            let (a, b) = (&self.chats[a], &self.chats[b]);
            b.pinned.cmp(&a.pinned).then_with(|| {
                if a.pinned && b.pinned {
                    b.pinned_at.cmp(&a.pinned_at).then(a.id.cmp(&b.id))
                } else if favorites_order {
                    a.favorite_position
                        .cmp(&b.favorite_position)
                        .then(a.id.cmp(&b.id))
                } else {
                    self.draft_priority(&b.id)
                        .cmp(&self.draft_priority(&a.id))
                        .then_with(|| self.sort_activity(b).cmp(&self.sort_activity(a)))
                        .then(a.id.cmp(&b.id))
                }
            })
        });
        indices
    }

    /// When a chat counts as last active for the list order: a chat holding a
    /// draft sorts as if a message had just been sent when the draft was left.
    fn sort_activity(&self, chat: &Chat) -> i64 {
        match self.draft_times.get(&chat.id) {
            Some(at) if self.has_draft(&chat.id) => chat.last_activity.max(*at),
            _ => chat.last_activity,
        }
    }

    /// Whether the chat list keeps the phone's favorites order instead of the
    /// latest activity, so a sent message does not move its chat up.
    fn favorites_order(&self) -> bool {
        self.label_filter.is_none()
            && self.chat_filter == ChatFilter::Favorites
            && !self.show_archived
            && crate::util::search_key(self.search.trim()).is_empty()
            && !self.locked_folder_open()
    }

    /// Matching individual contacts without an existing chat, sorted by name.
    pub fn matching_contacts(&self) -> Vec<&Contact> {
        let needle = crate::util::search_key(self.search.trim());
        if needle.is_empty() {
            return Vec::new();
        }
        // Built once per search: checking every chat for each contact would
        // make the list cost chats times contacts on every frame.
        let chat_ids: std::collections::HashSet<&str> =
            self.chats.iter().map(|chat| chat.id.as_str()).collect();
        let mut contacts: Vec<&Contact> = self
            .contacts
            .values()
            .filter(|contact| crate::model::phone_of(&contact.id).is_some())
            .filter(|contact| self.me.as_deref() != Some(contact.id.as_str()))
            .filter(|contact| !chat_ids.contains(contact.id.as_str()))
            .filter(|contact| {
                let name = contact.display_name().map(crate::util::search_key);
                name.as_ref().is_some_and(|name| name.contains(&needle))
                    || contact
                        .id
                        .split('@')
                        .next()
                        .is_some_and(|phone| phone.contains(&needle))
            })
            .collect();
        contacts.sort_by_cached_key(|contact| {
            contact.display_name().unwrap_or(&contact.id).to_lowercase()
        });
        contacts.truncate(15);
        contacts
    }

    /// Archived chats with unread messages, for the Archived chip.
    pub fn archived_unread(&self) -> usize {
        self.chats
            .iter()
            .filter(|chat| chat.archived && !chat.locked && chat.unread > 0)
            .count()
    }

    pub fn archived_count(&self) -> usize {
        self.chats
            .iter()
            .filter(|chat| chat.archived && !chat.locked && !self.unlisted_stranger(chat))
            .count()
    }

    /// Unarchived chats with unread messages that a filter would list.
    pub fn unread_chats(&self, filter: ChatFilter) -> usize {
        self.chats
            .iter()
            .filter(|chat| {
                !chat.archived && !chat.locked && chat.looks_unread() && filter.matches(chat)
            })
            .count()
    }

    /// The taskbar count: unarchived, unmuted, unlocked chats that look
    /// unread. WhatsApp counts chats here, not the messages inside them.
    pub fn unread_chat_count(&self) -> u32 {
        self.account().unread_chat_count()
    }

    /// Returns or requests a cached profile picture.
    fn cached_avatar(&self, id: &str) -> Option<PathBuf> {
        let path = self.account().dirs.avatar_file(id, false);
        path.metadata()
            .ok()
            .filter(|metadata| metadata.len() > 0)
            .map(|_| path)
    }

    /// Registers an existing profile picture, used by demo data.
    pub fn adopt_avatar(&mut self, id: &str, path: PathBuf) {
        self.avatars.insert(id.to_owned(), Some(path));
    }

    pub fn avatar(&mut self, id: &str) -> Option<PathBuf> {
        self.account_mut().avatar(id)
    }

    /// Returns or requests a full-size profile picture.
    pub fn avatar_full(&mut self, id: &str) -> Option<PathBuf> {
        self.account_mut().avatar_full(id)
    }

    /// Whether an outgoing message is still editable.
    pub fn can_edit(&self, message: &Message) -> bool {
        message.from_me
            && matches!(message.content, Content::Text { .. })
            && crate::util::now() - message.timestamp <= EDIT_WINDOW.as_secs() as i64
    }

    /// Whether an outgoing message can still be revoked for everyone.
    pub fn can_revoke(&self, message: &Message) -> bool {
        message.from_me
            && !matches!(message.content, Content::Revoked)
            && crate::util::now() - message.timestamp <= REVOKE_WINDOW.as_secs() as i64
    }

    /// Whether a closed chat has unsent text or attachments.
    fn parked_draft(&self, chat: &str) -> bool {
        self.drafts
            .get(chat)
            .is_some_and(|text| !text.trim().is_empty())
            || self
                .attachment_drafts
                .get(chat)
                .is_some_and(|draft| !draft.pending.is_empty())
    }

    /// Opening a draft keeps its priority until the reader leaves. New
    /// typing is promoted only after leaving, so editing cannot move a row.
    fn draft_priority(&self, chat: &str) -> bool {
        if self.open_chat.as_deref() == Some(chat) {
            self.open_draft_priority
        } else {
            self.parked_draft(chat)
        }
    }

    /// Whether a chat holds unsent text or attachments. Editing a sent
    /// message is not a draft.
    fn has_draft(&self, chat: &str) -> bool {
        if self.open_chat.as_deref() == Some(chat) {
            (self.editing.is_none() && !self.composer.trim().is_empty()) || !self.pending.is_empty()
        } else {
            self.parked_draft(chat)
        }
    }

    /// A chat's unsent text on one line, or its first staged attachment, for
    /// its row in the chat list. The open chat's draft is in the composer,
    /// where the reader sees it.
    pub fn draft_preview(&self, chat: &str) -> Option<String> {
        if self.open_chat.as_deref() == Some(chat) {
            return None;
        }
        let line = self
            .drafts
            .get(chat)
            .map(|draft| draft.split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        if !line.is_empty() {
            return Some(line);
        }
        let attachment = &self.attachment_drafts.get(chat)?.pending.first()?.item;
        Some(match attachment {
            Pending::File(path) | Pending::Document(path) => path.file_name().map_or_else(
                || "📎".to_owned(),
                |name| {
                    name.to_string_lossy()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                },
            ),
            Pending::Picture { .. } => crate::i18n::gettext(self.locale, "Image").into_owned(),
        })
    }

    /// A message in: whoever sent it has stopped typing it, without waiting
    /// out the moment a pause keeps the dots for.
    fn stop_typing_on_message(&mut self, chat: &str, message: &Message) {
        if message.from_me {
            return;
        }
        let direct = crate::model::ChatKind::from_id(chat) != crate::model::ChatKind::Group;
        if let Some(typers) = self.typing.get_mut(chat) {
            typers.retain(|(who, _)| !direct && *who != message.sender);
            if typers.is_empty() {
                self.typing.remove(chat);
            }
        }
    }

    /// Active typers in a chat as id and display name.
    pub fn typing_in(&self, chat: &str) -> Vec<(String, String)> {
        self.typing
            .get(chat)
            .map(|typers| {
                typers
                    .iter()
                    .map(|(sender, _)| (sender.clone(), self.display_name(sender)))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn handle_events(&mut self) {
        let mut removed = Vec::new();
        let mut deferred = Vec::new();
        let real_active = self.active;
        for index in 0..self.accounts.len() {
            let events = self.accounts[index].backend.poll();
            if events.is_empty() {
                continue;
            }
            let origin = self.accounts[index].id.clone();
            let live = index == real_active;
            let pending_before = self.actions.len();
            self.active = index;
            for event in events {
                if matches!(event, Event::AccountRemoved) {
                    removed.push(index);
                    continue;
                }
                #[cfg(target_os = "macos")]
                {
                    let wake = crate::gpu_idle::wake_for(
                        &event,
                        live,
                        self.open_chat.as_deref(),
                        self.syncing,
                    );
                    self.gpu_idle.note(wake, Instant::now());
                }
                self.events_hidden = !live;
                self.apply_backend_event(event, live);
                self.events_hidden = false;
            }
            let queued: Vec<_> = self.actions.drain(pending_before..).collect();
            deferred.extend(queued.into_iter().map(|action| (origin.clone(), action)));
            self.active = real_active;
        }
        self.deferred_account_actions.extend(deferred);
        for index in removed.into_iter().rev() {
            self.finish_removed(index);
        }
        // A lock or a hidden account's event may have closed a chat.
        self.settle_conversations();
    }

    fn apply_backend_event(&mut self, event: Event, live: bool) {
        match event {
            Event::LinkPreviewsDisabled(disabled) => {
                self.link_previews_disabled = disabled;
                // Only this event's own account is touched: the composer
                // state is the window's, and may belong to another account.
                let origin = self.account().id.clone();
                // Turned back on, the text is asked about afresh.
                if !disabled
                    && self
                        .preview_seen
                        .as_ref()
                        .is_some_and(|seen| seen.0 == origin)
                {
                    self.preview_seen = None;
                }
                // A card already above the composer goes with the setting,
                // and a hidden account's loading one, whose answer is lost.
                if disabled
                    && self.composer_preview.as_ref().is_some_and(|preview| {
                        preview.account == origin
                            && (!self.events_hidden || preview.state == LinkPreviewState::Loading)
                    })
                {
                    self.composer_preview = None;
                }
            }
            Event::LinkPreview { url, preview } => self.link_preview_arrived(url, preview),
            Event::ChatExportProgress { request, counts } => {
                if self
                    .chat_export
                    .as_ref()
                    .is_some_and(|(pending, _)| *pending == request)
                {
                    self.chat_export = Some((request, counts));
                }
            }
            Event::ChatExportFinished { request, result } => {
                if self
                    .chat_export
                    .as_ref()
                    .is_some_and(|(pending, _)| *pending == request)
                {
                    self.chat_export = None;
                    if live && matches!(self.dialog, Some(Dialog::ExportChat { .. })) {
                        self.dialog = None;
                    }
                    match result {
                        Ok(Some((path, counts))) => self.toast(
                            crate::i18n::gettext(self.locale, "Saved {path}. Messages: {messages}; attachments: {files}; unavailable: {missing}.")
                                .replace("{path}", &path.display().to_string())
                                .replace("{messages}", &counts.messages.to_string())
                                .replace("{files}", &counts.files.to_string())
                                .replace("{missing}", &counts.missing.to_string()),
                        ),
                        Ok(None) => {}
                        Err(error) => self.toast_error(error),
                    }
                }
            }
            Event::TimerSaving { chat, saving } => {
                if saving {
                    self.timer_saving.insert(chat);
                } else {
                    self.timer_saving.remove(&chat);
                }
            }
            Event::Blocklist { state, error } => {
                self.blocklist = state;
                if !self.events_hidden
                    && let Some(error) = error
                {
                    self.toast_error(error.message(self.locale).into_owned());
                }
            }
            Event::StorageStats {
                stats,
                token,
                cleared,
            } => {
                if cleared {
                    // The files are gone whichever measurement this answers:
                    // what is on screen downloads again rather than drawing
                    // as broken.
                    let dir = self.account().dirs.media_cache_dir();
                    for conversation in self.conversations.values_mut() {
                        for message in &mut conversation.messages {
                            message.content.forget_files_in(&dir);
                        }
                    }
                    if live {
                        let done = crate::i18n::gettext(self.locale, "Media cache cleared");
                        self.toast(done.into_owned());
                    }
                }
                if token == self.storage_token {
                    if cleared {
                        self.storage_clearing = false;
                    }
                    // A failed measurement leaves the last numbers in place.
                    if stats.is_some() {
                        self.storage_stats = stats;
                    }
                }
            }
            Event::MediaPruned(removed) => {
                let removed: std::collections::HashSet<PathBuf> = removed.into_iter().collect();
                for conversation in self.conversations.values_mut() {
                    for message in &mut conversation.messages {
                        message.content.forget_files(&|path| removed.contains(path));
                    }
                }
                // Settings shows the smaller cache.
                if self.page == Page::Settings {
                    self.storage_token += 1;
                    let token = self.storage_token;
                    self.backend.send(Command::LoadStorageStats { token });
                }
            }
            Event::Link(status) => self.handle_link(status, live),
            Event::Me {
                id,
                lid,
                name,
                about,
            } => {
                self.me = Some(id);
                self.me_lid = lid;
                self.me_name = name;
                self.me_about = about;
            }
            Event::Call(update) => self.handle_call_update(*update),
            Event::PhoneOnlyCall(update) => self.handle_phone_only_call(*update),
            Event::CallDevices(devices) => self.call_devices = *devices,
            Event::CallVideo {
                local,
                remote,
                from,
            } => self.handle_call_video(local, remote, from),
            Event::CallLog(entries) => {
                self.call_log = entries;
                self.call_log_loaded = true;
            }
            Event::Labels(labels) => {
                self.labels = labels;
                self.prune_labels();
            }
            Event::Scheduled(list) => self.scheduled_list(list),
            Event::ScheduledDue { message, late } => self.scheduled_due(message, late),
            Event::Drafts(drafts) => {
                // Unsent text stored by an earlier session. Text typed in
                // this session wins over the stored copy.
                for (chat, text, at) in drafts {
                    self.draft_times.entry(chat.clone()).or_insert(at);
                    // The chat reopened at startup shows its draft at once.
                    if live
                        && self.open_chat.as_deref() == Some(chat.as_str())
                        && self.editing.is_none()
                        && self.composer.is_empty()
                    {
                        // Startup restoration may establish priority, but a
                        // late answer must not move a chat where the reader
                        // has already started composing with attachments.
                        if self.pending.is_empty() {
                            self.open_draft_priority = !text.trim().is_empty();
                        }
                        self.composer = text;
                    } else {
                        self.drafts.entry(chat).or_insert(text);
                    }
                }
            }
            Event::Stars { chat, ids } => {
                self.stars.insert(chat, ids.into_iter().collect());
            }
            Event::StarChanged {
                chat,
                message,
                starred,
                local,
            } => {
                let ids = self.stars.entry(chat).or_default();
                if starred {
                    ids.insert(message);
                } else {
                    ids.remove(&message);
                }
                // Only a click here that WhatsApp confirmed says so. Stars
                // synced from the phone arrive in bursts at link time and
                // would stack a toast each.
                if local && live {
                    if starred {
                        self.toast(crate::i18n::gettext(self.locale, "Starred"));
                    } else {
                        self.toast(crate::i18n::gettext(self.locale, "Star removed"));
                    }
                }
                // The open list would otherwise show the old state.
                if self.show_starred {
                    self.backend.send(Command::LoadStarred);
                }
            }
            Event::StarredList(list) => self.starred = list,
            Event::Pins { chat, items } => {
                // A pin carries the message's own words, so a locked chat
                // keeps them off the window until its folder is open, the
                // way its messages do.
                if self.locked_folder_open() || !self.chat(&chat).is_some_and(|known| known.locked)
                {
                    self.pins.insert(
                        chat.clone(),
                        items.iter().map(|item| item.id.clone()).collect(),
                    );
                    self.chat_pins.insert(chat, items);
                }
            }
            Event::PinChanged {
                chat,
                message,
                pinned,
            } => {
                let ids = self.pins.entry(chat.clone()).or_default();
                if pinned {
                    ids.insert(message);
                } else {
                    ids.remove(&message);
                }
                if live {
                    // One literal per branch, so both reach the catalogs.
                    let label = if pinned {
                        crate::i18n::gettext(self.locale, "Pinned for 7 days")
                    } else {
                        crate::i18n::gettext(self.locale, "Pin removed")
                    };
                    self.toast(label);
                }
            }
            Event::Chats(chats) => {
                for chat in &chats {
                    if chat.unread == 0 {
                        self.clear_chat_notifications(&chat.id);
                    }
                }
                self.chats = chats;
                if live {
                    self.info_members = None;
                    self.drop_locked_panel();
                    self.drop_stale_member_tag_dialog();
                    // A chat the phone unlocked can be listed now.
                    self.request_info_media_if_unloaded();
                }
                if !self.events_hidden
                    && self
                        .image_preview
                        .as_ref()
                        .map(PreviewState::chat)
                        .is_some_and(|id| {
                            self.chat(id)
                                .is_none_or(|chat| chat.locked && !self.locked_folder_open())
                        })
                {
                    self.image_preview = None;
                }
                if !self.events_hidden
                    && self.pdf_viewer.as_ref().is_some_and(|viewer| {
                        self.chat(&viewer.chat)
                            .is_none_or(|chat| chat.locked && !self.locked_folder_open())
                    })
                {
                    self.pdf_viewer = None;
                }
                if !self.events_hidden {
                    let hidden: Vec<ChatId> = self
                        .document_chats()
                        .into_iter()
                        .filter(|chat| {
                            self.chat(chat)
                                .is_none_or(|chat| chat.locked && !self.locked_folder_open())
                        })
                        .collect();
                    self.close_documents(|chat| hidden.iter().any(|gone| gone == chat));
                }
                if let Some(open) = self.open_chat.clone() {
                    if self.chat(&open).is_none_or(|chat| chat.locked) {
                        if live {
                            self.invalidate_composer_undo();
                        }
                        self.open_chat = None;
                    } else {
                        // Show archived messages immediately, including offline.
                        self.ensure_loaded(&open);
                    }
                }
            }
            Event::ChatMedia { chat, items, .. } => {
                // An album for a chat the viewer has already left, or from an
                // account that is not on screen, arrives too late to matter.
                if live && self.viewer_media_chat.as_deref() == Some(chat.as_str()) {
                    self.viewer_media = items;
                }
            }
            Event::ChatUpdated(chat) => {
                self.handle_chat_updated(*chat, live);
                if live {
                    self.info_members = None;
                    self.drop_stale_member_tag_dialog();
                    // A chat unlocked alone opens the way for its waiting panel.
                    self.request_info_media_if_unloaded();
                }
            }
            Event::Messages {
                chat,
                messages,
                older,
                complete,
            } => {
                // A call filed while the Calls page is open joins its list.
                if live
                    && self.page == Page::Calls
                    && messages
                        .iter()
                        .any(|message| matches!(message.content, Content::Call { .. }))
                {
                    self.backend.send(Command::LoadCallLog);
                }
                // Only a conversation in memory takes the message. Any other
                // chat finds it in the archive when it opens; keeping it here
                // would hold every chat's messages for good.
                let Some(conversation) = self.resident_conversation(&chat) else {
                    if !older {
                        self.refresh_viewer_album(&chat);
                    }
                    return;
                };
                let was_empty = conversation.messages.is_empty();
                if older && !messages.is_empty() {
                    conversation.phone_delivered = true;
                }
                // Whoever just wrote throws a snowball, in season.
                let news = if older {
                    Vec::new()
                } else {
                    crate::ui::snow::news(conversation, &messages)
                };
                conversation.merge(messages, older);
                if older {
                    conversation.loading_older = false;
                    conversation.complete = complete;
                } else if was_empty {
                    conversation.complete = complete;
                }
                // Request phone history when sync created a chat without messages.
                let bare = !older && complete && conversation.messages.is_empty();
                // A message that arrives while the viewer is open joins its album.
                if !older {
                    self.refresh_viewer_album(&chat);
                }
                if live && self.open_chat.as_deref() == Some(chat.as_str()) {
                    if let Some(snow) = &mut self.snow {
                        snow.wrote(news);
                    }
                    if !older && was_empty {
                        self.scroll_to_bottom = true;
                    } else if !older && self.at_bottom {
                        // Only a reader already at the end follows arrivals;
                        // anyone scrolled up keeps reading where they are.
                        self.scroll_to_bottom = true;
                    }
                    // Someone reading the end as it arrives has nothing unread.
                    if !older && self.at_bottom && self.window_focused {
                        self.unread_divider = None;
                    }
                    if bare {
                        self.fetch_older(&chat, false);
                    }
                    // After the first page, load toward a pending search anchor once.
                    if !older && let Some(anchor) = self.scroll_anchor.clone() {
                        let load = self.conversations.get_mut(&chat).and_then(|conversation| {
                            if conversation.message(&anchor).is_none()
                                && !conversation.loading_older
                            {
                                conversation.messages.first().map(|oldest| {
                                    conversation.loading_older = true;
                                    (oldest.timestamp, oldest.id.clone())
                                })
                            } else {
                                None
                            }
                        });
                        if let Some(before) = load {
                            self.backend.send(Command::LoadUntil {
                                chat,
                                id: anchor,
                                before,
                            });
                        }
                    }
                }
            }
            Event::ChatShared { request, result } => {
                // Only the answer to the request being waited for counts:
                // an earlier request's, or one for a chat the panel no
                // longer shows, arrives too late to matter.
                let current = live
                    && request == self.info_media_request
                    && self.info_media_allowed()
                    && self.info.as_ref().is_some_and(|info| match &result {
                        Ok(media) => media.chat == info.chat,
                        Err(_) => true,
                    });
                if current {
                    self.info_media_pending = false;
                    match result {
                        Ok(media) => {
                            self.info_media_failed = false;
                            self.set_info_media(media);
                            if std::mem::take(&mut self.info_media_stale) {
                                self.request_info_media();
                            }
                        }
                        Err(_) => {
                            self.info_media_failed = true;
                            self.info_media_stale = false;
                        }
                    }
                }
            }
            // The worker's word that what the panel lists changed; the
            // transcript's own events are not read for it.
            Event::ChatSharedChanged(chat) => {
                if live {
                    self.refresh_info_media(&chat);
                }
            }
            Event::ChatHits {
                chat,
                query,
                from,
                until,
                messages,
                truncated,
            } => {
                // Hits for another chat, for a query the user has already
                // replaced, or for a day they have already moved off,
                // arrive too late to matter.
                let (want_from, want_until) = self.chat_search_range();
                if live
                    && self.open_chat.as_deref() == Some(chat.as_str())
                    && query == self.chat_search.trim()
                    && from == want_from
                    && until == want_until
                {
                    self.chat_search_hits = messages;
                    self.chat_search_truncated = truncated;
                    self.chat_search_pending = false;
                    self.chat_search_selected = None;
                }
            }
            Event::SearchHits { query, messages } => {
                if query == self.search.trim() {
                    // Locked chats' messages stay out of plain search.
                    self.search_hits = messages
                        .into_iter()
                        .filter(|message| self.chat(&message.chat).is_none_or(|chat| !chat.locked))
                        .collect();
                }
            }
            Event::Incoming { chat, message } => {
                self.stop_typing_on_message(&chat, &message);
                self.maybe_notify(&chat, &message);
            }
            Event::Reacted {
                chat,
                message,
                sender,
                emoji,
                at,
            } => {
                self.maybe_notify_reaction(&chat, &message, &sender, &emoji, at);
            }
            Event::Picked {
                chat,
                paths,
                documents,
            } => {
                // A picker opened from a bubble fills that bubble.
                if live && !documents && self.bubble_picked(&chat, &paths) {
                } else if live && self.open_chat.as_deref() == Some(chat.as_str()) {
                    if documents {
                        self.stage_documents(paths);
                    } else {
                        self.stage_files(paths);
                    }
                }
            }
            Event::InteractiveReplyState {
                chat,
                message,
                pending,
            } => {
                if pending {
                    self.interactive_sending.insert((chat, message));
                } else {
                    self.interactive_sending.remove(&(chat, message));
                }
            }
            Event::ForwardLimit {
                from_chat,
                messages,
                limit,
            } => {
                // The answer for the dialog on screen, not one asked earlier
                // or by an account that is not on screen.
                if live
                    && self.dialog
                        == Some(Dialog::Forward {
                            chat: from_chat,
                            messages,
                        })
                {
                    self.forward_limit = limit;
                    self.forward_recipients.truncate(limit);
                    if self.forward_recipients.len() < 2 {
                        self.forward_reviewing = false;
                    }
                }
            }
            Event::PollCreated { chat, error } => {
                self.poll_creating = false;
                if let Some(error) = error {
                    self.toast_error(error);
                } else if live && self.dialog == Some(Dialog::CreatePoll(chat)) {
                    self.dialog = None;
                    self.poll_draft = Default::default();
                }
            }
            Event::PollVoted {
                chat,
                message,
                error,
            } => {
                self.poll_voting.remove(&(chat, message));
                if let Some(error) = error {
                    self.toast_error(error);
                }
            }
            Event::MessageUpdated(message) => {
                let message = *message;
                // The starred panel holds its own copy. An edit has to
                // replace that row, or the open list keeps the old text.
                let in_starred = self.starred.iter().any(|entry| {
                    entry.message.chat == message.chat && entry.message.id == message.id
                });
                if matches!(message.content, Content::Revoked) {
                    // A revoke for everyone arrives as an update, not as a
                    // deletion. The star it still holds would keep the row
                    // in the open list with nothing left to unstar.
                    self.forget_star(&message.chat, &message.id);
                    // Its pin goes with it, from the line and the mark.
                    if let Some(ids) = self.pins.get_mut(&message.chat) {
                        ids.remove(&message.id);
                    }
                    if let Some(rows) = self.chat_pins.get_mut(&message.chat) {
                        rows.retain(|row| row.id != message.id);
                    }
                } else if in_starred {
                    for entry in &mut self.starred {
                        if entry.message.chat == message.chat && entry.message.id == message.id {
                            entry.message = message.clone();
                        }
                    }
                    self.reload_lists();
                }
                let mut restamped = None;
                if let Some(conversation) = self.conversations.get_mut(&message.chat)
                    && let Some(existing) = conversation.message_mut(&message.id)
                {
                    let state = existing.content.media().map(|media| media.state.clone());
                    let motion_state = match &existing.content {
                        Content::Image {
                            motion: Some(motion),
                            ..
                        } => Some(motion.state.clone()),
                        _ => None,
                    };
                    let sound_state = existing
                        .content
                        .sticker_sound()
                        .map(|sound| sound.state.clone());
                    let carousel_states = match &existing.content {
                        Content::Interactive {
                            card: Some(card), ..
                        } => card
                            .carousel
                            .iter()
                            .map(|card| card.image.as_ref().map(|media| media.state.clone()))
                            .collect::<Vec<_>>(),
                        _ => Vec::new(),
                    };
                    let moved = existing.timestamp != message.timestamp;
                    *existing = message;
                    for (index, state) in carousel_states.into_iter().enumerate() {
                        if let (Some(state), Some(media)) =
                            (state, existing.content.media_at_mut(Some(index)))
                        {
                            media.state = state;
                        }
                    }
                    if let (Some(state), Some(media)) = (state, existing.content.media_mut()) {
                        media.state = state;
                    }
                    if let (Some(state), Some(sound)) =
                        (sound_state, existing.content.sticker_sound_mut())
                    {
                        sound.state = state;
                    }
                    if let (
                        Some(state),
                        Content::Image {
                            motion: Some(motion),
                            ..
                        },
                    ) = (motion_state, &mut existing.content)
                    {
                        motion.state = state;
                    }
                    if moved {
                        // Our own message, restamped with the server's time.
                        restamped = Some(existing.chat.clone());
                        conversation.sort();
                    }
                }
                // A hidden account's events never touch the window's selection.
                if let Some(chat) = restamped.filter(|_| !self.events_hidden) {
                    self.order_selection(&chat);
                }
            }
            Event::Contacts(contacts) => {
                if live {
                    self.info_members = None;
                }
                // The worker's own allocations: kept, never copied.
                for contact in contacts {
                    self.contacts.insert(contact);
                }
            }
            Event::UploadProgress {
                chat,
                upload,
                sent,
                total,
            } => {
                if let Some(entry) = self
                    .uploads
                    .iter_mut()
                    .find(|entry| entry.id == upload && entry.chat == chat)
                {
                    // A retried upload starts again from where it resumes.
                    entry.sent = sent;
                    entry.total = total;
                }
            }
            Event::UploadEnded {
                chat,
                upload,
                message,
            } => self.end_upload(&chat, upload, message),
            Event::UploadCancelled { chat, upload } => {
                let caption = self
                    .uploads
                    .iter_mut()
                    .find(|entry| entry.id == upload && entry.chat == chat)
                    .and_then(|entry| entry.caption.take());
                self.end_upload(&chat, upload, None);
                // What was typed is not lost with the picture it went with.
                if let Some(caption) = caption {
                    self.restore_text(&chat, caption);
                }
            }
            Event::Typing {
                chat,
                sender,
                composing,
            } => {
                let typers = self.typing.entry(chat).or_default();
                let now = Instant::now();
                match typers.iter_mut().find(|(who, _)| *who == sender) {
                    Some((_, since)) if composing => *since = now,
                    // Someone who types a letter, stops, and types again
                    // sends a pause between each: the dots stay a moment
                    // after one, so they do not flicker on and off.
                    Some((_, since)) => {
                        let fading = now
                            .checked_sub(TYPING_TIMEOUT - TYPING_HOLD)
                            .unwrap_or(*since);
                        *since = (*since).min(fading);
                    }
                    None if composing => typers.push((sender, now)),
                    None => {}
                }
            }
            Event::Presence {
                id,
                online,
                last_seen,
            } => {
                let before = self.presence.get(&id).is_some_and(|before| before.known);
                let known = before || online || last_seen.is_some();
                self.presence.insert(
                    id,
                    Presence {
                        online,
                        last_seen,
                        known,
                    },
                );
            }
            Event::Avatar { id, full, path } => {
                // A changed picture arrives under the file name of the one it
                // replaces, which the window would otherwise keep showing.
                self.stale_avatars.extend(path.clone());
                let removed = path.is_none();
                self.stale_images
                    .extend(path.iter().map(|path| crate::util::image_uri(path)));
                let previous = if full {
                    self.avatar_full_requests.remove(&id);
                    self.avatars_full.insert(id, path)
                } else {
                    self.avatar_requests.remove(&id);
                    self.avatars.insert(id, path)
                };
                if removed {
                    self.removed_avatars.extend(previous.clone().flatten());
                }
                self.stale_images.extend(
                    previous
                        .flatten()
                        .map(|previous| crate::util::image_uri(&previous)),
                );
            }
            Event::Gifs { query, results } => {
                if query == self.gif_query {
                    self.gif_pending = false;
                    match results {
                        Ok(results) => {
                            self.gif_results = results;
                            self.gif_error = None;
                        }
                        Err(error) => {
                            self.gif_results.clear();
                            self.gif_error = Some(error);
                        }
                    }
                }
            }
            Event::Stickers {
                favorites,
                packs,
                recent,
                received,
                emojis,
                sounds,
            } => {
                self.stickers_saved = favorites;
                self.sticker_packs = packs;
                self.stickers = recent;
                self.stickers_received = received;
                self.stickers_pending = false;
                self.sticker_import_pending = false;
                // The picker belongs to the account on screen.
                if !live {
                    return;
                }
                self.sticker_emojis = emojis;
                self.sticker_sounds = sounds;
                // Show a pack made here as soon as it exists. Packs list
                // newest first, so the first match is the new one.
                if let Some(name) = self.sticker_pack_created.take() {
                    match self
                        .sticker_packs
                        .iter()
                        .find(|pack| pack.local && pack.name == name)
                    {
                        Some(pack) => self.sticker_shelf = StickerShelf::Pack(pack.dir.clone()),
                        None => self.sticker_pack_created = Some(name),
                    }
                }
                // A pack deleted on another surface cannot stay selected.
                if matches!(self.sticker_shelf, StickerShelf::Pack(_))
                    && self.selected_pack().is_none()
                {
                    self.sticker_shelf = StickerShelf::Recent;
                }
            }
            Event::MessageDeleted { chat, id } => {
                let open = live && self.open_chat.as_deref() == Some(chat.as_str());
                if let Some(conversation) = self.conversations.get_mut(&chat) {
                    // A message deleted from the open chat leaves with motion.
                    if open
                        && let Some(index) = conversation
                            .messages
                            .iter()
                            .position(|message| message.id == id)
                    {
                        let after = index
                            .checked_sub(1)
                            .map(|before| conversation.messages[before].id.clone());
                        let message = conversation.messages[index].clone();
                        crate::ui::leaving::record(
                            &mut conversation.leaving,
                            message,
                            after,
                            Instant::now(),
                        );
                    }
                    conversation.messages.retain(|message| message.id != id);
                }
                if live && self.editing.as_deref() == Some(id.as_str()) {
                    // The draft the edit set aside comes back.
                    self.end_edit();
                }
                self.forget_viewer_item(&chat, &id);
                // A photo that left the chat leaves the album on screen.
                self.refresh_viewer_album(&chat);
                // A deleted message leaves the line under the header and
                // the mark on its bubble behind.
                if let Some(pins) = self.chat_pins.get_mut(&chat) {
                    pins.retain(|pin| pin.id != id);
                }
                if let Some(ids) = self.pins.get_mut(&chat) {
                    ids.remove(&id);
                }
                // A deleted message leaves the starred list.
                self.forget_star(&chat, &id);
            }
            Event::ChatRemoved { chat } => {
                self.forget_chat(&chat);
                self.stars.remove(&chat);
                self.reload_lists();
            }
            Event::ChatCleared { chat, through } => {
                self.handle_chat_cleared(&chat, through, live);
                self.stars.remove(&chat);
                // Clearing the chat clears its pins in the archive too.
                self.pins.remove(&chat);
                self.chat_pins.remove(&chat);
                self.reload_lists();
            }
            Event::Media {
                card,
                chat,
                message,
                result,
            } => self.handle_media(&chat, &message, card, result),
            Event::Motion {
                chat,
                message,
                result,
            } => {
                // The viewer, on this photo, asked for the clip to play it.
                let previewed = !self.events_hidden
                    && self.open_chat.as_deref() == Some(chat.as_str())
                    && self.image_preview.as_ref().is_some_and(|preview| {
                        preview.chat() == chat && preview.message() == message
                    });
                if let Some(motion) = self.motion_mut(&chat, &message) {
                    match result {
                        Ok(path) => {
                            motion.path = Some(path.clone());
                            motion.state = MediaState::Idle;
                            if previewed {
                                self.actions.push(Action::ExpandVideo { message, path });
                            }
                        }
                        Err(error) => {
                            motion.state = MediaState::Failed(error);
                            if self
                                .motion_playing
                                .as_ref()
                                .is_some_and(|(c, m)| *c == chat && *m == message)
                            {
                                self.motion_playing = None;
                            }
                        }
                    }
                }
            }
            Event::StickerSound {
                chat,
                message,
                result,
            } => self.sticker_sound_arrived(chat, message, result),
            Event::Syncing(syncing) => {
                if self.syncing && !syncing {
                    self.toast("History loaded");
                }
                if live && !self.syncing && syncing {
                    self.announcer.say(
                        crate::announcer::Category::Status,
                        crate::i18n::gettext(self.locale, "Loading chat history"),
                    );
                }
                self.syncing = syncing;
                if !syncing {
                    self.sync_percent = None;
                }
            }
            Event::SyncProgress(percent) => self.sync_percent = Some(percent),
            Event::OlderFetched { chat, more, silent } => {
                // A chat not in memory pages the archive afresh when it opens,
                // and the worker keeps what the phone said about it.
                let Some(conversation) = self.resident_conversation(&chat) else {
                    return;
                };
                if silent {
                    // A background page is not an answer to a request the
                    // reader made: it must not clear the spinner of a
                    // request still in flight, and it must not count
                    // against the phone, or every successful prefetch would
                    // look like a miss and back off the next scroll.
                    //
                    // It does fill the archive with older messages, so a
                    // chat that had reached its start has not any more:
                    // without this, scrolling up asks the phone instead of
                    // reading what the page just filed, and the page stays
                    // out of sight until the chat is opened again.
                    conversation.complete = false;
                    return;
                }
                conversation.fetching_phone = false;
                conversation.phone_explicit = false;
                conversation.phone_exhausted = !more;
                conversation.phone_answered = Some(Instant::now());
                if conversation.phone_delivered {
                    conversation.phone_misses = 0;
                } else {
                    conversation.phone_misses = (conversation.phone_misses + 1).min(7);
                }
                conversation.phone_delivered = false;
                // Page the archive again after phone history arrives.
                conversation.complete = false;
            }
            Event::ReceiptsPrivacy { disabled } => self.account_receipts_off = disabled,
            Event::AccountPrivacy { values, failed } => {
                self.account_privacy.apply_fetch(values, failed);
                // The account value wins over the local switch: it is what
                // the phone and the other linked devices enforce.
                if let Some(choice) = self
                    .account_privacy
                    .get(crate::privacy::PrivacyKind::ReadReceipts)
                {
                    self.account_receipts_off = choice != crate::privacy::PrivacyChoice::Everyone;
                }
            }
            Event::AccountPrivacySaved { kind } => {
                // A confirmation nothing waits for belongs to an account
                // that has since been unlinked.
                if self.account_privacy.finish_set(kind)
                    && kind == crate::privacy::PrivacyKind::ReadReceipts
                {
                    self.account_receipts_off = self.account_privacy.get(kind)
                        != Some(crate::privacy::PrivacyChoice::Everyone);
                }
            }
            Event::AccountPrivacyFailed { kind } => self.account_privacy.fail_set(kind),
            Event::PinLimit(limit) => self.pin_limit = limit,
            Event::Receipts(receipts) => {
                // A late answer for a dialog that has since closed is stale.
                if live
                    && self.receipts_watch.as_ref().is_some_and(|(chat, message)| {
                        *chat == receipts.chat && *message == receipts.message
                    })
                {
                    self.message_receipts = Some(receipts);
                }
            }
            Event::ChatSoundPicked { chat, path } => {
                crate::notify::play_sound(crate::settings::NotificationSound::Custom(path.clone()));
                self.actions.push(Action::SetChatSound {
                    chat,
                    sound: Some(crate::settings::NotificationSound::Custom(path)),
                });
            }
            Event::DownloadFolderPicked(path) => {
                if live {
                    self.actions.push(Action::SetDownloadFolder(Some(path)));
                }
            }
            Event::WallpaperImagePicked(Ok(path)) => {
                // The copy may keep the earlier one's name: decode it anew.
                self.account_mut().settings.wallpaper_image = Some(path);
                self.account_mut().mark_settings_dirty();
                if live {
                    self.wallpaper_image.reload();
                }
            }
            Event::WallpaperImagePicked(Err(error)) => {
                let message = crate::i18n::gettext(self.locale, "Could not use this image");
                self.toast_error(format!("{message}: {error}"));
            }
            Event::ChatWallpaperPicked {
                chat,
                result: Ok(path),
            } => {
                self.account_mut()
                    .settings
                    .chat_wallpapers
                    .insert(chat, path);
                self.account_mut().mark_settings_dirty();
                if live {
                    // The copy may keep the earlier one's name: decode it anew.
                    self.wallpaper_image.reload();
                }
            }
            Event::ChatWallpaperPicked {
                result: Err(error), ..
            } => {
                if live {
                    let message = crate::i18n::gettext(self.locale, "Could not use this image");
                    self.toast_error(format!("{message}: {error}"));
                }
            }
            Event::NotificationSoundPicked { mention, path } => {
                if live {
                    crate::notify::play_sound(crate::settings::NotificationSound::Custom(
                        path.clone(),
                    ));
                    self.actions.push(Action::SetNotificationSound {
                        mention,
                        sound: crate::settings::NotificationSound::Custom(path),
                    });
                }
            }
            Event::InvitePreview { code, result } => {
                use crate::model::InviteState;
                if let Some(invite) = self.invite.as_mut().filter(|invite| invite.code == code) {
                    invite.state = match result {
                        Ok(info) => InviteState::Ready(info),
                        Err(error) => InviteState::Failed(error),
                    };
                }
            }
            Event::InviteJoined { code, result } => {
                if self
                    .invite
                    .as_ref()
                    .is_some_and(|invite| invite.code == code)
                {
                    match result {
                        Ok((id, pending)) => {
                            self.invite = None;
                            if live && self.dialog == Some(Dialog::JoinGroup) {
                                self.dialog = None;
                            }
                            if pending {
                                self.toast(
                                    "Request sent. An admin must approve it before you join.",
                                );
                            } else if live {
                                self.actions.push(Action::OpenChat(id));
                            }
                        }
                        Err(error) => {
                            if let Some(invite) = self.invite.as_mut() {
                                invite.state = crate::model::InviteState::Failed(error);
                            }
                        }
                    }
                }
            }
            Event::CropPhoto {
                target,
                path,
                width,
                height,
            } => {
                // A picture for a group being made waits for that group; one
                // picked on an account the window has left is dropped.
                let wanted = live
                    && (target != crate::photo_crop::PhotoFor::NewGroup
                        || self.new_group.is_some());
                if wanted {
                    self.photo_crop = Some(crate::photo_crop::PhotoCrop::new(
                        target, path, width, height,
                    ));
                }
            }
            Event::NewGroupPicture(result) => match result {
                Ok(path) => {
                    if let Some(draft) = self.new_group.as_mut() {
                        draft.picture = Some(path);
                    }
                }
                Err(_) if live => {
                    let said = crate::i18n::gettext(self.locale, "Could not use this picture.");
                    self.toast_error(said.into_owned());
                }
                Err(_) => {}
            },
            Event::GroupCreated { request, result } => self.group_created(request, result, live),
            Event::GroupInviteLink {
                chat,
                reset,
                result,
            } => self.group_invite_link(chat, reset, result, live),
            Event::GroupMembersAdded { chat, result } => {
                self.group_members_added(chat, result, live)
            }
            Event::GroupPermissionSaved { result, .. } => {
                if let Err(failure) = result
                    && live
                {
                    let said = failure.message(self.locale);
                    self.toast_error(said);
                }
            }
            Event::GroupHistoryShared(history) => {
                if live {
                    self.toast_history_share(history);
                }
            }
            Event::GroupMemberChanged {
                member,
                change,
                result,
                ..
            } => {
                if live {
                    match result {
                        Ok(()) => {
                            let name = self.display_name(&member);
                            let said =
                                crate::group_admin::changed_message(self.locale, change, &name);
                            self.toast(said);
                        }
                        Err(failure) => {
                            let said = failure.message(self.locale);
                            self.toast_error(said);
                        }
                    }
                }
            }
            Event::MemberTagSaved { chat, tag, result } => {
                self.member_tag_saving.remove(&chat);
                match result {
                    Ok(()) => {
                        if self
                            .member_tag_draft
                            .as_ref()
                            .is_some_and(|draft| draft.chat == chat)
                        {
                            self.member_tag_draft = None;
                        }
                        if live {
                            if self.dialog == Some(Dialog::MemberTag(chat)) {
                                self.dialog = None;
                            }
                            let said = if tag.is_some() {
                                crate::i18n::gettext(self.locale, "Member tag saved")
                            } else {
                                crate::i18n::gettext(self.locale, "Member tag removed")
                            };
                            self.toast(said.into_owned());
                        }
                    }
                    Err(failure) => {
                        let said = failure.member_tag_message(self.locale);
                        if live {
                            if self.dialog == Some(Dialog::MemberTag(chat.clone()))
                                && let Some(draft) = self
                                    .member_tag_draft
                                    .as_mut()
                                    .filter(|draft| draft.chat == chat)
                            {
                                draft.error = Some(said);
                            } else {
                                self.toast_error(said);
                            }
                        }
                    }
                }
            }
            Event::ContactFailed { request, error } => {
                if self.new_contact_request == Some(request) {
                    self.new_contact_request = None;
                    self.new_contact_dialog_request = None;
                    self.new_contact_pending = false;
                    if live {
                        self.toast_error(contact_failure_message(self.locale, &error));
                    }
                }
            }
            Event::ContactReady { request, id, name } => {
                if self.new_contact_request != Some(request) {
                    return;
                }
                let owned_by_dialog = self.new_contact_dialog_request.take() == Some(request);
                self.new_contact_request = None;
                self.new_contact_pending = false;
                if live {
                    if owned_by_dialog && matches!(self.dialog, Some(Dialog::NewContact)) {
                        self.dialog = None;
                    }
                    let name = name
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| crate::util::phone(&id));
                    self.actions.push(Action::StartChat {
                        id,
                        name,
                        dismiss_dialog: false,
                    });
                }
            }
            Event::Info(message) => self.toast(message),
            Event::ClipboardImage(result) => {
                self.handle_clipboard_image(result, write_clipboard_image);
            }
            Event::StickerPicture { path, source } => {
                // A file changed inside the creator keeps the emojis typed.
                let emojis = self
                    .sticker_draft
                    .as_ref()
                    .map(|draft| draft.emojis.clone())
                    .unwrap_or_default();
                self.stop_sticker_preview_sound();
                self.sticker_draft = Some(sticker_draft_of(path, source, emojis));
                self.sticker_clock_reset = true;
                if live {
                    self.picker = None;
                    self.dialog = Some(Dialog::StickerMaker);
                }
            }
            Event::StickerSoundLoaded { file, result } => {
                if let Some(draft) = self.sticker_draft.as_mut() {
                    draft.sound_loading = false;
                    match result {
                        Ok(length_ms) => {
                            draft.sound = Some(sound_draft_of(draft, file, length_ms));
                        }
                        // A video's own track that does not read is left off.
                        Err(_) if file.is_none() => draft.sound = None,
                        Err(_) => {}
                    }
                }
            }
            Event::StickerSoundPreview(result) => {
                let waiting = self
                    .sticker_draft
                    .as_mut()
                    .is_some_and(|draft| std::mem::take(&mut draft.preview_waiting));
                match result {
                    Ok(path) if waiting && self.dialog == Some(Dialog::StickerMaker) => {
                        self.video.stop();
                        self.voice_wanted = None;
                        self.voice_chat = None;
                        self.player.stop();
                        self.player.set_speed(1.0);
                        match self.player.toggle(STICKER_PREVIEW_KEY, &path) {
                            // The picture starts over with the sound.
                            Ok(()) => {
                                self.sticker_clock_reset = true;
                                self.sticker_preview_sound = Some(path);
                            }
                            Err(error) => self.toast_error(error),
                        }
                    }
                    Ok(_) => {}
                    Err(error) => self.toast_error(error),
                }
            }
            Event::StickerMade { error } => {
                let making = self
                    .sticker_draft
                    .as_ref()
                    .is_some_and(|draft| draft.making);
                if making {
                    if error.is_none() {
                        self.sticker_draft = None;
                        if self.dialog == Some(Dialog::StickerMaker) {
                            self.dialog = None;
                        }
                    } else if let Some(draft) = self.sticker_draft.as_mut() {
                        draft.making = false;
                    }
                }
            }
            Event::PictureInspected { target, result } => {
                // Only the picture still being waited for may open the cropper.
                // Anything else was cancelled or overtaken while its size was
                // being read, and opening on it would take the window off
                // whoever has it now.
                if self.picture_inspecting == Some(target) {
                    self.picture_inspecting = None;
                    match result {
                        Ok((width, height)) => {
                            // The attachment may have been removed while its
                            // size was being read, so it is found by name
                            // rather than by place.
                            let source = self.staged_at(target).and_then(|at| {
                                match &self.pending[at].item {
                                    Pending::File(path) => Some(path.clone()),
                                    Pending::Picture { .. } | Pending::Document(_) => None,
                                }
                            });
                            if let Some(path) = source {
                                self.picture_edit = Some(crate::model::PictureEdit::new(
                                    target,
                                    crate::model::PictureSource::File(path),
                                    width,
                                    height,
                                ));
                            }
                        }
                        Err(error) => self.toast_error(error),
                    }
                }
            }
            Event::PictureEdited { target, result } => {
                // The window is left alone: applying a crop takes the editor
                // with it, so an editor open here belongs to another picture
                // and closing it would throw away a crop nobody finished.
                match result {
                    // Applied only while that attachment is still staged. A
                    // result that arrives after its attachment was removed, or
                    // after another account took over the composer, is dropped
                    // rather than landing on whatever sits in its place now.
                    Ok(path) => match self.staged_at(target) {
                        Some(at) => {
                            self.pending[at].item = Pending::File(path);
                            if let Some(origin) = self.picture_applying.remove(&target) {
                                self.picture_origins.insert(target, origin);
                            }
                        }
                        None => {
                            self.picture_applying.remove(&target);
                        }
                    },
                    Err(error) => {
                        self.picture_applying.remove(&target);
                        self.toast_error(error);
                    }
                }
            }
            Event::StickerPackPreview(result) => {
                self.sticker_preview_pending = false;
                match result {
                    Ok(preview) => self.sticker_preview = Some(preview),
                    Err(error) => {
                        if live && self.dialog == Some(Dialog::StickerPack) {
                            self.dialog = None;
                        }
                        self.toast_error(error);
                    }
                }
            }
            Event::UpdateChecked(result) => {
                let asked = self.update_check == crate::updates::Check::Checking;
                match result {
                    Ok(Some(release)) => {
                        self.update_check = crate::updates::Check::Idle;
                        self.offer_update(release, asked);
                    }
                    Ok(None) if asked => self.update_check = crate::updates::Check::UpToDate,
                    Err(error) if asked => self.update_check = crate::updates::Check::Failed(error),
                    Ok(None) | Err(_) => {}
                }
            }
            Event::UpdateSupport(result) => {
                self.update_support = Some(result);
                self.update_inspecting = false;
                self.maybe_download_update();
            }
            Event::UpdateProgress { received, total } => {
                self.update_download =
                    crate::updates::DownloadState::Downloading { received, total };
            }
            Event::UpdateDownloaded(result) => {
                self.update_download = match result {
                    Ok(prepared) => crate::updates::DownloadState::Ready(prepared),
                    Err(error) => crate::updates::DownloadState::Failed(error),
                };
            }
            Event::UpdateInstalling(result) => match result {
                Ok(()) => self.actions.push(Action::QuitCompletely),
                Err(error) => self.update_download = crate::updates::DownloadState::Failed(error),
            },
            Event::SendRefused {
                chat,
                quoting,
                unsent,
                reason,
            } => self.send_refused(chat, quoting, unsent, reason),
            Event::GroupSaving { chat, saving } => {
                if saving {
                    self.group_saving.insert(chat);
                } else {
                    self.group_saving.remove(&chat);
                }
            }
            Event::Error(message) => {
                self.sticker_import_pending = false;
                // The worker sends the English catalog key. `gettext` only
                // accepts a static key, so unknown errors stay as the worker
                // wrote them.
                let shown = match message.as_str() {
                    "This chat already has three pinned messages" => crate::i18n::gettext(
                        self.locale,
                        "This chat already has three pinned messages",
                    )
                    .into_owned(),
                    crate::calls::GROUP_CALLS_NOT_ENABLED => crate::i18n::gettext(
                        self.locale,
                        "WhatsApp hasn't turned on group calls from a computer for your account yet. Ask someone in the group to call it, and answer here.",
                    )
                    .into_owned(),
                    crate::archive::PHONE_LABELS_OFFLINE => crate::i18n::gettext(
                        self.locale,
                        "Connect to WhatsApp to change labels that sync with your phone.",
                    )
                    .into_owned(),
                    crate::archive::PHONE_LABELS_NOT_WRITTEN => crate::i18n::gettext(
                        self.locale,
                        "Your phone didn't take the label change. Zeus shows what your phone has.",
                    )
                    .into_owned(),
                    crate::calls::CALL_LINKS_OFF => crate::i18n::gettext(
                        self.locale,
                        "Zeus can't join group calls yet: open the link on your phone.",
                    )
                    .into_owned(),
                    _ => crate::blocking::localize_error(self.locale, message),
                };
                self.toast_error(shown);
            }
            Event::AccountRemoved => {}
        }
        // A hidden account's events never touch the window's selection.
        if !self.events_hidden {
            self.prune_selection();
        }
    }

    fn prune_selection(&mut self) {
        let Some((chat, ids)) = self.selection.clone() else {
            return;
        };
        let conversation = self.conversations.get(chat.as_str());
        let selectable = |id: &str| {
            conversation
                .and_then(|conversation| conversation.message(id))
                .is_some_and(|message| can_select(&message.content))
        };
        let ids: Vec<String> = ids.into_iter().filter(|id| selectable(id)).collect();
        let anchor_gone = self
            .selection_anchor
            .as_deref()
            .is_some_and(|id| !selectable(id));
        let base = self
            .sweep
            .as_ref()
            .filter(|sweep| sweep.chat == chat)
            .map(|sweep| {
                sweep
                    .base
                    .iter()
                    .filter(|id| selectable(id))
                    .cloned()
                    .collect::<Vec<_>>()
            });
        if anchor_gone {
            self.selection_anchor = ids.last().cloned();
        }
        if let (Some(base), Some(sweep)) = (base, self.sweep.as_mut()) {
            sweep.base = base;
        }
        self.selection = Some((chat, ids));
    }

    /// Puts the selected messages of `chat` back in chat order after one of
    /// them moved, so selection actions keep following the chat.
    fn order_selection(&mut self, chat: &str) {
        let Some((selected, mut ids)) = self.selection.clone() else {
            return;
        };
        let Some(conversation) = self.conversations.get(chat).filter(|_| selected == chat) else {
            return;
        };
        ids.sort_by_key(|id| {
            conversation
                .messages
                .iter()
                .position(|message| message.id == *id)
        });
        self.selection = Some((selected, ids));
    }

    /// Updates one account's link state, discarding its drafts when it is unlinked.
    fn handle_link(&mut self, status: LinkStatus, live: bool) {
        // Only a drop after being connected is news; the startup sequence
        // (Starting, Connecting, Connected) stays silent. An account that is
        // not on screen is never announced.
        if live
            && matches!(status, LinkStatus::Disconnected { .. })
            && matches!(self.link, LinkStatus::Connected)
        {
            self.announced_offline = true;
            self.announcer.say(
                crate::announcer::Category::Status,
                crate::i18n::gettext(self.locale, "Connection lost"),
            );
        } else if live
            && matches!(status, LinkStatus::Connecting | LinkStatus::Starting)
            && self.announced_offline
            && !self.announced_connecting
        {
            self.announced_connecting = true;
            self.announcer.say(
                crate::announcer::Category::Status,
                crate::i18n::gettext(self.locale, "Connecting"),
            );
        }
        match &status {
            LinkStatus::Connected => {
                // The first link ends the first-run setup: from now on an
                // unlinked account opens straight on the link.
                if !self.settings.setup_done {
                    self.settings.setup_done = true;
                    self.mark_settings_dirty();
                }
                for conversation in self.conversations.values_mut() {
                    for message in &mut conversation.messages {
                        if let Content::Poll { state, .. } = &mut message.content {
                            state.refresh_needed = true;
                            state.refreshing = false;
                        }
                    }
                }
                // The toast announces itself, which covers "Connected".
                // A retry passes through Connecting, so the episode flag counts too.
                if (live && self.announced_offline)
                    || matches!(self.link, LinkStatus::Disconnected { .. })
                {
                    self.toast("Back online");
                }
                if live {
                    self.announced_offline = false;
                    self.announced_connecting = false;
                    self.dialog = match self.dialog.take() {
                        Some(Dialog::PairWithPhone) => None,
                        other => other,
                    };
                }
                if let Some(open) = self.open_chat.clone() {
                    self.ensure_loaded(&open);
                }
            }
            LinkStatus::LoggedOut => {
                if live {
                    self.invalidate_composer_undo();
                }
                // Account-scoped lookup results are discarded by the worker.
                // End their UI requests too, so a later account can retry.
                self.new_contact_request = None;
                self.new_contact_dialog_request = None;
                self.new_contact_pending = false;
                let account = self.account().id.clone();
                self.poll_voting.clear();
                self.interactive_sending.clear();
                self.poll_creating = false;
                self.poll_draft = Default::default();
                self.notifications.clear_account(&account);
                self.chats.clear();
                self.conversations.clear();
                self.left_chats.clear();
                self.phone_history.clear();
                self.contacts.clear();
                self.avatars.clear();
                self.starred.clear();
                self.show_starred = false;
                self.stars.clear();
                self.pins.clear();
                self.chat_pins.clear();
                self.account_privacy = crate::privacy::Snapshot::default();
                self.blocklist = Default::default();
                self.timer_saving.clear();
                self.member_tag_saving.clear();
                self.member_tag_draft = None;
                self.account_receipts_off = false;
                self.open_chat = None;
                // Every recorded place named a chat of the account that just
                // went away, but only when that account is the one on screen.
                if !self.events_hidden {
                    self.nav_history.clear();
                    // So did the info panel's chat and its listing.
                    self.close_info();
                    if matches!(self.dialog, Some(Dialog::MemberTag(_))) {
                        self.dialog = None;
                    }
                }
                // Unsent text belongs to the account that was unlinked.
                self.drafts.clear();
                self.draft_mentions.clear();
                self.attachment_drafts.clear();
                if live {
                    self.pending.clear();
                    self.pending_view_once = false;
                    self.reply_to = None;
                    self.composer.clear();
                    self.composer_mentions.clear();
                    // The viewer, its album and the thumbnails it cached belong
                    // to the account that left: close it and release the clip.
                    self.video.stop();
                    self.image_preview = None;
                    self.pdf_viewer = None;
                    self.close_documents(|_| true);
                    self.viewer_media.clear();
                    self.viewer_media_chat = None;
                    self.viewer_media_state.clear();
                }
                self.link = status;
                // The password guarded chats that are gone now; a forgotten
                // one is recovered exactly this way, once no number remains.
                if !self.any_linked() {
                    self.forget_app_lock();
                }
                self.toast_error("This device was unlinked from your phone");
                return;
            }
            LinkStatus::Failed(message) => self.toast_error(message.clone()),
            _ => {}
        }
        self.link = status;
    }

    fn handle_chat_updated(&mut self, chat: Chat, live: bool) {
        // A hidden account's remembered chat is not being read: marking it
        // read would send receipts for messages nobody has seen.
        let remembered = self.open_chat.as_deref() == Some(chat.id.as_str());
        let is_open = live && remembered && self.chat_view();
        // Beside the open chat, the other pane's chat is read as it is.
        let on_screen = live && self.on_screen(&chat.id) && self.chat_view();
        let mut chat = chat;
        if chat.unread == 0 {
            self.clear_chat_notifications(&chat.id);
            // Read on another device: the chat's next message may notify at once.
            if self.chat(&chat.id).is_some_and(|known| known.unread > 0) {
                self.reset_notification_throttle(&chat.id);
            }
        }
        if on_screen
            && (!chat.locked || self.locked_folder_open())
            && chat.unread > 0
            && self.window_focused
            && !self.window_hidden
        {
            chat.unread = 0;
            chat.unread_mention = None;
            self.mark_read(&chat.id);
        }
        // Inside the authenticated folder the chat stays open; otherwise a
        // lock closes and clears everything it left behind.
        if chat.locked && !self.locked_folder_open() {
            self.hide_locked_chat(&chat.id);
        }
        // Leaving with "and archive" archives the chat once the phone agreed,
        // so this is where the open conversation closes, not before. Only a
        // chat that just became archived: a message arriving in one that was
        // already archived does not close it.
        if (is_open || (!live && remembered))
            && chat.archived
            && self.chat(&chat.id).is_none_or(|known| !known.archived)
        {
            if live {
                self.actions.push(Action::CloseChat);
            } else {
                self.open_chat = None;
            }
        }
        let newly_locked = chat.locked && self.chat(&chat.id).is_none_or(|known| !known.locked);
        let locked_id = chat.id.clone();
        match self.chats.iter_mut().find(|known| known.id == chat.id) {
            Some(existing) => *existing = chat,
            None => self.chats.push(chat),
        }
        self.chats
            .sort_by_key(|chat| std::cmp::Reverse(chat.last_activity));
        // The starred query hides locked chats. Drop the row now, before the
        // reload comes back, so the open panel does not keep painting it.
        if newly_locked {
            self.starred.retain(|entry| entry.message.chat != locked_id);
            self.reload_lists();
        }
    }

    /// Rechecks source-chat authorization for every retained private quote.
    fn reply_source_visible(&self, target: &crate::model::ReplyTarget, destination: &str) -> bool {
        target.chat.is_none()
            || self
                .chat(target.source_chat(destination))
                .is_some_and(|chat| !chat.locked || self.locked_folder_open())
    }

    /// Resolves a quote preview only while its source chat is visible to the user.
    pub(crate) fn reply_preview(
        &self,
        target: &crate::model::ReplyTarget,
        destination: &str,
    ) -> Option<&Message> {
        let source = target.source_chat(destination);
        if !self.reply_source_visible(target, destination) {
            return None;
        }
        self.conversations.get(source)?.message(target)
    }

    fn close_locked_folder(&mut self) {
        self.locked_folder = false;
        self.chat_lock_session = None;
        self.clear_chat_lock_entry();
        self.chat_lock_check.borrow_mut().take();
        if let Some(id) = self.open_chat.clone()
            && self.chat(&id).is_some_and(|chat| chat.locked)
        {
            self.hide_locked_chat(&id);
        }
        // A live call in a locked chat goes back behind the bar.
        self.hide_private_call();
        self.drop_locked_panel();
        self.drop_stale_member_tag_dialog();
    }

    /// Takes a locked chat's info panel away once it may no longer be shown:
    /// lock authentication ended, or the chat was locked under its panel.
    /// The listing, the pictures' textures and the answer being waited for
    /// go with it.
    fn drop_locked_panel(&mut self) {
        if self.info.is_some() && !self.info_media_allowed() {
            self.close_info();
        }
    }

    /// Closes the Member Tag dialog if its group is no longer eligible (left,
    /// removed, locked outside the locked folder, or member tags disabled).
    fn drop_stale_member_tag_dialog(&mut self) {
        let Some(Dialog::MemberTag(chat)) = self.dialog.clone() else {
            return;
        };
        let eligible = {
            let ours = self.our_ids();
            self.chat(&chat).is_some_and(|row| {
                (!row.locked || self.locked_folder_open()) && row.can_edit_member_tag(&ours)
            })
        };
        if !eligible {
            self.dialog = None;
            if self
                .member_tag_draft
                .as_ref()
                .is_some_and(|draft| draft.chat == chat)
            {
                self.member_tag_draft = None;
            }
        }
    }

    fn clear_chat_lock_entry(&mut self) {
        self.chat_lock_entry.clear();
        self.chat_lock_confirm.clear();
        self.chat_lock_error = false;
    }

    fn enter_locked_folder(&mut self) {
        self.chat_lock_session = self.settings.chat_lock_code_hash.clone();
        self.locked_folder = true;
        self.search.clear();
        self.search_hits.clear();
        self.chat_lock_check.borrow_mut().take();
        self.clear_chat_lock_entry();
        self.dialog = None;
        self.chat_filter = ChatFilter::All;
        self.show_archived = false;
        self.page = Page::Chats;
        self.sidebar_visible = true;
        // A locked chat's panel opened before this can be listed now.
        self.request_info_media_if_unloaded();
    }

    /// Empties a chat that stays listed. Search hits and anything pointing at
    /// one of its messages would otherwise refer to rows that are gone, and a
    /// pending edit would send `EditText` for a message that no longer exists.
    fn handle_chat_cleared(&mut self, id: &str, through: i64, live: bool) {
        // A confirmation that is open for this chat is about messages that are
        // already gone: clearing again would take what arrived since.
        if matches!(&self.dialog, Some(Dialog::ConfirmClearChat(chat)) if chat == id) {
            self.dialog = None;
        }
        self.clear_chat_notifications(id);
        // Clearing a chat also removes its stored draft.
        self.drafts.remove(id);
        self.draft_mentions.remove(id);
        self.attachment_drafts.remove(id);
        self.search_hits
            .retain(|message| message.chat != id || message.timestamp > through);
        // Nothing earlier is left here, and the phone no longer has it either.
        let open = self.open_chat.as_deref() == Some(id);
        let editing = self.editing.clone();
        let reply = self.reply_to.clone();
        let reaction = self.reaction_target.clone();
        let (editing_gone, reply_gone, reaction_gone) =
            if let Some(conversation) = self.resident_conversation(id) {
                conversation
                    .messages
                    .retain(|message| message.timestamp > through);
                conversation.requested = true;
                conversation.complete = true;
                conversation.phone_exhausted = true;
                conversation.loading_older = false;
                (
                    editing
                        .as_ref()
                        .is_some_and(|edit| conversation.message(edit).is_none()),
                    reply.as_ref().is_some_and(|reply| {
                        reply.source_chat(id) == id && conversation.message(&reply.id).is_none()
                    }),
                    reaction
                        .as_ref()
                        .is_some_and(|(_, target)| conversation.message(target).is_none()),
                )
            } else {
                // A chat not in memory reads what is left from the archive
                // when it opens. Only the phone's word goes with it: what was
                // cleared is not asked for again.
                self.phone_history
                    .entry(id.to_owned())
                    .or_default()
                    .exhausted = true;
                (false, false, false)
            };
        if open && live {
            // A reply that an edit set aside goes too if its message did.
            let stashed_reply_gone =
                self.edit_stash
                    .as_ref()
                    .and_then(|stash| stash.attachments.quoting.as_ref())
                    .is_some_and(|reply| {
                        reply.source_chat(id) == id
                            && self.conversations.get(id).is_none_or(|conversation| {
                                conversation.message(&reply.id).is_none()
                            })
                    });
            if stashed_reply_gone && let Some(stash) = self.edit_stash.as_mut() {
                stash.attachments.quoting = None;
            }
            if editing_gone {
                self.end_edit();
            }
            if reply_gone {
                self.reply_to = None;
            }
            if reaction_gone {
                self.reaction_target = None;
                self.reaction_anchor = None;
                self.picker = None;
            }
        }
        // The album the viewer is browsing was built from the rows that just
        // went: ask for it again, so it offers what the chat still has.
        self.refresh_viewer_album(id);
    }

    /// The pack the sticker tab shows, when it still exists.
    pub fn selected_pack(&self) -> Option<&StickerPack> {
        let StickerShelf::Pack(dir) = &self.sticker_shelf else {
            return None;
        };
        self.sticker_packs.iter().find(|pack| pack.dir == *dir)
    }

    /// Whether the search pane is on screen: it belongs to the open chat and
    /// only the chat view shows it.
    pub fn chat_search_visible(&self) -> bool {
        self.chat_search_open && self.chat_view() && self.open_chat.is_some()
    }

    /// Opens the search pane beside the open chat, or focuses its field when
    /// it is already open.
    fn open_chat_search(&mut self) {
        if self.open_chat.is_none() || !self.chat_view() {
            return;
        }
        // The pane takes the info panel's place beside the chat.
        self.close_info();
        if !self.chat_search_open {
            self.chat_search_open = true;
            self.chat_search_month = crate::util::today();
        }
        self.focus_chat_search = true;
        self.focus_search = false;
        self.focus_composer = false;
    }

    /// Whether the info panel is on screen: it sits beside the open chat and
    /// only the chat view shows it.
    pub fn info_visible(&self) -> bool {
        self.info.is_some() && self.chat_view() && self.open_chat.is_some()
    }

    /// Opens the info panel on a chat's overview, in the search pane's
    /// place. The listing is asked for once per chat shown; opening the
    /// same chat again only returns to the overview.
    fn open_info(&mut self, chat: ChatId) {
        if self.open_chat.is_none() || !self.chat_view() {
            return;
        }
        self.close_chat_search();
        self.contact_edit = None;
        self.group_name_edit = None;
        self.group_description_edit = None;
        self.emoji_start = None;
        self.mention_start = None;
        if self.info.as_ref().is_none_or(|info| info.chat != chat) {
            // The listing asked for the chat shown before is not this
            // chat's: its answer is refused and nothing stays due, even
            // when this chat cannot be asked for yet.
            self.reset_info_media();
            self.info_members = None;
            self.info_invite = None;
            self.info = Some(InfoPanel {
                chat,
                view: InfoView::Overview,
            });
            self.request_info_media();
        } else if let Some(info) = self.info.as_mut() {
            info.view = InfoView::Overview;
            self.request_info_media_if_unloaded();
        }
    }

    /// Asks for the panel's listing when it may be listed and nothing is
    /// loaded, on its way or failed: the same panel opened again, or lock
    /// authentication opening the way for a locked chat's panel.
    fn request_info_media_if_unloaded(&mut self) {
        if self.info.is_some()
            && self.info_media_allowed()
            && self.info_media.is_none()
            && !self.info_media_pending
            && !self.info_media_failed
        {
            self.request_info_media();
        }
    }

    fn close_info(&mut self) {
        self.info = None;
        self.reset_info_media();
        self.info_members = None;
        self.info_invite = None;
        self.info_focus = None;
        self.contact_edit = None;
        self.group_name_edit = None;
        self.group_description_edit = None;
    }

    /// Drops the listing and invalidates the request still out for it: an
    /// answer on its way is for a chat the panel no longer shows.
    fn reset_info_media(&mut self) {
        self.info_media = None;
        self.info_released.append(&mut self.info_uris);
        self.info_media_request += 1;
        self.info_media_pending = false;
        self.info_media_stale = false;
        self.info_media_failed = false;
    }

    /// The one place the open chat changes: the info panel belongs beside
    /// the chat it was opened over, and goes with it.
    fn set_open_chat(&mut self, id: Option<ChatId>) {
        if self.open_chat != id {
            self.close_info();
            if let Some(left) = self.open_chat.clone() {
                self.account_mut().note_left(&left);
            }
        }
        self.open_chat = id;
    }

    /// Whether the panel may list its chat's media: a locked chat's stays
    /// in the locked folder, so a member's panel opened from an unlocked
    /// group shows who they are and nothing shared with them.
    pub fn info_media_allowed(&self) -> bool {
        self.info.as_ref().is_some_and(|info| {
            !self.chat(&info.chat).is_some_and(|chat| chat.locked) || self.locked_folder_open()
        })
    }

    fn request_info_media(&mut self) {
        if !self.info_media_allowed() {
            return;
        }
        if let Some(info) = &self.info {
            self.info_media_request += 1;
            self.info_media_pending = true;
            self.info_media_failed = false;
            self.backend.send(Command::ListChatShared {
                chat: info.chat.clone(),
                request: self.info_media_request,
            });
        }
    }

    /// Keeps the panel's listing current after `chat` gained, changed or
    /// lost a message: one request at a time, and one more once it is in.
    fn refresh_info_media(&mut self, chat: &str) {
        if self.info.as_ref().is_none_or(|info| info.chat != chat) || !self.info_media_allowed() {
            return;
        }
        if self.info_media_pending {
            self.info_media_stale = true;
        } else {
            self.request_info_media();
        }
    }

    /// Keeps a listing, with the texture name of each of its pictures, so
    /// the panel draws them under fixed names and frees them together when
    /// it closes. The pictures the last listing had and this one has not
    /// are freed on the panel's next frame.
    pub(crate) fn set_info_media(&mut self, media: ChatMedia) {
        let uris: Vec<String> = media
            .media
            .iter()
            .map(|row| crate::ui::info::thumbnail_uri(&row.chat, &row.id))
            // The Links tab's previews follow the pictures.
            .chain(
                media
                    .links
                    .iter()
                    .filter_map(|link| crate::ui::info::link_uri(&media.chat, link)),
            )
            .collect();
        let listed: HashSet<&str> = uris.iter().map(String::as_str).collect();
        // One dropped earlier and listed again before a frame stays.
        self.info_released
            .retain(|uri| !listed.contains(uri.as_str()));
        let dropped = self
            .info_uris
            .drain(..)
            .filter(|uri| !listed.contains(uri.as_str()));
        self.info_released.extend(dropped);
        self.info_textures.extend(uris.iter().cloned());
        self.info_uris = uris;
        self.info_media = Some(media);
    }

    fn close_chat_search(&mut self) {
        self.chat_search_open = false;
        self.chat_search_send_at = None;
        self.chat_search.clear();
        self.chat_search_hits.clear();
        self.chat_search_truncated = false;
        self.chat_search_pending = false;
        self.chat_search_selected = None;
        self.chat_search_day = None;
        self.chat_search_calendar = false;
        self.focus_chat_search = false;
    }

    /// The Unix-second range the day filter stands for, if a day is picked.
    fn chat_search_range(&self) -> (Option<i64>, Option<i64>) {
        match self.chat_search_day.and_then(crate::util::day_bounds) {
            Some((from, until)) => (Some(from), Some(until)),
            None => (None, None),
        }
    }

    /// Asks for the open chat's matches, for the query and day in force.
    fn request_chat_search(&mut self) {
        self.chat_search_selected = None;
        let query = self.chat_search.trim().to_owned();
        let (from, until) = self.chat_search_range();
        let Some(chat) = self
            .open_chat
            .clone()
            .filter(|_| !query.is_empty() || from.is_some())
        else {
            self.chat_search_hits.clear();
            self.chat_search_truncated = false;
            self.chat_search_pending = false;
            return;
        };
        // The earlier matches stay listed until the answer replaces them, so
        // the list does not blink empty on every keystroke.
        self.chat_search_pending = true;
        self.backend.send(Command::SearchChatMessages {
            chat,
            query,
            from,
            until,
        });
    }

    /// Parks the open locked chat's draft before hiding its conversation and controls.
    fn hide_locked_chat(&mut self, id: &str) {
        // A locked chat still exists, so its unsent text waits as a draft.
        // Text emptied in the composer clears the stored copy too. A hidden
        // account's composer text is already parked among its drafts.
        if self.events_hidden {
            self.leave_chat(id);
            return;
        }
        if self.open_chat.as_deref() == Some(id) {
            self.save_attachment_draft(id);
        }
        if self.open_chat.as_deref() == Some(id)
            && self.editing.is_none()
            && self.composer.is_empty()
        {
            self.store_draft(id, "");
        }
        if self.open_chat.as_deref() == Some(id)
            && self.editing.is_none()
            && !self.composer.is_empty()
            && !self.is_untouched_prefill(id, &self.composer)
        {
            let draft = std::mem::take(&mut self.composer);
            let mentions = std::mem::take(&mut self.composer_mentions);
            self.drafts.insert(id.to_owned(), draft);
            self.draft_times.insert(id.to_owned(), crate::util::now());
            self.draft_mentions.insert(id.to_owned(), mentions);
            self.store_draft(
                id,
                self.drafts.get(id).map(String::as_str).unwrap_or_default(),
            );
        }
        self.prefilled = None;
        self.leave_chat(id);
    }

    /// Takes back a send the worker refused. Nothing typed or recorded is
    /// lost, and a refused reply is never sent again without its quote unless
    /// the user cancels the reply first.
    fn send_refused(
        &mut self,
        chat: ChatId,
        quoting: Option<crate::model::ReplyTarget>,
        unsent: Unsent,
        reason: Refusal,
    ) {
        // A private reply quotes another chat, so its recovery needs the
        // destination chat to still exist.
        if quoting.as_ref().is_some_and(|target| target.chat.is_some())
            && self.chat(&chat).is_none()
        {
            return;
        }
        let open = !self.events_hidden && self.open_chat.as_deref() == Some(chat.as_str());
        // Re-arm the reply banner, unless the user has moved on to another
        // reply or an edit since.
        if let Some(target) = quoting.clone() {
            if open && self.reply_to.is_none() && self.editing.is_none() {
                self.reply_to = Some(target);
                self.focus_composer = true;
            } else if !open && target.chat.is_some() {
                // The private quote waits in the chat's draft, like a
                // refused attachment's reply.
                self.attachment_drafts
                    .entry(chat.clone())
                    .or_default()
                    .quoting
                    .get_or_insert(target);
            }
        }
        match unsent {
            Unsent::Text(text) => self.restore_text(&chat, text),
            // The dialog takes the spot back while its chat is on screen and
            // nothing has opened since. Otherwise the coordinates go to that
            // chat's composer or draft as text, like a refused message, so a
            // late refusal never replaces a newer dialog and is never lost.
            Unsent::Location {
                latitude,
                longitude,
            } => {
                let spot = crate::geo::Spot {
                    latitude,
                    longitude,
                }
                .text();
                if open && self.dialog.is_none() {
                    self.location_draft = spot;
                    self.dialog = Some(Dialog::SendLocation(chat));
                } else {
                    self.restore_text(&chat, spot);
                }
            }
            Unsent::Voice(samples) => {
                self.unsent_voice = Some((chat, samples));
                self.focus_composer = open;
            }
            Unsent::Files {
                paths,
                documents,
                view_once,
                caption,
            } => {
                let pending = if documents {
                    Pending::Document
                } else {
                    Pending::File
                };
                self.restore_attachments(&chat, paths.into_iter().map(pending), quoting, view_once);
                self.restore_text(&chat, caption.unwrap_or_default());
            }
            Unsent::Image {
                width,
                height,
                rgba,
                view_once,
                caption,
            } => {
                self.restore_attachments(
                    &chat,
                    [Pending::Picture {
                        width: width as usize,
                        height: height as usize,
                        rgba: std::sync::Arc::new(rgba),
                        texture: None,
                    }],
                    quoting,
                    view_once,
                );
                self.restore_text(&chat, caption.unwrap_or_default());
            }
            Unsent::Sticker | Unsent::Gif => {}
        }
        let message = match reason {
            Refusal::Offline => {
                crate::i18n::gettext(self.locale, "Not sent: Zeus is not connected to WhatsApp.")
            }
            Refusal::QuoteUnavailable => crate::i18n::gettext(
                self.locale,
                "Not sent: the message you’re replying to isn’t available on this computer. Cancel the reply to send without a quote.",
            ),
            Refusal::UnsupportedViewOnce => crate::i18n::gettext(
                self.locale,
                "Not sent: view-once mode is available for one photo at a time.",
            ),
            Refusal::Blocked => {
                crate::i18n::gettext(self.locale, "Unblock this contact to send messages.")
            }
        };
        self.toast_error(message.into_owned());
    }

    /// Returns refused attachments to the live composer or their owning account's chat draft.
    fn restore_attachments(
        &mut self,
        chat: &str,
        pending: impl IntoIterator<Item = Pending>,
        quoting: Option<crate::model::ReplyTarget>,
        view_once: bool,
    ) {
        if !self.events_hidden && self.open_chat.as_deref() == Some(chat) {
            let preserve_view_once = self.pending_view_once || view_once;
            for item in pending {
                self.stage(item);
            }
            // Recovery can merge with a newer draft. Keep the privacy choice;
            // send_pending refuses an unsupported combination until the user
            // removes the extra attachments or explicitly turns the option off.
            self.pending_view_once = preserve_view_once;
        } else if self.chat(chat).is_some() {
            // Named here as well, so the draft carries an identity back with
            // the attachment rather than handing out a new one later.
            let staged: Vec<Staged> = pending
                .into_iter()
                .map(|item| {
                    let id = self.next_attachment_id();
                    Staged { id, item }
                })
                .collect();
            let draft = self.attachment_drafts.entry(chat.to_owned()).or_default();
            draft.pending.extend(staged);
            draft.view_once |= view_once;
            if draft.quoting.is_none() {
                draft.quoting = quoting;
            }
        }
    }

    /// Returns refused text to its chat's composer, or to its stored draft
    /// when another chat is open. Text typed since the send is kept.
    fn restore_text(&mut self, chat: &str, text: String) {
        if text.trim().is_empty() {
            return;
        }
        if !self.events_hidden && self.open_chat.as_deref() == Some(chat) {
            if self.composer.trim().is_empty() && self.editing.is_none() {
                self.composer = text;
                self.composer_mentions.clear();
                self.emoji_start = None;
                self.mention_start = None;
                self.focus_composer = true;
                self.store_draft(chat, &self.composer);
            }
        } else if self
            .drafts
            .get(chat)
            .is_none_or(|draft| draft.trim().is_empty())
        {
            self.store_draft(chat, &text);
            self.drafts.insert(chat.to_owned(), text);
        }
    }

    /// Mirrors a chat's draft into the encrypted archive, so unsent text
    /// survives a restart. An empty text clears the stored row.
    fn store_draft(&self, chat: &str, text: &str) {
        self.backend.send(Command::SaveDraft {
            chat: chat.to_owned(),
            text: text.to_owned(),
        });
    }

    /// Plays the creator's sound preview again from its start, with the
    /// picture, while the creator is open and nobody stopped it.
    fn loop_sticker_preview_sound(&mut self) {
        let open = self.dialog == Some(Dialog::StickerMaker)
            && self
                .sticker_draft
                .as_ref()
                .is_some_and(|draft| draft.sound.is_some() && !draft.making);
        let Some(path) = self.sticker_preview_sound.clone().filter(|_| open) else {
            self.sticker_preview_sound = None;
            return;
        };
        match self.player.toggle(STICKER_PREVIEW_KEY, &path) {
            Ok(()) => self.sticker_clock_reset = true,
            Err(error) => {
                self.sticker_preview_sound = None;
                self.toast_error(error);
            }
        }
    }

    /// Stops the sticker creator's sound preview, if it plays.
    fn stop_sticker_preview_sound(&mut self) {
        self.sticker_preview_sound = None;
        if let Some(draft) = self.sticker_draft.as_mut() {
            draft.preview_waiting = false;
        }
        if matches!(
            self.player.status(STICKER_PREVIEW_KEY).state,
            crate::audio::State::Playing | crate::audio::State::Loading
        ) {
            self.player.stop();
        }
    }

    fn sticker_sound_mut(&mut self, chat: &str, id: &str) -> Option<&mut crate::model::Media> {
        self.conversations
            .get_mut(chat)?
            .message_mut(id)?
            .content
            .sticker_sound_mut()
    }

    /// Plays a sound sticker's sound, downloading it first, or stops it. A
    /// click while it plays, or while it is still on its way, stops it.
    fn toggle_sticker_sound(&mut self, chat: ChatId, message: String) {
        let key = crate::model::sticker_sound_key(&message);
        let wanted = (chat.clone(), message.clone());
        if self.sticker_sound_wanted.as_ref() == Some(&wanted) {
            self.sticker_sound_wanted = None;
            return;
        }
        if matches!(
            self.player.status(&key).state,
            crate::audio::State::Playing | crate::audio::State::Loading
        ) {
            self.player.stop();
            return;
        }
        let Some(sound) = self.sticker_sound_mut(&chat, &message) else {
            return;
        };
        if let Some(path) = sound.path.clone().filter(|path| path.exists()) {
            self.play_sticker_sound(&message, &path);
            return;
        }
        sound.path = None;
        let fetching = matches!(sound.state, MediaState::Downloading);
        sound.state = MediaState::Downloading;
        self.sticker_sound_wanted = Some(wanted);
        if !fetching {
            self.backend
                .send(Command::DownloadStickerSound { chat, message });
        }
    }

    /// Plays a sound sticker's track once, at normal speed, in place of any
    /// voice message or video that was playing. It is never a voice message,
    /// so its end does not carry on to the next one.
    fn play_sticker_sound(&mut self, message: &str, path: &std::path::Path) {
        self.video.stop();
        self.voice_wanted = None;
        self.voice_chat = None;
        self.player.stop();
        self.player.set_speed(1.0);
        if let Err(error) = self
            .player
            .toggle(&crate::model::sticker_sound_key(message), path)
        {
            self.toast_error(error);
        }
    }

    fn sticker_sound_arrived(
        &mut self,
        chat: ChatId,
        message: String,
        result: Result<PathBuf, String>,
    ) {
        let wanted = self
            .sticker_sound_wanted
            .as_ref()
            .is_some_and(|(c, m)| *c == chat && *m == message);
        if wanted {
            self.sticker_sound_wanted = None;
        }
        let Some(sound) = self.sticker_sound_mut(&chat, &message) else {
            return;
        };
        match result {
            Ok(path) => {
                sound.path = Some(path.clone());
                sound.state = MediaState::Idle;
                // Only the reader's click plays it, and only while its chat
                // is still the one on screen.
                if wanted && !self.events_hidden && self.on_screen(&chat) {
                    self.play_sticker_sound(&message, &path);
                }
            }
            Err(error) => {
                sound.state = MediaState::Failed(error.clone());
                if wanted {
                    self.toast_error(error);
                }
            }
        }
    }

    fn motion_mut(&mut self, chat: &str, id: &str) -> Option<&mut crate::model::Motion> {
        match &mut self.conversations.get_mut(chat)?.message_mut(id)?.content {
            Content::Image { motion, .. } => motion.as_mut(),
            _ => None,
        }
    }

    /// Asks for the viewer's album again, anchored on what is on screen, so
    /// a message that arrives or is deleted while the viewer is open shows
    /// up there instead of waiting for the next open. Only for the account on
    /// screen: the viewer belongs to the window.
    fn refresh_viewer_album(&mut self, chat: &str) {
        if self.events_hidden || self.viewer_media_chat.as_deref() != Some(chat) {
            return;
        }
        let around = self
            .image_preview
            .as_ref()
            .map(|preview| preview.message().to_owned());
        self.backend.send(Command::LoadChatMedia {
            chat: chat.to_owned(),
            around,
        });
    }

    /// Drops a message from the viewer's album and from its download
    /// state, for a message deleted while the viewer is open.
    fn forget_viewer_item(&mut self, chat: &str, id: &str) {
        if self.events_hidden || self.viewer_media_chat.as_deref() != Some(chat) {
            return;
        }
        self.viewer_media.retain(|item| item.id != id);
        self.viewer_media_state.remove(id);
    }

    fn handle_media(
        &mut self,
        chat: &str,
        id: &str,
        card: Option<usize>,
        result: Result<PathBuf, String>,
    ) {
        // The info panel's listing keeps its own copy of the message, so a
        // picture without a preview stops being blank once its file is there.
        if let Ok(path) = &result
            && let Some(listing) = self
                .info_media
                .as_mut()
                .filter(|listing| listing.chat == chat)
            && let Some(row) = listing
                .media
                .iter_mut()
                .chain(listing.docs.iter_mut())
                .find(|row| row.id == id)
            && let Some(media) = row.content.media_at_mut(card)
        {
            media.path = Some(path.clone());
            media.state = MediaState::Idle;
        }
        // The album can hold a message the transcript has not paged in, so its
        // item, and the viewer's own download state, are updated from here,
        // before the transcript lookup below, which only the chat's own bubble
        // needs: a failure of an archived item has nowhere else to show. The
        // viewer belongs to the window, so only the account on screen reaches it.
        if card.is_none() && !self.events_hidden && self.viewer_media_chat.as_deref() == Some(chat)
        {
            match &result {
                Ok(path) => {
                    if let Some(item) = self
                        .viewer_media
                        .iter_mut()
                        .find(|item| item.id == id && item.card.is_none())
                    {
                        item.path = Some(path.clone());
                    }
                    // The viewer may be showing that item, waiting for its
                    // file: give it the file too, or it keeps offering the
                    // download it just did.
                    if let Some(preview) = &mut self.image_preview
                        && preview.message() == id
                        && preview.card().is_none()
                    {
                        preview.show_item(Some(path.clone()), id.to_owned());
                    }
                    self.viewer_media_state.remove(id);
                }
                Err(error) => {
                    self.viewer_media_state.insert(
                        id.to_owned(),
                        MediaState::Failed(download_notice(error.clone())),
                    );
                }
            }
        }
        // A carousel card's picture joins the album once it is downloaded.
        if card.is_some()
            && result.is_ok()
            && !self.events_hidden
            && self.viewer_media_chat.as_deref() == Some(chat)
            && self.image_preview.is_some()
        {
            self.refresh_viewer_album(chat);
        }
        let want_video = self
            .video_wanted
            .as_ref()
            .is_some_and(|(wanted_chat, wanted)| wanted_chat == chat && wanted == id);
        let want_voice = self
            .voice_wanted
            .as_ref()
            .is_some_and(|(wanted_chat, wanted, _)| wanted_chat == chat && wanted == id);
        let open = self.open_chat.as_deref() == Some(chat);
        // Playback waits belong to the account on screen.
        let want_video = want_video && !self.events_hidden;
        let want_voice = want_voice && !self.events_hidden;
        let applied = {
            let Some(message) = self
                .conversations
                .get_mut(chat)
                .and_then(|conversation| conversation.message_mut(id))
            else {
                return;
            };
            let Some(media) = message.content.media_at_mut(card) else {
                return;
            };
            match result {
                Ok(path) => {
                    media.path = Some(path.clone());
                    media.state = MediaState::Idle;
                    Ok(path)
                }
                Err(error) => {
                    log::warn!("attachment download failed; details are shown in the bubble");
                    media.state = MediaState::Failed(download_notice(error));
                    Err(())
                }
            }
        };
        match applied {
            Ok(path) => {
                if want_video {
                    self.video_wanted = None;
                    self.actions.push(Action::PlayVideo {
                        message: id.to_owned(),
                        path,
                    });
                } else if want_voice {
                    self.voice_wanted = None;
                    if open {
                        self.actions.push(Action::PlayVoice {
                            message: id.to_owned(),
                            path,
                        });
                    }
                }
            }
            Err(()) => {
                if want_voice {
                    self.voice_wanted = None;
                }
            }
        }
    }

    fn ensure_loaded(&mut self, chat: &str) {
        let request = {
            let account = &mut self.accounts[self.active];
            // A chat dropped from memory opens as it first did, knowing what
            // the phone said about its history.
            let phone = account.phone_history.remove(chat);
            let conversation = account.conversations.entry(chat.to_owned()).or_default();
            if conversation.requested {
                false
            } else {
                if let Some(phone) = phone {
                    conversation.resume_phone(phone);
                }
                conversation.requested = true;
                true
            }
        };
        if request {
            self.backend.send(Command::LoadChat {
                chat: chat.to_owned(),
                before: None,
            });
            self.backend.send(Command::LoadPins(chat.to_owned()));
        }
    }

    pub fn load_older(&mut self, chat: &str, explicit: bool) {
        // The account's fields directly, so the window's scroll anchor can
        // change while its conversation is borrowed.
        let account = &mut self.accounts[self.active];
        let Some(conversation) = account.conversations.get_mut(chat) else {
            return;
        };
        if conversation.loading_older {
            return;
        }
        let Some(oldest) = conversation.messages.first() else {
            return;
        };
        if conversation.complete {
            self.fetch_older(chat, explicit);
            return;
        }
        conversation.loading_older = true;
        let before = (oldest.timestamp, oldest.id.clone());
        self.scroll_anchor = Some(oldest.id.clone());
        account.backend.send(Command::LoadChat {
            chat: chat.to_owned(),
            before: Some(before),
        });
    }

    /// Requests older phone history when available and outside the cooldown.
    /// `explicit` when the reader asked by scrolling to the top; automatic
    /// requests never report a silent phone.
    pub fn fetch_older(&mut self, chat: &str, explicit: bool) {
        let account = &mut self.accounts[self.active];
        let Some(conversation) = account.conversations.get_mut(chat) else {
            return;
        };
        if conversation.phone_exhausted {
            return;
        }
        if conversation.fetching_phone {
            if explicit && !conversation.phone_explicit {
                // The reader scrolled up while an automatic request waits:
                // the worker makes that request theirs instead of asking twice.
                conversation.phone_explicit = true;
                account.backend.send(Command::FetchOlder {
                    chat: chat.to_owned(),
                    explicit,
                });
            }
            return;
        }
        // Back off after empty responses. Only a connected phone can answer.
        if !matches!(account.link, LinkStatus::Connected) {
            return;
        }
        let cooldown =
            (PHONE_COOLDOWN * 2u32.pow(conversation.phone_misses)).min(Duration::from_secs(600));
        if conversation
            .phone_answered
            .is_some_and(|answered| answered.elapsed() < cooldown)
        {
            return;
        }
        conversation.fetching_phone = true;
        conversation.phone_explicit = explicit;
        self.scroll_anchor = conversation
            .messages
            .first()
            .map(|oldest| oldest.id.clone());
        account.backend.send(Command::FetchOlder {
            chat: chat.to_owned(),
            explicit,
        });
    }

    fn mark_read(&mut self, chat: &str) {
        self.clear_chat_notifications(chat);
        self.reset_notification_throttle(chat);
        if let Some(known) = self.chat_mut(chat) {
            known.unread = 0;
            known.marked_unread = false;
            known.unread_mention = None;
        }
        // Clear local unread state regardless of receipt settings.
        self.backend.send(Command::MarkRead {
            chat: chat.to_owned(),
            receipts: true,
        });
    }

    /// Reminds the reader about a chat with nothing pending. A chat that
    /// already counts unread messages keeps its number instead.
    fn mark_unread(&mut self, chat: &str) {
        let Some(known) = self.chat_mut(chat) else {
            return;
        };
        if known.unread > 0 {
            return;
        }
        known.marked_unread = true;
        self.backend.send(Command::MarkUnread(chat.to_owned()));
    }

    /// Records where the window now is, for the back and forward buttons. The
    /// place is built only when it changed, so an idle frame allocates
    /// nothing.
    fn record_location(&mut self) {
        if self
            .nav_history
            .is_current(&self.page, self.open_chat.as_deref())
        {
            return;
        }
        self.nav_history.visit(Location {
            page: self.page.clone(),
            chat: self.open_chat.clone(),
        });
    }

    /// Steps to the place visited before this one, as the mouse's back button
    /// does.
    fn navigate_back(&mut self, ctx: &egui::Context) {
        // A place the window cannot show is forgotten by `show_location`, and
        // the step moves on to the one before it, so one press never lands on
        // a place that shows nothing. Each call takes a place off the stack,
        // so this ends at the oldest.
        while let Some(location) = self.nav_history.back() {
            if self.show_location(location, ctx) {
                break;
            }
        }
    }

    /// Steps forward again after a back step, as the mouse's forward button
    /// does.
    fn navigate_forward(&mut self, ctx: &egui::Context) {
        while let Some(location) = self.nav_history.forward() {
            if self.show_location(location, ctx) {
                break;
            }
        }
    }

    /// Restores a place through the same actions the interface uses, so a
    /// draft is saved and a locked chat stays shut. Reports whether the window
    /// could show it; a place naming a chat it cannot open is forgotten.
    fn show_location(&mut self, location: Location, ctx: &egui::Context) -> bool {
        let wanted = location.chat.clone();
        // The chat first: opening one lands on the chat list, and the page
        // below puts the reader back on the page the place recorded.
        if self.open_chat != location.chat {
            // A place whose chat is gone closes the current chat instead.
            match location.chat {
                Some(chat) if self.chat(&chat).is_some() => self.apply(Action::OpenChat(chat), ctx),
                _ => self.apply(Action::CloseChat, ctx),
            }
        }
        if self.page != location.page {
            self.apply(Action::Open(location.page), ctx);
        }
        // A chat that is gone, or locked outside its folder, cannot be opened.
        // Keeping its place would make every back step land on it again and
        // replace the forward history.
        if let Some(chat) = wanted
            && self.open_chat.as_deref() != Some(chat.as_str())
        {
            self.nav_history.forget(&chat);
            return false;
        }
        true
    }

    /// Cancels dialog-owned lookups while preserving shared-contact requests.
    fn cancel_contact_dialog_request(&mut self) {
        if self.new_contact_dialog_request.take().is_some() {
            self.new_contact_request = None;
            self.new_contact_pending = false;
        }
    }

    /// Opens an eligible chat, parking the previous draft and restoring this chat's composer.
    fn open_chat(&mut self, id: ChatId) {
        // Notifications and stale actions must not open a locked chat from
        // outside the authenticated folder.
        if self.chat(&id).is_some_and(|chat| chat.locked) && !self.locked_folder_open() {
            return;
        }
        if self.locked_folder && self.chat(&id).is_some_and(|chat| !chat.locked) {
            self.close_locked_folder();
            self.search.clear();
            self.search_hits.clear();
        }
        // A chat is never in the window and in a pop-out at once.
        if self.pop_out.as_ref().is_some_and(|pop| pop.chat == id) {
            self.pop_out = None;
        }
        self.reset_notification_throttle(&id);
        // The other pane's chat takes focus: the open chat steps aside into
        // the pane it leaves and keeps its place there.
        let focusing = self.focus_other_pane(&id);
        if self.open_chat.as_deref() != Some(id.as_str()) {
            let previous = self.open_chat.clone();
            self.recent_chats
                .retain(|recent| recent != &id && Some(recent) != previous.as_ref());
            self.recent_chats.insert(0, id.clone());
            if let Some(previous) = previous {
                self.recent_chats.insert(1, previous);
            }
            self.recent_chats.truncate(2);
            self.invalidate_composer_undo();
            self.reaction_target = None;
            self.reaction_anchor = None;
            self.composer_tools_open = false;
            self.emoji_jump = None;
            self.jump_highlight = None;
            // An unfinished edit is dropped; the draft it set aside is kept.
            self.end_edit();
            if let Some(previous) = self.open_chat.take() {
                self.account_mut().note_left(&previous);
                self.save_attachment_draft(&previous);
                let draft = std::mem::take(&mut self.composer);
                // Text a link brought, and the reader never changed, is not
                // their draft: the one they wrote stays theirs. An edit of it
                // is theirs, and is kept as any other text is.
                let untouched_prefill = self.is_untouched_prefill(&previous, &draft);
                self.prefilled = None;
                if draft.trim().is_empty() {
                    self.drafts.remove(&previous);
                    self.draft_mentions.remove(&previous);
                    self.composer_mentions.clear();
                } else if !untouched_prefill {
                    self.drafts.insert(previous.clone(), draft);
                    let mentions = std::mem::take(&mut self.composer_mentions);
                    self.draft_mentions.insert(previous.clone(), mentions);
                }
                self.stop_composing(&previous);
                let draft = self.drafts.get(&previous).cloned().unwrap_or_default();
                self.store_draft(&previous, &draft);
            }
            self.selection = None;
            self.unread_divider =
                self.chat(&id)
                    .filter(|chat| chat.unread > 0)
                    .map(|chat| UnreadDivider {
                        chat: id.clone(),
                        count: chat.unread,
                        placed: false,
                        first: None,
                    });
            self.open_draft_priority = self.parked_draft(&id);
            self.composer = self.drafts.remove(&id).unwrap_or_default();
            self.composer_caret_end = !self.composer.is_empty();
            self.prefilled = None;
            self.composer_mentions = self.draft_mentions.remove(&id).unwrap_or_default();
            let attachments = self.attachment_drafts.remove(&id).unwrap_or_default();
            self.pending = attachments.pending;
            self.pending_view_once = attachments.view_once;
            // A search belongs to the chat it was typed in.
            self.close_chat_search();
            self.close_info();
            self.reply_to = attachments.quoting;
            self.editing = None;
            // A starred row's pending quote belongs to its own chat too.
            if self
                .reply_when_loaded
                .as_ref()
                .is_some_and(|(chat, _)| chat != &id)
            {
                self.reply_when_loaded = None;
            }
            // A run of voice messages belongs to the chat it started in.
            self.voice_chat = None;
            self.voice_wanted = None;
            // A page request belongs to the chat it was pressed in.
            self.scroll_page = None;
            if let Some(conversation) = self.conversations.get_mut(&id) {
                conversation.key_scroll = None;
            }
        }
        self.emoji_start = None;
        self.mention_start = None;
        self.set_open_chat(Some(id.clone()));
        // The Calls tab keeps its history beside the chat; every other page
        // gives way to the chat list.
        if self.page != Page::Calls {
            self.page = Page::Chats;
        }
        // A chat that took focus from the other pane is where it was left.
        if !focusing {
            self.scroll_to_bottom = true;
            self.at_bottom = true;
        }
        self.focus_composer = true;
        self.ensure_loaded(&id);
        // Read again on every open: a pin that expired while the chat was
        // closed leaves the line under the header.
        self.backend.send(Command::LoadPins(id.clone()));
        if self
            .conversations
            .get(&id)
            .is_some_and(|conversation| conversation.complete && conversation.messages.is_empty())
        {
            self.fetch_older(&id, false);
        }
        if self
            .chat(&id)
            .is_some_and(|chat| chat.unread > 0 || chat.marked_unread)
        {
            self.mark_read(&id);
        }
        if self.settings.last_chat.as_deref() != Some(id.as_str()) {
            self.settings.last_chat = Some(id.clone());
            self.mark_settings_dirty();
        }
        if self.account().settings.last_chat.as_deref() != Some(id.as_str()) {
            self.account_mut().settings.last_chat = Some(id);
            self.account_mut().mark_settings_dirty();
        }
    }

    /// Returns keyboard focus to the open conversation when no search or
    /// overlay is active.
    fn refocus_composer(&mut self, ctx: &egui::Context) {
        let search_focused = ctx.memory(|memory| memory.has_focus(egui::Id::new("chat-search")));
        if self.chat_view()
            && self.dialog.is_none()
            && self.picker.is_none()
            && self.reaction_target.is_none()
            && self.recording.is_none()
            && self.open_chat.is_some()
            && self.search.trim().is_empty()
            && !self.focus_search
            && !search_focused
        {
            self.focus_composer = true;
        }
    }

    /// The most recent own text message in the open chat, for Arrow-Up
    /// editing. Non-text and revoked messages cannot be edited and are
    /// skipped.
    pub(crate) fn previous_own_editable(&self) -> Option<String> {
        let conversation = self.conversations.get(self.open_chat.as_deref()?)?;
        conversation
            .messages
            .iter()
            .rev()
            .find(|message| self.can_edit(message))
            .map(|message| message.id.clone())
    }

    /// Asks for a preview of the composer's link once its text has rested
    /// for [`PREVIEW_PAUSE`] at egui time `now`, and drops the card when the
    /// link is gone. Returns how long until the pause ends, for a repaint
    /// then, while one is running.
    pub(crate) fn watch_link_preview(&mut self, now: f64) -> Option<Duration> {
        let unchanged = self
            .preview_seen
            .as_ref()
            .is_some_and(|(account, chat, text)| {
                *account == self.account().id && *chat == self.open_chat && *text == self.composer
            })
            && self.preview_staged == !self.pending.is_empty();
        if !unchanged {
            self.preview_staged = !self.pending.is_empty();
            self.preview_seen = Some((
                self.account().id.clone(),
                self.open_chat.clone(),
                self.composer.clone(),
            ));
            self.preview_typed_at = Some(now);
        }
        let waited = now - self.preview_typed_at?;
        if waited < PREVIEW_PAUSE {
            return Some(Duration::from_secs_f64(PREVIEW_PAUSE - waited));
        }
        self.preview_typed_at = None;
        let link = self
            .open_chat
            .clone()
            .filter(|chat| {
                self.editing.is_none()
                    && !self.link_previews_disabled
                    && self.chat(chat).is_some_and(Chat::can_send)
            })
            .zip(composer_link(&self.composer));
        let Some((chat, url)) = link else {
            // No link, or none to preview: no card, and a dismissed one is
            // forgotten with its text.
            self.composer_preview = None;
            return None;
        };
        if !self.pending.is_empty() {
            // A caption never gets a card, but a dismissed or finished one
            // is kept for its link; only a fetch still running is dropped,
            // to be asked for again once the attachments are gone.
            if self
                .composer_preview
                .as_ref()
                .is_some_and(|preview| preview.state == LinkPreviewState::Loading)
            {
                self.composer_preview = None;
            }
            return None;
        }
        let account = self.account().id.clone();
        if self.composer_preview.as_ref().is_some_and(|preview| {
            preview.account == account && preview.chat == chat && preview.url == url
        }) {
            return None;
        }
        self.composer_preview = Some(ComposerPreview {
            account,
            chat,
            url: url.clone(),
            state: LinkPreviewState::Loading,
        });
        self.backend.send(Command::FetchLinkPreview { url });
        None
    }

    /// The composer's preview while it belongs to `text` in `chat` of the
    /// account on screen, and previews may be shown.
    fn preview_for(&self, chat: &str, text: &str) -> Option<&ComposerPreview> {
        if self.link_previews_disabled || self.editing.is_some() || !self.pending.is_empty() {
            return None;
        }
        let url = composer_link(text)?;
        self.composer_preview.as_ref().filter(|preview| {
            preview.account == self.account().id && preview.chat == chat && preview.url == url
        })
    }

    /// The card above the open chat's composer, whatever its state.
    pub(crate) fn shown_preview(&self) -> Option<&ComposerPreview> {
        self.preview_for(self.open_chat.as_deref()?, &self.composer)
    }

    /// The preview a message sent from the composer now would carry.
    pub fn current_preview(&self) -> Option<&crate::model::ComposedPreview> {
        self.shown_preview()?.ready()
    }

    /// Files a fetched preview with the request it answers. A hidden
    /// account's answer is not for the window's composer, and a phone that
    /// turned previews off since gets none.
    pub(crate) fn link_preview_arrived(
        &mut self,
        url: String,
        preview: Option<crate::model::ComposedPreview>,
    ) {
        if self.events_hidden || self.link_previews_disabled {
            // An answer dropped for being hidden must not leave its card
            // loading: forget it and the text seen, so the pause runs and
            // asks again on return.
            if self.events_hidden {
                // `account()` is the answer's own account while hidden; the
                // composer state may be another account's.
                let origin = self.account().id.clone();
                if self.composer_preview.as_ref().is_some_and(|asked| {
                    asked.account == origin
                        && asked.url == url
                        && asked.state == LinkPreviewState::Loading
                }) {
                    self.composer_preview = None;
                }
                if self
                    .preview_seen
                    .as_ref()
                    .is_some_and(|seen| seen.0 == origin)
                {
                    self.preview_seen = None;
                }
            }
            return;
        }
        let account = self.account().id.clone();
        if let Some(asked) = self.composer_preview.as_mut().filter(|asked| {
            asked.account == account && asked.url == url && asked.state == LinkPreviewState::Loading
        }) {
            asked.state = match preview {
                Some(preview) => LinkPreviewState::Ready(preview),
                // Nothing usable: no card, and no asking again.
                None => LinkPreviewState::Dismissed,
            };
        }
    }

    /// Updates typing state after composer changes.
    pub fn note_keystroke(&mut self) {
        self.last_keystroke = Some(Instant::now());
        if !self.composing
            && self.account().settings.send_typing
            && let Some(chat) = self.open_chat.clone()
        {
            self.composing = true;
            self.backend.send(Command::Composing {
                chat,
                composing: true,
            });
        }
    }

    fn stop_composing(&mut self, chat: &str) {
        if self.composing {
            self.composing = false;
            self.backend.send(Command::Composing {
                chat: chat.to_owned(),
                composing: false,
            });
        }
        self.last_keystroke = None;
    }

    /// Brings the reader to what they sent when they were at the end, or
    /// replied to one of the newest messages. Sending from older history, or
    /// replying to an old message found by search, keeps their place.
    fn follow_outgoing(&mut self, quoting: Option<&crate::model::ReplyTarget>) {
        self.follow_sent_chat();
        let Some(chat) = self.open_chat.clone() else {
            return;
        };
        let follow = match quoting.filter(|target| target.source_chat(&chat) == chat) {
            Some(target) => self
                .conversations
                .get(&chat)
                .and_then(|conversation| conversation.newer_than(&target.id))
                .is_some_and(|newer| newer < FOLLOW_REPLY),
            None => self.at_bottom,
        };
        if follow {
            self.scroll_to_end();
        }
    }

    /// Pins the open chat to its end: at once from the end itself, or with
    /// the eased End-key scroll from further up, which stays pinned after.
    fn scroll_to_end(&mut self) {
        if self.at_bottom {
            self.scroll_to_bottom = true;
        } else {
            self.scroll_page = Some(Scroll::Bottom);
        }
    }

    /// Asks the chat list to follow a sent message's chat to the top. The list
    /// goes only if it was near the top already: a reader working down through
    /// older chats keeps their place.
    fn follow_sent_chat(&mut self) {
        if !self.favorites_order() {
            self.scroll_chats_to_top = true;
        }
    }

    /// Sends the spot the dialog read. A refusal brings the dialog back with
    /// the spot in it, since the composer cannot hold one.
    fn send_location(
        &mut self,
        chat: ChatId,
        latitude: f64,
        longitude: f64,
        quoting: Option<crate::model::ReplyTarget>,
    ) {
        let quoted = quoting.clone();
        self.backend.send(Command::SendLocation {
            chat,
            latitude,
            longitude,
            quoting,
        });
        self.follow_outgoing(quoted.as_ref());
    }

    /// Dispatches composed text with its explicit quote target and restores it on refusal.
    fn send_text(
        &mut self,
        chat: ChatId,
        text: String,
        quoting: Option<crate::model::ReplyTarget>,
    ) {
        let text = text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        // Only a preview ready for this very text goes with it; one still
        // loading is not waited for.
        let preview = self
            .preview_for(&chat, &text)
            .and_then(ComposerPreview::ready)
            .cloned();
        // Whatever is typed next is watched afresh, the same link included.
        self.composer_preview = None;
        self.preview_seen = None;
        let (text, mentions) = self.encode_composer_mentions(&chat, text);
        let mention_everyone = self.chat(&chat).is_some_and(Chat::can_mention_everyone)
            && crate::mentions::has_everyone_token(&text);
        self.emoji_start = None;
        self.mention_start = None;
        self.stop_composing(&chat);
        if let Some(id) = self.end_edit() {
            if let Some(message) = self
                .conversations
                .get_mut(&chat)
                .and_then(|conversation| conversation.message_mut(&id))
            {
                message.content = Content::text(text.clone());
                message.edited = true;
                message.mentions = mention_refs(&mentions);
                if mention_everyone {
                    crate::mentions::push_everyone(&mut message.mentions);
                }
            }
            self.backend.send(Command::EditText {
                chat,
                id,
                text,
                mentions,
            });
            return;
        }
        // The text is on its way, so there is nothing left to restore.
        self.store_draft(&chat, "");
        let quoted = quoting.clone();
        self.backend.send(Command::SendText {
            chat,
            text,
            quoting,
            mentions,
            preview,
        });
        self.follow_outgoing(quoted.as_ref());
    }

    /// Byte ranges of the composer's picked mentions (`@Name`, and `@all`
    /// where the chat can mention everyone), which the composer draws bold
    /// as the sent message will show them.
    pub(crate) fn composer_mention_ranges(&self) -> Vec<std::ops::Range<usize>> {
        Self::mention_ranges(
            &self.composer,
            &self.composer_mentions,
            self.current_chat().is_some_and(Chat::can_mention_everyone),
        )
    }

    /// Resolves the marks against the exact buffer the text editor lays out,
    /// including the new buffer immediately after a keystroke.
    pub(crate) fn mention_ranges(
        text: &str,
        mentions: &[ComposerMention],
        can_mention_everyone: bool,
    ) -> Vec<std::ops::Range<usize>> {
        let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
        for mention in mentions {
            let shown = format!("@{}", mention.name);
            for (at, _) in text.match_indices(&shown) {
                let end = at + shown.len();
                let whole = text[end..]
                    .chars()
                    .next()
                    .is_none_or(|character| !character.is_alphanumeric());
                if whole
                    && !ranges
                        .iter()
                        .any(|known| known.start < end && at < known.end)
                {
                    ranges.push(at..end);
                }
            }
        }
        if can_mention_everyone {
            for (at, _) in text.match_indices('@') {
                if let Some(end) = crate::mentions::everyone_token_end(text, at) {
                    ranges.push(at..end);
                }
            }
        }
        ranges.sort_by_key(|range| range.start);
        ranges
    }

    /// Files a picked mention for the demo's composer pages.
    #[cfg(any(test, feature = "demo"))]
    pub(crate) fn demo_pick_mention(&mut self, id: String, name: String) {
        self.composer_mentions.push(ComposerMention { id, name });
    }

    /// Snapshots selected mentions before the view queues an attachment send.
    pub(crate) fn composer_mentions(&self) -> Vec<ComposerMention> {
        self.composer_mentions.clone()
    }

    /// Replaces selected display-name mentions with WhatsApp's `@user`
    /// tokens and returns the JIDs for message context.
    fn encode_composer_mentions(&mut self, chat: &str, mut text: String) -> (String, Vec<String>) {
        let participants = self
            .chat(chat)
            .map(|chat| chat.participants.clone())
            .unwrap_or_default();
        let selected = std::mem::take(&mut self.composer_mentions);
        let mut mentions = Vec::new();
        for mention in selected {
            if !participants.iter().any(|id| id == &mention.id) {
                continue;
            }
            let Some(user) = mention.id.split('@').next().filter(|user| !user.is_empty()) else {
                continue;
            };
            let shown = format!("@{}", mention.name);
            if let Some(at) = find_named_mention(&text, &shown) {
                text.replace_range(at..at + shown.len(), &format!("@{user}"));
                if !mentions.iter().any(|id| id == &mention.id) {
                    mentions.push(mention.id);
                }
            }
        }
        // Preserve mentions in an edited draft that already contains wire
        // tokens, even when it did not originate in this composer session.
        for id in participants {
            let Some(user) = id.split('@').next().filter(|user| !user.is_empty()) else {
                continue;
            };
            if contains_mention_token(&text, user) && !mentions.iter().any(|known| known == &id) {
                mentions.push(id);
            }
        }
        // A localized word is only a way to type the mention. The body that
        // goes out, and the bubble, keep the visible `@all` token. When this
        // chat cannot mention everyone, the typed word stays ordinary text.
        if self.chat(chat).is_some_and(Chat::can_mention_everyone) {
            let alias = crate::mentions::everyone_alias(self.locale);
            crate::mentions::rewrite_alias(&mut text, &alias);
        }
        (text, mentions)
    }

    /// Parks staged attachments, and the reply they carry, before leaving a
    /// chat or account. A reply without attachments is not kept, as before,
    /// except a private reply: its quote comes from a group and cannot be
    /// picked again in this chat.
    fn save_attachment_draft(&mut self, chat: &str) {
        let private = self
            .reply_to
            .as_ref()
            .is_some_and(|target| target.chat.is_some());
        if self.pending.is_empty() && !private {
            self.attachment_drafts.remove(chat);
        } else {
            let draft = AttachmentDraft {
                pending: std::mem::take(&mut self.pending),
                view_once: self.pending_view_once,
                quoting: self.reply_to.take(),
            };
            self.attachment_drafts.insert(chat.to_owned(), draft);
        }
        self.pending_view_once = false;
    }

    /// Adds files to the open chat's composer.
    fn stage_files(&mut self, paths: Vec<PathBuf>) {
        self.stage_all(paths.into_iter().map(Pending::File));
    }

    /// Adds files to the open chat's composer to go as documents.
    fn stage_documents(&mut self, paths: Vec<PathBuf>) {
        self.stage_all(paths.into_iter().map(Pending::Document));
    }

    fn stage_all(&mut self, items: impl IntoIterator<Item = Pending>) {
        if self.open_chat.is_none() {
            self.toast_error("Open a chat first");
            return;
        }
        for item in items {
            self.stage(item);
        }
        self.focus_composer = true;
    }

    /// Sends pending files, attaching the caption to the first.
    fn send_pending(
        &mut self,
        account: AccountId,
        chat: ChatId,
        caption: String,
        selected: Vec<ComposerMention>,
    ) {
        // A queued action cannot consume another chat's or account's draft.
        let active = self.account().id.clone();
        let Some(target) = self.accounts.iter_mut().find(|known| known.id == account) else {
            return;
        };
        if account != active || target.open_chat.as_deref() != Some(chat.as_str()) {
            if target
                .attachment_drafts
                .get(&chat)
                .is_some_and(|draft| !draft.pending.is_empty())
                && !caption.trim().is_empty()
                && target
                    .drafts
                    .get(&chat)
                    .is_none_or(|text| text.trim().is_empty())
            {
                target.backend.send(Command::SaveDraft {
                    chat: chat.clone(),
                    text: caption.clone(),
                });
                target.drafts.insert(chat.clone(), caption);
                target.draft_mentions.insert(chat, selected);
            }
            return;
        }
        if self.pending.is_empty() {
            return;
        }
        if self.pending_view_once && !self.pending_supports_view_once() {
            let restore_mentions = self.composer.trim().is_empty() && self.editing.is_none();
            self.restore_text(&chat, caption);
            if restore_mentions {
                self.composer_mentions = selected;
            }
            self.toast_error(
                crate::i18n::gettext(
                    self.locale,
                    "Not sent: view-once mode is available for one photo at a time.",
                )
                .into_owned(),
            );
            return;
        }
        let view_once = self.pending_view_once;
        self.pending_view_once = false;
        self.drafts.remove(&chat);
        self.draft_mentions.remove(&chat);
        self.store_draft(&chat, "");
        self.composer_mentions = selected;
        // The reply travels with the first attachment, like the caption.
        let quoting = self.reply_to.take();
        let quoted = quoting.clone();
        let caption = caption.trim().to_owned();
        let (caption, mentions) = self.encode_composer_mentions(&chat, caption);
        let caption = Some(caption).filter(|text| !text.is_empty());
        self.emoji_start = None;
        self.mention_start = None;
        let staged: Vec<AttachmentId> = self.pending.iter().map(|staged| staged.id).collect();
        let items = std::mem::take(&mut self.pending)
            .into_iter()
            .map(|staged| staged.item)
            .collect();
        let uploads = self.send_staged(&chat, items, caption, mentions, quoting, view_once);
        self.name_staged_uploads(&uploads, &staged);
        // Everything staged has gone, so nothing is remembered about it.
        self.forget_unstaged_pictures();
        self.follow_outgoing(quoted.as_ref());
    }

    /// Sends staged attachments to `chat` in the order they were staged, the
    /// caption, mentions and quote going with the first. Answers with each
    /// item's upload, in the same order.
    pub(crate) fn send_staged(
        &mut self,
        chat: &ChatId,
        items: Vec<Pending>,
        mut caption: Option<String>,
        mut mentions: Vec<String>,
        mut quoting: Option<crate::model::ReplyTarget>,
        view_once: bool,
    ) -> Vec<crate::model::UploadId> {
        let chat = chat.clone();
        let mut uploads: Vec<crate::model::UploadId> = vec![0; items.len()];
        // The upload that carries the caption shows it as its message will.
        let mut named = self.caption_mentions(&chat, caption.as_deref(), &mentions);
        // Files go in runs of one kind, in the order they were staged.
        let mut runs: Vec<(bool, Vec<(usize, PathBuf)>)> = Vec::new();
        for (index, item) in items.into_iter().enumerate() {
            let (documents, path) = match item {
                Pending::Picture {
                    width,
                    height,
                    rgba,
                    texture,
                } => {
                    let upload = self.begin_upload(
                        &chat,
                        crate::model::UploadKind::Image,
                        String::new(),
                        Some(crate::model::UploadPreview::Pixels {
                            width,
                            height,
                            rgba: rgba.clone(),
                            texture,
                        }),
                    );
                    uploads[index] = upload;
                    let caption = caption.take();
                    if let Some(entry) = self.uploads.last_mut()
                        && caption.is_some()
                    {
                        entry.caption.clone_from(&caption);
                        entry.mentions = std::mem::take(&mut named);
                    }
                    self.backend.send(Command::SendImage {
                        chat: chat.clone(),
                        width: width as u32,
                        height: height as u32,
                        rgba: std::sync::Arc::try_unwrap(rgba).unwrap_or_else(|arc| (*arc).clone()),
                        view_once,
                        caption,
                        mentions: std::mem::take(&mut mentions),
                        quoting: quoting.take(),
                        upload: Some(upload),
                    });
                    continue;
                }
                Pending::File(path) => (false, path),
                Pending::Document(path) => (true, path),
            };
            match runs.last_mut() {
                Some((kind, paths)) if *kind == documents => paths.push((index, path)),
                _ => runs.push((documents, vec![(index, path)])),
            }
        }
        for (documents, run) in runs {
            let (indices, paths): (Vec<usize>, Vec<PathBuf>) = run.into_iter().unzip();
            // Pictures and clips that go together make one album, and their
            // uploads are drawn as its grid.
            let album = !documents && crate::model::forms_album(paths.iter().map(PathBuf::as_path));
            let caption = caption.take();
            let mut ids: Vec<crate::model::UploadId> = Vec::with_capacity(paths.len());
            for (index, path) in indices.into_iter().zip(&paths) {
                let kind = crate::model::UploadKind::of(path, documents);
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                // A clip shows its poster while it goes, as it did staged.
                let preview = matches!(
                    kind,
                    crate::model::UploadKind::Image | crate::model::UploadKind::Video
                )
                .then(|| crate::model::UploadPreview::File(path.clone()));
                let upload = self.begin_upload(&chat, kind, name, preview);
                let batch = ids.first().copied().unwrap_or(upload);
                if let Some(entry) = self.uploads.last_mut() {
                    entry.batch = album.then_some(batch);
                    if ids.is_empty() && caption.is_some() {
                        entry.caption.clone_from(&caption);
                        entry.mentions = std::mem::take(&mut named);
                    }
                }
                uploads[index] = upload;
                ids.push(upload);
            }
            self.backend.send(Command::SendFiles {
                chat: chat.clone(),
                paths,
                documents,
                view_once,
                caption,
                mentions: std::mem::take(&mut mentions),
                quoting: quoting.take(),
                uploads: ids,
            });
        }
        uploads
    }

    #[allow(dead_code)]
    fn send_files(&mut self, paths: Vec<PathBuf>) {
        let Some(chat) = self.open_chat.clone() else {
            self.toast_error("Open a chat first");
            return;
        };
        if paths.is_empty() {
            return;
        }
        self.toast(format!(
            "Sending {} file{}…",
            paths.len(),
            if paths.len() == 1 { "" } else { "s" }
        ));
        self.backend.send(Command::SendFiles {
            chat,
            paths,
            documents: false,
            view_once: false,
            caption: None,
            mentions: Vec::new(),
            quoting: None,
            uploads: Vec::new(),
        });
        self.follow_outgoing(None);
    }

    /// Shows an attachment at the end of its chat while it goes, and names it
    /// for the backend's reports.
    fn begin_upload(
        &mut self,
        chat: &ChatId,
        kind: crate::model::UploadKind,
        name: String,
        preview: Option<crate::model::UploadPreview>,
    ) -> crate::model::UploadId {
        let id = self.next_upload;
        self.next_upload += 1;
        self.uploads.push(crate::model::Upload {
            id,
            chat: chat.clone(),
            kind,
            name,
            preview,
            sent: 0,
            total: 0,
            caption: None,
            mentions: Vec::new(),
            batch: None,
            staged: None,
            message: None,
        });
        id
    }

    /// Who a caption sent to `chat` mentions, as its message will name them:
    /// each of `ids`, and everyone when it says `@all` and may.
    fn caption_mentions(
        &self,
        chat: &str,
        caption: Option<&str>,
        ids: &[String],
    ) -> Vec<crate::model::MentionRef> {
        let mut named: Vec<crate::model::MentionRef> = ids
            .iter()
            .filter_map(|id| {
                if id == crate::mentions::ALL_ID {
                    return Some(crate::mentions::everyone_ref());
                }
                let user = id.split('@').next().filter(|user| !user.is_empty())?;
                Some(crate::model::MentionRef {
                    user: user.to_owned(),
                    id: id.clone(),
                })
            })
            .collect();
        if caption.is_some_and(crate::mentions::has_everyone_token)
            && self.chat(chat).is_some_and(Chat::can_mention_everyone)
        {
            crate::mentions::push_everyone(&mut named);
        }
        named
    }

    /// Names the attachment each of `uploads` was staged as, in the same
    /// order, for its row to fly from that attachment's tile.
    pub(crate) fn name_staged_uploads(
        &mut self,
        uploads: &[crate::model::UploadId],
        staged: &[AttachmentId],
    ) {
        for (upload, staged) in uploads.iter().zip(staged) {
            if let Some(entry) = self.uploads.iter_mut().find(|entry| entry.id == *upload) {
                entry.staged = Some(*staged);
            }
        }
    }

    /// An upload is no longer on its way: its `message` is in the archive,
    /// or it failed. A member of an album that arrived waits, drawn in the
    /// album's grid, until the last of the album has; then they all go at
    /// once, for the album's message to take the grid's place as it stands.
    fn end_upload(&mut self, chat: &str, upload: crate::model::UploadId, message: Option<String>) {
        let Some(index) = self
            .uploads
            .iter()
            .position(|entry| entry.id == upload && entry.chat == chat)
        else {
            return;
        };
        let batch = self.uploads[index].batch;
        match (batch, message) {
            (Some(_), Some(message)) => self.uploads[index].message = Some(message),
            _ => {
                self.uploads.remove(index);
            }
        }
        let Some(batch) = batch else {
            return;
        };
        let together =
            |entry: &crate::model::Upload| entry.chat == chat && entry.batch == Some(batch);
        if self
            .uploads
            .iter()
            .filter(|entry| together(entry))
            .all(|entry| entry.message.is_some())
        {
            self.uploads.retain(|entry| !together(entry));
        }
    }

    /// Cleans up every account's media cache as Settings > Storage asks, at
    /// start, when the choice changes, and every [`CACHE_PRUNE_INTERVAL`].
    fn maybe_prune_caches(&mut self, ctx: &egui::Context) {
        let max_age = self.settings.cache_age.max_age();
        let max_bytes = self.settings.cache_limit.max_bytes();
        if max_age.is_none() && max_bytes.is_none() {
            return;
        }
        if self
            .last_cache_prune
            .is_some_and(|at| at.elapsed() < CACHE_PRUNE_INTERVAL)
        {
            return;
        }
        self.last_cache_prune = Some(Instant::now());
        for account in &self.accounts {
            account
                .backend
                .send(Command::PruneMediaCache { max_age, max_bytes });
        }
        // An idle window paints nothing, so wake it for the next cleanup.
        ctx.request_repaint_after(CACHE_PRUNE_INTERVAL);
    }

    /// Sends the typed searches whose pause in typing has run out at `now`,
    /// and asks for another frame when one is still waiting.
    fn send_due_searches(&mut self, ctx: &egui::Context, now: Instant) {
        if let Some(due) = self.search_send_at {
            if now >= due {
                self.search_send_at = None;
                let query = self.search.trim().to_owned();
                if !query.is_empty() && !self.locked_folder_open() && !self.secret_code_matched() {
                    self.backend.send(Command::SearchMessages { query });
                }
            } else {
                ctx.request_repaint_after(due - now);
            }
        }
        if let Some(due) = self.chat_search_send_at {
            if now >= due {
                self.chat_search_send_at = None;
                self.request_chat_search();
            } else {
                ctx.request_repaint_after(due - now);
            }
        }
    }

    fn tick(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.tick_call(ctx);
        if self.composing
            && let Some(last) = self.last_keystroke
            && now.duration_since(last) > COMPOSING_TIMEOUT
            && let Some(chat) = self.open_chat.clone()
        {
            self.stop_composing(&chat);
        }
        for typers in self.typing.values_mut() {
            typers.retain(|(_, since)| now.duration_since(*since) < TYPING_TIMEOUT);
        }
        self.typing.retain(|_, typers| !typers.is_empty());
        self.toasts.retain(|toast| {
            toast.kind == ToastKind::Error || toast.created.elapsed() < toast.lifetime()
        });
        if crate::brand::UPDATES
            && self.settings.check_for_updates
            && !self.backend.is_offline()
            && self
                .last_update_check
                .is_none_or(|at| at.elapsed() >= crate::updates::CHECK_INTERVAL)
        {
            self.last_update_check = Some(now);
            self.backend.send(Command::CheckForUpdates);
        }
        if crate::brand::UPDATES && self.settings.check_for_updates {
            // An idle window paints nothing, so wake it for the next check.
            ctx.request_repaint_after(crate::updates::CHECK_INTERVAL);
        }
        self.maybe_download_update();
        self.maybe_prune_caches(ctx);
        self.send_due_searches(ctx, Instant::now());
        if self.settings_dirty && self.last_settings_save.elapsed() > Duration::from_secs(2) {
            self.save_settings();
        }
        for account in &mut self.accounts {
            if account.settings_dirty {
                account.save_settings(&self.files);
            }
        }
        if !self.typing.is_empty() || self.composing {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        // A pin that has run out its seven days is no longer on the message,
        // and the worker only speaks when a pin changes. Drop it from the
        // cache the footer and the message menu read, so an expired pin stops
        // painting its mark and stops offering Unpin.
        let stamp = crate::util::now();
        let account = &mut **self;
        for (chat, rows) in &account.chat_pins {
            let Some(ids) = account.pins.get_mut(chat) else {
                continue;
            };
            ids.retain(|id| {
                rows.iter()
                    .any(|row| row.id == *id && row.expires_at > stamp)
            });
        }
    }

    /// Stores a newer release GitHub named. The rail shows it. A check the
    /// reader asked for also opens the update window.
    fn offer_update(&mut self, release: crate::updates::Release, asked: bool) {
        self.update = Some(release);
        if asked {
            self.show_update = true;
            self.inspect_update();
        }
    }

    /// A check the reader asked for, whatever the daily setting says.
    fn check_for_updates_now(&mut self) {
        if !crate::brand::UPDATES
            || self.backend.is_offline()
            || self.update_check == crate::updates::Check::Checking
        {
            return;
        }
        self.update_check = crate::updates::Check::Checking;
        self.last_update_check = Some(Instant::now());
        self.backend.send(Command::CheckForUpdates);
    }

    fn inspect_update(&mut self) {
        if self.update_support.is_none() && !self.update_inspecting {
            self.update_inspecting = true;
            self.backend.send(Command::InspectUpdate);
        }
    }

    fn maybe_download_update(&mut self) {
        if !self.settings.check_for_updates
            || !self.settings.download_updates_automatically
            || self.update.is_none()
            || !matches!(self.update_download, crate::updates::DownloadState::Idle)
        {
            return;
        }
        self.inspect_update();
        if matches!(self.update_support, Some(Ok(_))) {
            self.download_update();
        }
    }

    fn download_update(&mut self) {
        if !matches!(
            self.update_download,
            crate::updates::DownloadState::Idle | crate::updates::DownloadState::Failed(_)
        ) || !matches!(self.update_support, Some(Ok(_)))
        {
            return;
        }
        if let Some(release) = self.update.clone() {
            self.update_download = crate::updates::DownloadState::Downloading {
                received: 0,
                total: 0,
            };
            self.backend.send(Command::DownloadUpdate {
                release,
                source: crate::updates::Source::github(),
            });
        }
    }

    /// A lock cancels exports for every account, including those off screen.
    fn sync_chat_export_permission(&mut self) {
        let allowed = !self.app_lock.is_locked();
        for account in &mut self.accounts {
            if account.chat_export_allowed_sent != Some(allowed) {
                account.backend.send(Command::SetChatExportAllowed(allowed));
                account.chat_export_allowed_sent = Some(allowed);
            }
        }
    }

    /// Dresses every icon surface in the chosen icon: the Dock tile on macOS,
    /// the window's icon elsewhere, and the tray item. The Windows taskbar
    /// button (`TaskbarBadge` in `main`) redraws on the next frame, since it
    /// remembers the icon it drew. The bundle's own icon is left alone.
    pub fn apply_app_icon(&mut self, ctx: &egui::Context) {
        let icon = self.settings.app_icon;
        crate::app_icons::set_current(icon);
        #[cfg(target_os = "macos")]
        {
            let _ = ctx;
            crate::app_icons::apply_dock(icon);
        }
        #[cfg(not(target_os = "macos"))]
        ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(std::sync::Arc::new(
            crate::app_icons::window_icon(icon),
        ))));
        let count = self.icon_badge_count();
        if let Some(tray) = &mut self.tray {
            let (icon, template) = crate::util::tray_icons(count);
            tray.set_icon(icon, Some(template));
        }
    }

    pub fn mark_settings_dirty(&mut self) {
        self.settings_dirty = true;
    }

    /// Tells each account's worker whether it may fetch older history in the
    /// background, and which chat is on screen so it goes first. Only the
    /// account on screen has one: a hidden account's remembered chat is not
    /// being read. Sent only when it changes, so it can run every frame and
    /// follow every way a chat opens, closes or disappears.
    fn sync_prefetch(&mut self) {
        let active = self.active;
        for (index, account) in self.accounts.iter_mut().enumerate() {
            let wanted = (
                account.settings.history_prefetch,
                (index == active)
                    .then(|| account.open_chat.clone())
                    .flatten(),
            );
            if account.prefetch_sent.as_ref() != Some(&wanted) {
                account.backend.send(Command::SetHistoryPrefetch {
                    on: wanted.0,
                    focused: wanted.1.clone(),
                });
                account.prefetch_sent = Some(wanted);
            }
        }
    }

    fn save_settings(&mut self) {
        self.settings_dirty = false;
        self.last_settings_save = Instant::now();
        if let Err(error) = self
            .settings
            .save_to(&self.files, &self.dirs.settings_file())
        {
            log::warn!("could not save settings: {error}");
        }
    }

    /// Remembers the window's size, position and maximized state in the
    /// settings, in logical pixels, so a window saved while zoomed opens at
    /// the same size; see [`fastframe_shell::window::Geometry`].
    fn sync_window_state(&mut self, ctx: &egui::Context) {
        let mut geometry = self.settings.window_geometry();
        if geometry.remember(ctx) {
            self.settings.set_window_geometry(geometry);
            self.mark_settings_dirty();
        }
    }

    /// Whether a minimized window draws nothing at all: the bubbles and the
    /// pop-out are other windows, which eframe still draws for it. Nothing
    /// frosts then either, so the shell lets the glass's render targets go
    /// ([`crate::ui::glass::release_targets`]).
    pub fn draws_nothing(&self, ctx: &egui::Context) -> bool {
        let other_windows =
            (self.settings.chat_bubbles && !self.bubbles.is_empty()) || self.pop_out.is_some();
        ctx.input(|input| input.viewport().minimized) == Some(true) && !other_windows
    }

    /// What must happen in every pass of an open window, including the
    /// passes eframe runs without `ui` for a minimized or covered one. Call it
    /// from `eframe::App::logic`, after [`Self::background_frame`].
    pub fn window_logic(&mut self, ctx: &egui::Context) {
        self.sync_window_state(ctx);
        // A minimized window shows no pictures or stickers, so it keeps none.
        // Unless the bubbles or the pop-out are up: eframe still runs the
        // whole frame to draw them, and releasing here, before they draw,
        // threw away every picture the decoder had just finished for them,
        // so their photos stayed on the blurred thumbnail for ever.
        if self.draws_nothing(ctx) {
            crate::image_cache::release(ctx);
            crate::avatars::release(ctx);
            crate::animation::release(ctx);
        }
        // Close the window and continue headless when background mode is
        // enabled. Decided here rather than in `frame_ui`, which eframe skips
        // for a minimized window: closing one from the taskbar quit instead.
        if ctx.input(|input| input.viewport().close_requested())
            && !self.quit_requested
            && self.hides_to_tray()
        {
            self.hide_intent = true;
        }
    }

    /// Windows replaces Mica with a system-coloured fallback when the window
    /// is inactive or energy saver is on. Use our own opaque background then
    /// and restore the material when the window is active again.
    pub fn window_backdrop_available(&self, ctx: &egui::Context) -> bool {
        if cfg!(windows) {
            let conditions = self.power.conditions();
            ctx.input(|input| {
                let viewport = input.viewport();
                viewport.focused != Some(false) && viewport.minimized != Some(true)
            }) && !conditions.saver
                && !conditions.display_off
                && !conditions.locked
        } else {
            true
        }
    }

    pub fn load_custom_themes(&mut self) {
        let waker = self.waker.clone();
        self.custom_themes.start(
            self.dirs.config.join("themes"),
            self.settings.custom_theme.clone(),
            &fastframe_theme::Waker::new(move || waker.wake()),
        );
    }

    fn poll_custom_themes(&mut self) {
        if self.custom_themes.needs_reload() {
            self.load_custom_themes();
        }
        if self.custom_themes.poll() {
            self.cache_custom_themes();
        }
    }

    /// Keeps the selected and the desktop's palettes in settings, so the
    /// last usable appearance survives a missing file or a slow scan.
    fn cache_custom_themes(&mut self) {
        let mut changed = false;
        if let Some(filename) = &self.settings.custom_theme
            && let Some(theme) = self.custom_themes.find(filename)
            && self.settings.custom_theme_cache.as_ref() != Some(theme)
        {
            self.settings.custom_theme_cache = Some(theme.clone());
            changed = true;
        }
        if self.custom_themes.follows_omarchy() {
            if let Some(theme) = self.custom_themes.system_theme()
                && self.settings.system_theme_cache.as_ref() != Some(theme)
            {
                self.settings.system_theme_cache = Some(theme.clone());
                changed = true;
            }
        } else if self.settings.system_theme_cache.take().is_some() {
            changed = true;
        }
        if changed {
            self.mark_settings_dirty();
        }
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        let preference = self.settings.preference();
        if !self.zoom_applied {
            ctx.set_zoom_factor(self.settings.zoom);
            self.zoom_applied = true;
        }
        // winit reports no system theme on Linux, so "Follow system" falls
        // back to what the desktop portal says, for our palette and egui's
        // own controls alike.
        #[cfg(target_os = "linux")]
        if let Some(dark) = self
            .system_appearance
            .as_ref()
            .and_then(crate::appearance::SystemAppearance::dark)
        {
            let theme = if dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            };
            if ctx.options(|options| options.fallback_theme) != theme {
                ctx.options_mut(|options| options.fallback_theme = theme);
            }
        }
        // Resolved here rather than after `set_theme`, so a change can keep the
        // old colours, egui's own controls included, while it is revealed.
        let dark = match preference {
            egui::ThemePreference::Dark => true,
            egui::ThemePreference::Light => false,
            egui::ThemePreference::System => {
                ctx.system_theme()
                    .unwrap_or_else(|| ctx.options(|options| options.fallback_theme))
                    == egui::Theme::Dark
            }
        };
        crate::backdrop::set_glass(self.settings.glass_shown());
        let palette = self.settings.palette(dark);
        if crate::theme::apply_text_rendering_change(ctx) {
            self.applied_dark = None;
        }
        // A change of colours after the window's first is revealed from the
        // middle outwards, as Omarchy does; the old palette stays until the
        // window's picture of it arrives.
        // A vibrant window's picture misses the desktop behind it, so changes
        // to or from one switch at once.
        // A theme picked from its card opens from there, glass or not.
        if self.applied_dark.is_some()
            && self.palette != palette
            && self.reveal_theme_changes
            && self.theme_reveal.wanted()
        {
            self.theme_reveal.begin(ctx);
            if self.theme_reveal.holding(ctx) {
                return;
            }
        } else if self.applied_dark.is_some()
            && self.palette != palette
            && self.reveal_theme_changes
            && !self.palette.shows_desktop()
            && !palette.shows_desktop()
        {
            self.theme_transition.begin(ctx);
            if self.theme_transition.holding(ctx) {
                return;
            }
        }
        // Use the same preference for our palette and egui's native controls.
        ctx.set_theme(preference);
        if self.applied_dark.is_none() || self.palette != palette {
            self.palette = palette;
            crate::theme::apply(ctx, &self.palette);
            self.applied_dark = Some(dark);
        }
    }

    pub(crate) fn apply_actions(&mut self, ctx: &egui::Context) {
        let deferred = std::mem::take(&mut self.deferred_account_actions);
        for (id, action) in deferred {
            let Some(index) = self.accounts.iter().position(|account| account.id == id) else {
                continue;
            };
            let previous = self.active;
            self.active = index;
            self.apply(action, ctx);
            self.active = previous;
        }
        let mut actions = std::mem::take(&mut self.actions);
        while !actions.is_empty() {
            for action in actions.drain(..) {
                self.apply(action, ctx);
                self.record_location();
            }
            actions = std::mem::take(&mut self.actions);
        }
        // A frame with no queued action still fixes the opening place, so the
        // first navigation has somewhere to return to.
        self.record_location();
        // After every action, so a quote started as its chat was left still
        // holds its message when that chat is trimmed.
        self.settle_conversations();
    }

    /// Opens a web link in the link reader when `reads`, and otherwise (or
    /// when it is a call or group link, or not a web page) as any link.
    fn open_link(&mut self, url: String, reads: bool, ctx: &egui::Context) {
        let reads = reads
            && crate::safety::call_link(&url).is_none()
            && crate::safety::group_invite_code(&url).is_none();
        match crate::safety::external_url(&url) {
            Some(link) if reads && crate::reader::readable(&link) => {
                let now = ctx.input(|input| input.time);
                self.reader = Some(crate::reader::ReaderView::new(link, now));
            }
            _ => self.apply(Action::OpenUrl(url), ctx),
        }
    }

    /// Applies one model action after drawing the views, respecting the app lock and account state.
    fn apply(&mut self, action: Action, ctx: &egui::Context) {
        if self.app_lock.is_locked() && !allowed_while_locked(&action) {
            // A clicked notification opens its message once unlocked, and a
            // link opens the chat it named; the rest would show or change
            // what the lock hides.
            match action {
                Action::OpenMessage { chat, message } => {
                    let account = self.account().id.clone();
                    self.app_lock.defer(crate::app_lock::Deferred::Message(
                        crate::notify::NotificationTarget {
                            account,
                            chat,
                            message: Some(message),
                        },
                    ));
                }
                Action::StartChat { id, .. } => {
                    // The name is the number, which the chat carries, so
                    // nothing extra has to be kept for the replay.
                    self.app_lock
                        .defer(crate::app_lock::Deferred::Chat(crate::target::Request {
                            chat: id,
                            text: None,
                        }));
                }
                Action::OpenUrl(url) => {
                    // Only an invite link is held: it is what a launch
                    // argument may carry. A link from a message stays
                    // unreachable while locked.
                    if let Some(code) = crate::safety::group_invite_code(&url) {
                        self.app_lock.defer(crate::app_lock::Deferred::Invite(code));
                    }
                }
                Action::PrefillComposer { chat, text } => {
                    // The chat it belongs to arrives in the request the
                    // StartChat above is holding; a template without its
                    // chat has nowhere to go.
                    self.app_lock.defer_text(&chat, text);
                }
                _ => {}
            }
            return;
        }
        let Some(action) = self.apply_call_action(action, ctx) else {
            return;
        };
        let Some(action) = self.apply_scheduled(action) else {
            return;
        };
        // The picker opened over the picture editor lays what is picked on
        // the picture; nothing is inserted or sent.
        let action = match self.pick_for_picture(action) {
            Some(action) => action,
            None => return,
        };
        let reply_send = match &action {
            Action::SendText { chat, quoting, .. } | Action::SendLocation { chat, quoting, .. } => {
                Some((chat.as_str(), quoting.as_ref()))
            }
            Action::SendPending { chat, .. } => Some((chat.as_str(), self.reply_to.as_ref())),
            Action::SendGif(_) | Action::SendSticker(_) | Action::MakeSticker { send: true } => {
                self.open_chat
                    .as_deref()
                    .map(|chat| (chat, self.reply_to.as_ref()))
            }
            _ => None,
        };
        if let Some((chat, Some(target))) = reply_send
            && !self.reply_source_visible(target, chat)
        {
            let chat = chat.to_owned();
            let target = target.clone();
            let unsent = match &action {
                Action::SendText { text, .. } => Unsent::Text(text.clone()),
                Action::SendPending { caption, .. } => Unsent::Text(caption.clone()),
                // The dialog comes back with the spot, as for any refusal.
                Action::SendLocation {
                    latitude,
                    longitude,
                    ..
                } => Unsent::Location {
                    latitude: *latitude,
                    longitude: *longitude,
                },
                _ => Unsent::Text(String::new()),
            };
            self.send_refused(chat, Some(target), unsent, Refusal::QuoteUnavailable);
            return;
        }
        match action {
            Action::SetDisappearingTimer { chat, seconds } => {
                self.backend
                    .send(Command::SetDisappearingTimer { chat, seconds });
            }
            Action::DismissLinkPreview => {
                if let Some(chat) = self.open_chat.clone()
                    && self.preview_for(&chat, &self.composer).is_some()
                    && let Some(shown) = self.composer_preview.as_mut()
                {
                    shown.state = LinkPreviewState::Dismissed;
                }
            }
            Action::FetchBlocklist => self.backend.send(Command::FetchBlocklist),
            Action::SetBlocked { chat, blocked } => {
                if self.is_connected() && self.blocklist.editable() {
                    self.backend.send(Command::SetBlocked { chat, blocked });
                }
            }
            Action::Open(page) => {
                let opens_chats = page == Page::Chats;
                // Privacy can change on the phone at any time, and nothing
                // announces it: read it again whenever Settings opens.
                if page == Page::Settings && self.page != Page::Settings && self.is_connected() {
                    self.backend.send(Command::FetchAccountPrivacy);
                }
                // The cache grows with every download: measure it again
                // whenever Settings opens.
                if page == Page::Settings && self.page != Page::Settings {
                    self.refresh_microphones();
                    self.refresh_cameras();
                }
                // Nothing listens to the microphone, or waits for a key,
                // on a page nobody sees.
                if page != Page::Settings {
                    self.mic_check = None;
                    self.camera_check = None;
                    self.push_to_talk.capturing = false;
                }
                if page == Page::Settings && self.page != Page::Settings {
                    self.storage_token += 1;
                    let token = self.storage_token;
                    self.backend.send(Command::LoadStorageStats { token });
                }
                // The Calls page reads the account's calls as it opens, and
                // opens on the call history rather than the new-call list.
                if page == Page::Calls {
                    self.backend.send(Command::LoadCallLog);
                    if self.page != Page::Calls {
                        self.new_call = false;
                        self.picked_call = None;
                    }
                    // The rail's destinations take turns: Calls replaces the
                    // starred messages as it replaces the chats.
                    self.show_starred = false;
                }
                // Typed passwords do not wait in a form nobody sees.
                if page != Page::Settings && !self.app_lock.checking() {
                    self.app_lock.form = None;
                }
                if matches!(self.dialog, Some(Dialog::NewContact)) {
                    self.cancel_contact_dialog_request();
                }
                self.page = page;
                self.dialog = None;
                self.emoji_start = None;
                self.mention_start = None;
                if opens_chats {
                    // Settings open unfiltered next time.
                    self.settings_search.clear();
                    self.refocus_composer(ctx);
                }
            }
            Action::ToggleSettings => {
                // The button that opened settings closes them again, and
                // closing lands on what was showing, exactly as Escape does.
                let page = if self.page == Page::Settings {
                    Page::Chats
                } else {
                    Page::Settings
                };
                self.apply(Action::Open(page), ctx);
            }
            Action::OpenSplit { chat, side } => self.open_split(chat, side),
            Action::CloseSplit(chat) => self.close_split_pane(&chat, ctx),
            Action::SwapSplit => self.swap_split_sides(),
            Action::FocusSplit(chat) => self.open_chat(chat),
            Action::PopOut(chat) => {
                // A chat is never in the window and in a pop-out at once.
                if self.split.is_some() && self.on_screen(&chat) {
                    self.close_split_pane(&chat, ctx);
                } else if self.open_chat.as_deref() == Some(chat.as_str()) {
                    self.apply(Action::CloseChat, ctx);
                }
                self.open_pop_out(chat);
            }
            Action::ClosePopOut => self.pop_out = None,
            action @ (Action::Bubble(_)
            | Action::ToggleBubble(_)
            | Action::CollapseBubbles
            | Action::DismissBubble(_)
            | Action::DockBubble(_)
            | Action::BubbleSend(_)
            | Action::BubbleAttach(_)
            | Action::BubbleUnstage { .. }
            | Action::BubblePicker(_)
            | Action::BubbleInsert { .. }
            | Action::BubbleSticker { .. }
            | Action::BubbleGif { .. }) => self.apply_bubble(action, ctx),
            Action::DockPopOut => self.dock_pop_out(),
            Action::PopOutSend { chat, text } => self.send_from_pop_out(chat, text),
            Action::PreloadChat(id) => {
                // A locked chat's messages stay in the locked folder.
                let locked = self.chat(&id).is_some_and(|chat| chat.locked);
                if !locked || self.locked_folder_open() {
                    self.ensure_loaded(&id);
                }
            }
            Action::OpenChat(id) => {
                // A chat where someone mentioned us opens at the mention, as
                // on WhatsApp, rather than at the first unread message.
                let mention = self
                    .chat(&id)
                    .filter(|_| self.open_chat.as_deref() != Some(id.as_str()))
                    .and_then(|chat| chat.unread_mention.clone());
                match mention {
                    Some(message) => self.apply(Action::OpenMessage { chat: id, message }, ctx),
                    None => self.open_chat(id),
                }
            }
            // Applied by `apply_call_action` before anything else.
            Action::StartCall(_)
            | Action::AnswerCall
            | Action::DeclineCall
            | Action::HangupCall
            | Action::StartVideoCall(_)
            | Action::SetCallMuted(_)
            | Action::SetCallCamera(_)
            | Action::SetCallMicrophone(_)
            | Action::SetCallSpeaker(_)
            | Action::SetCallCameraDevice(_)
            | Action::LeaveCallSurface
            | Action::ReturnToCall
            | Action::ToggleCallFullscreen
            | Action::CloseCallPip
            | Action::ExpandCallPip => {}
            Action::PickCall { chat, message } => {
                self.new_call = false;
                self.picked_call = Some((chat.clone(), message.clone()));
                if self.chat(&chat).is_some() {
                    self.apply(Action::OpenMessage { chat, message }, ctx);
                } else {
                    // A call from the phone's log with nobody we chat with.
                    let name = self.display_name(&chat);
                    self.apply(
                        Action::StartChat {
                            id: chat,
                            name,
                            dismiss_dialog: false,
                        },
                        ctx,
                    );
                }
            }
            Action::ShowNewCall(open) => {
                self.new_call = open;
                self.new_call_search.clear();
            }
            Action::NavigateBack => self.navigate_back(ctx),
            Action::NavigateForward => self.navigate_forward(ctx),
            Action::StartChat {
                id,
                name,
                dismiss_dialog,
            } => {
                if self.chat(&id).is_none() {
                    self.chats.push(Chat::new(id.clone(), name.clone()));
                    self.backend.send(Command::EnsureChat {
                        chat: id.clone(),
                        name,
                    });
                }
                self.open_chat(id);
                if dismiss_dialog {
                    self.dialog = None;
                }
            }
            Action::PrefillComposer { chat, text } => {
                // The composer belongs to whoever is reading: a template is
                // only a start, and only where nothing is already written.
                if self.open_chat.as_deref() != Some(chat.as_str()) {
                    // The chat was not opened. `open_chat` refuses a locked
                    // chat outside its folder, and the reader is still in
                    // another one: its text must not go there.
                    return;
                }
                if self.editing.is_none()
                    && self.composer.trim().is_empty()
                    && self.recording.is_none()
                    && self.reply_to.is_none()
                    && !self.drafts.contains_key(&chat)
                {
                    self.composer = text.clone();
                    self.prefilled = Some((chat, text));
                    self.composer_mentions.clear();
                    self.emoji_start = None;
                    self.mention_start = None;
                    self.focus_composer = true;
                }
            }
            Action::MessageYourself => {
                if let Some(id) = self.me.clone() {
                    if self.chat(&id).is_some_and(|chat| chat.locked) && !self.locked_folder_open()
                    {
                        self.apply(Action::OpenLockedFolder, ctx);
                    } else {
                        self.apply(
                            Action::StartChat {
                                id,
                                name: "You".to_owned(),
                                dismiss_dialog: true,
                            },
                            ctx,
                        );
                    }
                }
            }
            Action::OpenPinned { chat, message } => {
                self.apply(
                    Action::OpenMessage {
                        chat: chat.clone(),
                        message: message.clone(),
                    },
                    ctx,
                );
                // Straight there: a glide over a long day of messages would
                // lay out every loaded row on each of its frames.
                if let Some(jump) = self
                    .jump_highlight
                    .as_mut()
                    .filter(|jump| jump.chat == chat && jump.message == message)
                {
                    jump.glide = false;
                }
            }
            Action::OpenMessage { chat, message } => {
                // A stored cross-chat quote may outlive its locally deleted source.
                if self.chat(&chat).is_none() {
                    return;
                }
                // A result picked in the search pane keeps the keyboard in
                // the pane, so the arrows can walk on to the next one.
                let from_pane =
                    self.chat_search_visible() && self.open_chat.as_deref() == Some(chat.as_str());
                self.open_chat(chat.clone());
                // A locked chat stays shut outside its folder, even for a
                // notification clicked before the chat was locked.
                if self.open_chat.as_deref() != Some(chat.as_str()) {
                    return;
                }
                if from_pane {
                    self.focus_composer = false;
                }
                // Keep the search result, not the chat end, in view.
                self.scroll_to_bottom = false;
                self.at_bottom = false;
                self.scroll_anchor = Some(message.clone());
                self.jump_highlight = Some(JumpHighlight::new(chat.clone(), message.clone()));
                let load = {
                    let conversation = self.conversations.entry(chat.clone()).or_default();
                    if conversation.message(&message).is_none() && !conversation.loading_older {
                        conversation.messages.first().map(|oldest| {
                            conversation.loading_older = true;
                            (oldest.timestamp, oldest.id.clone())
                        })
                    } else {
                        None
                    }
                };
                if let Some(before) = load {
                    self.backend.send(Command::LoadUntil {
                        chat,
                        id: message,
                        before,
                    });
                }
            }
            // Closing one pane of a split leaves the other open.
            Action::CloseChat if self.split.is_some() && self.open_chat.is_some() => {
                if let Some(open) = self.open_chat.clone() {
                    self.close_split_pane(&open, ctx);
                }
            }
            Action::CancelUpload { chat, upload } => {
                self.backend.send(Command::CancelUpload { chat, upload });
            }
            Action::CloseChat => {
                self.close_info();
                // A narrow window's Back from a picked call returns to the
                // call history.
                self.picked_call = None;
                // An unfinished edit is dropped; the draft it set aside is kept.
                self.end_edit();
                if let Some(chat) = self.open_chat.take() {
                    self.account_mut().note_left(&chat);
                    self.invalidate_composer_undo();
                    self.save_attachment_draft(&chat);
                    self.stop_composing(&chat);
                    let draft = std::mem::take(&mut self.composer);
                    if self.is_untouched_prefill(&chat, &draft) {
                        // A link's text is not the reader's; theirs stays.
                        self.composer_mentions.clear();
                    } else if !draft.trim().is_empty() {
                        self.drafts.insert(chat.clone(), draft);
                        let mentions = std::mem::take(&mut self.composer_mentions);
                        self.draft_mentions.insert(chat.clone(), mentions);
                    } else {
                        self.composer_mentions.clear();
                    }
                    self.store_draft(&chat, self.drafts.get(&chat).map_or("", String::as_str));
                }
                self.reply_to = None;
                // A pending quote belongs to the chat being left, like the
                // quote it would start.
                self.reply_when_loaded = None;
                self.emoji_start = None;
                self.mention_start = None;
                self.reaction_target = None;
                self.reaction_anchor = None;
                self.emoji_jump = None;
            }
            Action::SendText {
                chat,
                text,
                quoting,
            } => {
                // An edit puts back the reply its draft had, so the reply is
                // let go of first.
                self.reply_to = None;
                self.send_text(chat, text, quoting);
            }
            Action::SendLocation {
                chat,
                latitude,
                longitude,
                quoting,
            } => {
                self.send_location(chat, latitude, longitude, quoting);
                self.reply_to = None;
                self.location_draft.clear();
                self.dialog = None;
            }
            Action::RefreshPoll { chat, message } => {
                if let Some(row) = self
                    .conversations
                    .get_mut(&chat)
                    .and_then(|chat| chat.message_mut(&message))
                    && let Content::Poll { state, .. } = &mut row.content
                {
                    state.refreshing = true;
                }
                self.backend.send(Command::RefreshPoll { chat, message });
            }
            Action::ReplyInteractive {
                chat,
                message,
                button,
                choice,
            } => {
                if self.link.is_connected() && self.chat(&chat).is_some_and(|chat| chat.can_send())
                {
                    let quoted = crate::model::ReplyTarget::from(message.clone());
                    self.backend.send(Command::ReplyInteractive {
                        chat,
                        message,
                        button,
                        choice,
                    });
                    self.follow_outgoing(Some(&quoted));
                }
            }
            // Taken by `apply_scheduled` before this match.
            Action::ComposeScheduled(_)
            | Action::EditScheduled(_)
            | Action::SaveScheduled { .. }
            | Action::CancelScheduled(_) => {}
            Action::CreatePoll { chat, draft } => {
                if !self.poll_creating {
                    match draft.validated() {
                        Ok(draft) => {
                            self.poll_creating = true;
                            self.backend.send(Command::CreatePoll { chat, draft });
                            self.follow_sent_chat();
                        }
                        Err(error) => self.toast_error(error),
                    }
                }
            }
            Action::VotePoll {
                chat,
                message,
                choices,
            } => {
                if self.poll_voting.insert((chat.clone(), message.clone())) {
                    self.backend.send(Command::VotePoll {
                        chat,
                        message,
                        choices,
                    });
                }
            }
            Action::Composing { chat, composing } => {
                if composing {
                    self.note_keystroke();
                } else {
                    self.stop_composing(&chat);
                }
            }
            Action::MarkRead(chat) => self.mark_read(&chat),
            Action::MarkUnread(chat) => self.mark_unread(&chat),
            Action::LoadOlder { chat, explicit } => self.load_older(&chat, explicit),
            Action::FetchOlder(chat) => self.fetch_older(&chat, true),
            Action::ReloadHistory { chat, message } => {
                if !self.is_connected() {
                    return;
                }
                let Some(conversation) = self.conversations.get_mut(&chat) else {
                    return;
                };
                if conversation.fetching_phone {
                    self.toast("History is already being requested for this chat");
                    return;
                }
                if conversation.message(&message).is_none() {
                    return;
                }
                conversation.fetching_phone = true;
                conversation.phone_explicit = true;
                self.backend.send(Command::ReloadHistory { chat, message });
                self.toast("Requesting earlier messages from your phone");
            }
            Action::ToggleMotion { chat, message } => {
                let playing = (chat, message);
                if self.motion_playing.as_ref() == Some(&playing) {
                    self.motion_playing = None;
                    return;
                }
                let (chat, message) = playing.clone();
                self.motion_playing = Some(playing);
                if self
                    .motion_mut(&chat, &message)
                    .is_some_and(|motion| motion.path.is_none())
                {
                    self.actions.push(Action::DownloadMotion { chat, message });
                }
            }
            Action::ToggleStickerSound { chat, message } => {
                self.toggle_sticker_sound(chat, message);
            }
            Action::DownloadMotion { chat, message } => {
                let Some(motion) = self.motion_mut(&chat, &message) else {
                    return;
                };
                if matches!(motion.state, MediaState::Downloading) {
                    return;
                }
                motion.state = MediaState::Downloading;
                self.backend.send(Command::DownloadMotion { chat, message });
            }
            Action::Download {
                manual,
                card,
                chat,
                message,
            } => {
                // The viewer browses the album the archive holds, which reaches
                // older messages than the loaded transcript: the message may be
                // absent from `conversations` and still be in the archive, where
                // the worker reads the download keys. Only the state drawn in
                // the chat needs the message here, so it is updated when it is
                // present, and the command goes out either way.
                if let Some(media) = self
                    .conversations
                    .get_mut(&chat)
                    .and_then(|conversation| conversation.message_mut(&message))
                    .and_then(|message| message.content.media_at_mut(card))
                {
                    // The limit spares the disk and the link from what nobody
                    // asked for; a file the reader clicked downloads whole.
                    if !manual && !media.is_within_download_limit() {
                        let notice =
                            "This attachment is larger than the 64 MiB automatic download limit";
                        media.state = MediaState::Failed(notice.into());
                        self.viewer_media_state
                            .insert(message.clone(), MediaState::Failed(notice.into()));
                        return;
                    }
                    if matches!(media.state, MediaState::Downloading) {
                        self.viewer_media_state
                            .insert(message.clone(), MediaState::Downloading);
                        return;
                    }
                    media.state = MediaState::Downloading;
                }
                self.viewer_media_state
                    .insert(message.clone(), MediaState::Downloading);
                self.backend.send(Command::Download {
                    manual,
                    card,
                    chat,
                    message,
                });
            }
            Action::PreviewImage {
                path,
                chat,
                message,
                card,
            } => {
                if crate::image_preview::can_view(&path) && path.is_file() {
                    self.open_viewer(
                        PreviewState::new(Some(path), chat, message).with_card(card),
                        ctx,
                    );
                } else {
                    self.actions.push(Action::OpenFile(path));
                }
            }
            Action::ZoomImageBy(factor) => {
                if let Some(preview) = &mut self.image_preview {
                    preview.zoom_by(factor);
                }
            }
            Action::ZoomImageIn => {
                if let Some(preview) = &mut self.image_preview {
                    preview.zoom_in();
                }
            }
            Action::ZoomImageOut => {
                if let Some(preview) = &mut self.image_preview {
                    preview.zoom_out();
                }
            }
            Action::FitImage => {
                if let Some(preview) = &mut self.image_preview {
                    preview.fit();
                }
            }
            Action::ImageActualSize => {
                if let Some(preview) = &mut self.image_preview {
                    preview.actual_size();
                }
            }
            Action::CloseImagePreview => {
                // The viewer owned the clip on screen, so leaving it releases
                // the player: a clip that kept playing had its sound over the
                // chat, and over the next picture opened from the strip.
                self.video.stop();
                self.video.set_expanded(false);
                self.image_preview = None;
                self.viewer_media.clear();
                self.viewer_media_chat = None;
                self.viewer_media_state.clear();
                self.refocus_composer(ctx);
            }
            Action::PreviewSticker(path) => {
                if path.is_file() {
                    self.sticker_view = Some(crate::image_preview::StickerPreview::new(path));
                    self.dialog = None;
                    self.picker = None;
                    // As for the image preview: the composer must not take
                    // Enter in the frame before the modal is known.
                    ctx.memory_mut(|memory| {
                        if let Some(focused) = memory.focused() {
                            memory.surrender_focus(focused);
                        }
                    });
                }
            }
            Action::CloseStickerPreview => {
                self.sticker_view = None;
                self.refocus_composer(ctx);
            }
            Action::ViewImage { message, card } => {
                if self.image_preview.is_none() {
                    return;
                }
                let Some(item) = self
                    .viewer_media
                    .iter()
                    .find(|item| item.id == message && item.card == card)
                    .cloned()
                else {
                    // The photo on screen, back from its motion clip, even
                    // when the album does not hold it.
                    if let Some(preview) = &mut self.image_preview
                        && preview.message() == message
                        && preview.motion().is_some()
                    {
                        self.video.stop();
                        let path = preview.path().map(std::path::Path::to_path_buf);
                        preview.show_item(path, message);
                    }
                    return;
                };
                // Stepping away from a clip that was playing stops it, and so
                // does going back from a motion clip to its photo.
                if self.video.message() != Some(item.id.as_str())
                    || self
                        .image_preview
                        .as_ref()
                        .is_some_and(|preview| preview.motion().is_some())
                {
                    self.video.stop();
                }
                // An item whose file is not here yet is shown for what it is
                // and offered for download. It is not shown as the picture
                // that happens to be on screen: that would be another file
                // under this item's name.
                let path = item.path.clone();
                if let Some(preview) = &mut self.image_preview {
                    preview.show_album_item(path, item.id.clone(), item.card);
                }
            }
            Action::ViewerStep(step) => {
                let Some(preview) = self.image_preview.as_ref() else {
                    return;
                };
                // A chat that is gone, or locked outside the open folder,
                // shows nothing more of its album: the viewer closes instead.
                if self
                    .chat(preview.chat())
                    .is_none_or(|chat| chat.locked && !self.locked_folder_open())
                {
                    self.apply(Action::CloseImagePreview, ctx);
                    return;
                }
                let Some(index) = preview.position(&self.viewer_media) else {
                    return;
                };
                // Stepping stops at either end of the album, as it always has.
                let Some(next) = index
                    .checked_add_signed(isize::from(step))
                    .filter(|next| *next < self.viewer_media.len())
                else {
                    return;
                };
                let item = self.viewer_media[next].clone();
                // Stepping away from a clip that was playing stops it, so its
                // sound does not carry over a photo.
                if self.video.message() != Some(item.id.as_str()) || preview.motion().is_some() {
                    self.video.stop();
                }
                // As above: a missing file keeps its own state.
                let path = item.path.clone();
                if let Some(preview) = &mut self.image_preview {
                    preview.show_album_item(path, item.id.clone(), item.card);
                }
            }
            Action::OpenFile(path) => {
                if crate::safety::can_open_attachment(&path) && path.is_file() {
                    if let Err(error) = open::that_detached(&path) {
                        log::warn!("could not open an attachment: {error}");
                        self.toast_error_offering(
                            crate::util::no_app_opens(&path),
                            path.parent().map(|folder| {
                                (crate::util::REVEAL, Action::OpenFolder(folder.to_owned()))
                            }),
                        );
                    } else {
                        // The program that took the file plays it alone: a
                        // clip of it playing here pauses, keeping its place.
                        self.video.hand_over(&path);
                    }
                } else {
                    self.toast("For safety, open this file yourself from its folder");
                    if let Some(folder) = path.parent() {
                        self.actions.push(Action::OpenFolder(folder.to_owned()));
                    }
                }
            }
            Action::ViewDocument {
                path,
                title,
                mime,
                chat,
                message,
            } => self.view_document(path, title, &mime, chat, message, ctx),
            Action::CloseMarkdown => {
                if let Some(reader) = self.markdown_viewer.take() {
                    self.markdown_retired = Some((ctx.input(|input| input.time), reader));
                }
                self.refocus_composer(ctx);
            }
            Action::PopOutDocument => self.pop_out_document(ctx),
            Action::ToggleMarkdownSource => {
                // An Office file has no source to switch to.
                if let Some(reader) = &mut self.markdown_viewer
                    && reader.office.is_none()
                {
                    reader.show_source = !reader.show_source;
                }
            }
            Action::ZoomMarkdown(factor) => {
                if let Some(reader) = &mut self.markdown_viewer {
                    reader.zoom_by(factor);
                }
            }
            Action::FindInMarkdown => {
                if let Some(reader) = &mut self.markdown_viewer {
                    reader.find(ctx);
                }
            }
            Action::CloseMarkdownSearch => {
                if let Some(reader) = &mut self.markdown_viewer {
                    reader.close_search();
                }
            }
            Action::OpenDocumentWindow {
                path,
                title,
                mime,
                chat,
                message,
                new_window,
            } => {
                self.open_document_window(path, title, &mime, chat, message, new_window, true, ctx);
            }
            Action::OpenDocumentsTogether {
                chat,
                documents,
                new_window,
            } => self.open_documents_together(&chat, documents, new_window, ctx),
            Action::DocumentWindow(command) => self.document_window_command(command, ctx),
            Action::ClosePdf => {
                if let Some(viewer) = self.pdf_viewer.take() {
                    viewer.stop();
                    if !viewer.pages().is_empty() {
                        self.pdf_places
                            .insert(viewer.path.clone(), (viewer.offset, viewer.zoom));
                    }
                    self.pdf_retired = Some((ctx.input(|input| input.time), viewer));
                }
                self.refocus_composer(ctx);
            }
            Action::FindInPdf
            | Action::ClosePdfSearch
            | Action::CopyPdfText
            | Action::SelectAllPdfText
            | Action::ZoomPdf(_) => {
                if let Some(viewer) = &mut self.pdf_viewer {
                    let toast = documents::pdf_command(viewer, &action, ctx);
                    self.pdf_toast(toast);
                }
            }
            Action::OpenLog(path) => self.backend.send(Command::OpenLog(path)),
            Action::ExportChat {
                chat,
                include_media,
            } => {
                if self.chat(&chat).is_some_and(|chat| !chat.locked) && self.chat_export.is_none() {
                    self.sync_chat_export_permission();
                    self.chat_export_sequence = self.chat_export_sequence.wrapping_add(1);
                    let request = self.chat_export_sequence;
                    self.chat_export = Some((request, Default::default()));
                    self.backend.send(Command::ExportChat {
                        request,
                        chat,
                        include_media,
                    });
                }
            }
            Action::CancelChatExport => self.backend.send(Command::CancelChatExport),
            Action::SaveAttachmentAs { path, name } => {
                self.backend
                    .send(Command::SaveAttachmentAs { source: path, name });
            }
            Action::SaveAttachments { files } => {
                self.backend.send(Command::SaveAttachments { files });
            }
            Action::OpenFolder(path) => {
                if path.is_dir() {
                    if let Err(error) = open::that_detached(&path) {
                        self.toast_error(format!("Could not open the folder: {error}"));
                    }
                } else {
                    self.toast_error("The folder is unavailable");
                }
            }
            Action::OpenUrl(url) => {
                if let Some((token, video)) = crate::safety::call_link(&url) {
                    if crate::calls::group_calls_enabled() {
                        self.dialog = Some(Dialog::ConfirmJoinCallLink { token, video });
                    } else {
                        self.toast(crate::i18n::gettext(
                            self.locale,
                            "Zeus can't join group calls yet: open the link on your phone.",
                        ));
                    }
                } else if let Some(code) = crate::safety::group_invite_code(&url) {
                    self.invite = Some(crate::model::GroupInvite {
                        code: code.clone(),
                        state: crate::model::InviteState::Loading,
                    });
                    self.dialog = Some(Dialog::JoinGroup);
                    self.backend.send(Command::PreviewInvite(code));
                } else if let Some(url) = crate::safety::external_url(&url) {
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                } else {
                    self.toast_error("This link type cannot be opened from Zeus");
                }
            }
            Action::ReadLink(url) => {
                let modifiers = ctx.input(|input| input.modifiers);
                let reads = if self.settings.open_links_in_reader {
                    !modifiers.command
                } else {
                    modifiers.alt
                };
                self.open_link(url, reads, ctx);
            }
            Action::OpenInReader(url) => self.open_link(url, true, ctx),
            Action::ReaderFollow(url) => {
                let external = ctx.input(|input| input.modifiers.command);
                match (&mut self.reader, crate::safety::external_url(&url)) {
                    (Some(reader), Some(link)) if !external && crate::reader::readable(&link) => {
                        if reader.current() != link {
                            reader.stack.push(link);
                            reader.changed = ctx.input(|input| input.time);
                            // Only the page on screen keeps its pictures.
                            reader.textures.clear();
                            crate::reader::forget_pictures();
                        }
                    }
                    _ => self.apply(Action::OpenUrl(url), ctx),
                }
            }
            Action::ReaderBack => {
                if let Some(reader) = &mut self.reader {
                    if reader.stack.len() > 1 {
                        reader.stack.pop();
                        reader.changed = ctx.input(|input| input.time);
                        reader.textures.clear();
                        crate::reader::forget_pictures();
                    } else {
                        self.reader = None;
                        crate::reader::forget_pictures();
                    }
                }
            }
            Action::CloseReader => {
                self.reader = None;
                crate::reader::forget_pictures();
            }
            Action::JoinCallLink { token, video } => {
                let asked = Dialog::ConfirmJoinCallLink {
                    token: token.clone(),
                    video,
                };
                if self.dialog.as_ref() == Some(&asked) {
                    self.dialog = None;
                }
                self.join_call_link(token, video);
            }
            Action::CopyText(text) => {
                ctx.copy_text(text);
                self.toast("Copied");
            }
            Action::CopyImage(path) => {
                self.backend.send(Command::PrepareClipboardImage(path));
            }
            Action::CopyFile(path) => match crate::drag_out::copy_file(&path) {
                Ok(()) => self.toast("Copied"),
                Err(error) => self.toast_error(format!("Could not copy file: {error}")),
            },
            Action::DismissToast(index) => {
                if index < self.toasts.len() {
                    self.toasts.remove(index);
                }
            }
            Action::Reply(id) => {
                // Replying while editing starts a new message: the edited
                // text must not go out as the reply, and the draft it set
                // aside comes back to carry it.
                if self.end_edit().is_some() {
                    self.set_composer_cursor(ctx, self.composer.chars().count());
                }
                self.reply_to = Some(id.clone().into());
                self.focus_composer = true;
                let loaded = self.open_chat.as_deref().is_some_and(|chat| {
                    self.conversations
                        .get(chat)
                        .is_some_and(|conversation| conversation.message(&id).is_some())
                });
                if !loaded && let Some(chat) = self.open_chat.clone() {
                    // A starred row can reply before its chat has paged to
                    // the message. The quote starts again once that page arrives.
                    self.reply_when_loaded = Some((chat, id));
                } else {
                    self.reply_when_loaded = None;
                }
            }
            Action::ReplyPrivately { chat, message } => {
                if self.open_chat.as_deref() != Some(chat.as_str())
                    || self
                        .chat(&chat)
                        .is_some_and(|source| source.locked && !self.locked_folder_open())
                {
                    return;
                }
                let Some(original) = self
                    .conversations
                    .get(&chat)
                    .and_then(|conversation| conversation.message(&message))
                    .cloned()
                else {
                    return;
                };
                let Some(recipient) = original.private_reply_recipient().map(str::to_owned) else {
                    return;
                };
                if self.chat(&recipient).is_some_and(|chat| {
                    chat.read_only || (chat.locked && !self.locked_folder_open())
                }) {
                    return;
                }
                let name = self.display_name_or(&recipient, original.sender_name.as_deref());
                self.apply(
                    Action::StartChat {
                        id: recipient.clone(),
                        name,
                        dismiss_dialog: true,
                    },
                    ctx,
                );
                if self.open_chat.as_deref() == Some(recipient.as_str()) {
                    self.reply_to = Some(crate::model::ReplyTarget {
                        id: message,
                        chat: Some(chat),
                    });
                    self.focus_composer = true;
                }
            }
            Action::CancelReply => {
                self.reply_to = None;
                self.reply_when_loaded = None;
            }
            Action::SetStar {
                chat,
                message,
                starred,
            } => {
                self.backend.send(Command::SetStar {
                    chat,
                    message,
                    starred,
                });
            }
            Action::ToggleForwardRecipient(id) => {
                if !matches!(self.dialog, Some(Dialog::Forward { .. }))
                    || self.forward_reviewing
                    || !self.chat(&id).is_some_and(Chat::can_send)
                {
                    return;
                }
                if self.forward_recipients.contains(&id) {
                    self.forward_recipients.retain(|recipient| recipient != &id);
                } else if self.forward_limit == 1 {
                    // A message that may go to one chat only: the new choice
                    // replaces the old one, as a radio button would.
                    self.forward_recipients = vec![id];
                } else if self.forward_recipients.len() < self.forward_limit {
                    self.forward_recipients.push(id);
                }
            }
            Action::ReviewForward => {
                if matches!(self.dialog, Some(Dialog::Forward { .. }))
                    && self.forward_recipients.len() > 1
                {
                    self.forward_reviewing = true;
                }
            }
            Action::BackToForwardSelection => self.forward_reviewing = false,
            Action::ConfirmForward => {
                let Some(Dialog::Forward { chat, messages }) = self.dialog.clone() else {
                    return;
                };
                // One recipient goes at once; several only from their
                // confirmation.
                let confirmed = match self.forward_recipients.len() {
                    0 => false,
                    1 => true,
                    _ => self.forward_reviewing,
                };
                if !confirmed
                    || messages.is_empty()
                    || self.forward_recipients.len() > self.forward_limit
                {
                    return;
                }
                // Recheck the complete selection before dispatch. A destination may
                // have become locked or read-only while the review was open.
                // Locked chats are writable, but, as in the picker, never a
                // forwarding destination.
                let writable: std::collections::HashSet<_> = self
                    .chats
                    .iter()
                    .filter(|chat| chat.can_send() && !chat.locked)
                    .map(|chat| chat.id.clone())
                    .collect();
                let count = self.forward_recipients.len();
                self.forward_recipients.retain(|id| writable.contains(id));
                if self.forward_recipients.len() != count {
                    self.forward_reviewing = false;
                    self.toast_error(
                        crate::i18n::gettext(self.locale, "A selected chat is no longer writable")
                            .into_owned(),
                    );
                    return;
                }
                let to_chats = std::mem::take(&mut self.forward_recipients);
                self.backend.send(Command::Forward {
                    from_chat: chat,
                    messages,
                    to_chats,
                });
                self.follow_sent_chat();
                self.dialog = None;
                self.forward_search.clear();
                self.forward_reviewing = false;
                self.selection = None;
            }
            Action::ForwardDropped {
                from_chat,
                messages,
                to_chat,
            } => {
                let Some(title) = self
                    .chat(&to_chat)
                    .filter(|chat| chat.can_send())
                    .map(|chat| self.chat_title(chat))
                else {
                    self.toast_error(
                        crate::i18n::gettext(self.locale, "A selected chat is no longer writable")
                            .into_owned(),
                    );
                    return;
                };
                if messages.is_empty() || from_chat == to_chat {
                    return;
                }
                // A carried selection has gone where it was going.
                if self
                    .selection
                    .as_ref()
                    .is_some_and(|(chat, _)| *chat == from_chat)
                {
                    self.selection = None;
                }
                self.backend.send(Command::Forward {
                    from_chat,
                    messages,
                    to_chats: vec![to_chat],
                });
                self.follow_sent_chat();
                self.toast(format!("Forwarded to {title}"));
            }
            Action::ForwardHere { chat, messages } => {
                if messages.is_empty() || !self.chat(&chat).is_some_and(|known| known.can_send()) {
                    return;
                }
                self.backend.send(Command::Forward {
                    from_chat: chat.clone(),
                    messages,
                    to_chats: vec![chat],
                });
                self.follow_sent_chat();
                self.toast(crate::i18n::gettext(self.locale, "Sent again").into_owned());
            }
            Action::StartSelection => {
                // Choosing it again keeps what is already ticked.
                if let Some(chat) = self.open_chat.clone()
                    && self
                        .selection
                        .as_ref()
                        .is_none_or(|(selected, _)| *selected != chat)
                {
                    self.selection = Some((chat, Vec::new()));
                    self.selection_anchor = None;
                }
            }
            Action::SelectMessage(id) => {
                if let Some(chat) = self.open_chat.clone()
                    && self
                        .conversations
                        .get(&chat)
                        .and_then(|conversation| conversation.message(&id))
                        .is_some_and(|message| can_select(&message.content))
                {
                    self.selection = Some((chat, vec![id.clone()]));
                    self.selection_anchor = Some(id);
                }
            }
            Action::SelectRange(id) => {
                let Some((chat, ids)) = self.selection.clone() else {
                    return;
                };
                let Some(conversation) = self.conversations.get(chat.as_str()) else {
                    return;
                };
                let anchor = self.selection_anchor.clone().unwrap_or_else(|| id.clone());
                let mut ids = ids;
                add_range(&conversation.messages, &mut ids, &anchor, &id);
                self.selection = Some((chat, ids));
                self.selection_anchor = Some(id);
            }
            Action::SweepMessages { anchor, to } => {
                let Some(chat) = self.open_chat.clone() else {
                    return;
                };
                // A sweep adds to what was selected when it began, so
                // dragging back leaves out the rows it passes again.
                if self
                    .sweep
                    .as_ref()
                    .is_none_or(|sweep| sweep.chat != chat || sweep.anchor != anchor)
                {
                    let base = self
                        .selection
                        .as_ref()
                        .filter(|(selected, _)| *selected == chat)
                        .map(|(_, ids)| ids.clone())
                        .unwrap_or_default();
                    self.sweep = Some(Sweep {
                        chat: chat.clone(),
                        anchor: anchor.clone(),
                        to: to.clone(),
                        base,
                    });
                }
                {
                    let Some(sweep) = self.sweep.as_mut() else {
                        return;
                    };
                    sweep.to.clone_from(&to);
                }
                let base = self
                    .sweep
                    .as_ref()
                    .map(|sweep| sweep.base.clone())
                    .unwrap_or_default();
                let range = self.conversations.get(chat.as_str()).map(|conversation| {
                    let mut ids = base;
                    add_range(&conversation.messages, &mut ids, &anchor, &to);
                    ids
                });
                let Some(ids) = range else {
                    return;
                };
                // An open selection stays open, as its check boxes do, even
                // with nothing in it.
                let open = self
                    .selection
                    .as_ref()
                    .is_some_and(|(selected, _)| *selected == chat);
                self.selection = (open || !ids.is_empty()).then_some((chat, ids));
                self.selection_anchor = Some(to);
            }
            Action::EndSweep => self.sweep = None,
            Action::ToggleSelected(id) => {
                let mut next = self.selection.clone();
                if let Some((chat, ids)) = next.as_mut() {
                    let selectable = self
                        .conversations
                        .get(chat.as_str())
                        .and_then(|conversation| conversation.message(&id))
                        .is_some_and(|message| can_select(&message.content));
                    if !selectable {
                        return;
                    }
                    self.selection_anchor = Some(id.clone());
                    if let Some(index) = ids.iter().position(|selected| *selected == id) {
                        ids.remove(index);
                    } else {
                        ids.push(id);
                        if let Some(conversation) = self.conversations.get(chat.as_str()) {
                            let position = |id: &String| {
                                conversation
                                    .messages
                                    .iter()
                                    .position(|message| message.id == *id)
                                    .unwrap_or(usize::MAX)
                            };
                            ids.sort_by_key(position);
                        }
                    }
                }
                self.selection = next;
            }
            Action::CancelSelection => {
                self.selection = None;
                self.sweep = None;
            }
            Action::Edit(id) => {
                let open = self.open_chat.clone();
                let text =
                    open.as_deref()
                        .and_then(|chat| self.conversations.get(chat))
                        .and_then(|conversation| conversation.message(&id))
                        .and_then(|message| match &message.content {
                            Content::Text { text, .. } => Some(text.clone()),
                            _ => None,
                        })
                        .or_else(|| {
                            let chat = open.as_deref()?;
                            let entry = self.starred.iter().find(|entry| {
                                entry.message.chat == chat && entry.message.id == id
                            })?;
                            match &entry.message.content {
                                Content::Text { text, .. } => Some(text.clone()),
                                _ => None,
                            }
                        });
                if let Some(text) = text {
                    // The draft is set aside while the edit holds the
                    // composer. Editing another message instead keeps the
                    // draft already set aside.
                    if self.editing.is_none() {
                        self.edit_stash = Some(EditStash {
                            text: std::mem::take(&mut self.composer),
                            mentions: std::mem::take(&mut self.composer_mentions),
                            attachments: AttachmentDraft {
                                pending: std::mem::take(&mut self.pending),
                                view_once: std::mem::take(&mut self.pending_view_once),
                                quoting: self.reply_to.take(),
                            },
                        });
                    }
                    self.editing = Some(id);
                    self.composer_tools_open = false;
                    self.reply_to = None;
                    let cursor = text.chars().count();
                    self.composer = text;
                    self.composer_mentions.clear();
                    self.emoji_start = None;
                    self.mention_start = None;
                    self.set_composer_cursor(ctx, cursor);
                    self.focus_composer = true;
                }
            }
            Action::SaveEdit { chat, id, text } => {
                if let Some(message) = self
                    .conversations
                    .get_mut(&chat)
                    .and_then(|conversation| conversation.message_mut(&id))
                {
                    message.content = Content::text(text.clone());
                    message.edited = true;
                }
                self.backend.send(Command::EditText {
                    chat,
                    id,
                    text,
                    mentions: Vec::new(),
                });
            }
            Action::CancelEdit => {
                if self.end_edit().is_some() {
                    self.set_composer_cursor(ctx, self.composer.chars().count());
                }
            }
            Action::DeleteForEveryone { chat, id } => {
                if let Some(message) = self
                    .conversations
                    .get_mut(&chat)
                    .and_then(|conversation| conversation.message_mut(&id))
                {
                    message.content = Content::Revoked;
                }
                self.prune_selection();
                self.forget_star(&chat, &id);
                self.backend.send(Command::Revoke { chat, id });
            }
            Action::DeleteForMe { chat, id } => {
                // The message stays until WhatsApp accepts the deletion.
                // `Event::MessageDeleted` removes it and prunes the selection.
                self.backend.send(Command::DeleteLocal { chat, id });
            }
            Action::Attach { documents } => {
                if let Some(chat) = self.open_chat.clone() {
                    self.backend.send(Command::PickFiles { chat, documents });
                }
            }
            Action::SetComposerTools(open) => {
                self.composer_tools_open = open;
                if open {
                    self.picker = None;
                    self.reaction_target = None;
                    self.reaction_anchor = None;
                }
            }
            Action::SendFiles(paths) => {
                self.stage_files(paths);
                if !self.pending.is_empty() {
                    ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("composer-text")));
                }
            }
            Action::SendPending {
                account,
                chat,
                caption,
                mentions,
            } => self.send_pending(account, chat, caption, mentions),
            Action::RemovePending(index) => {
                if index < self.pending.len() {
                    self.pending.remove(index);
                    self.pending_view_once &= !self.pending.is_empty();
                    self.forget_unstaged_pictures();
                }
            }
            Action::SetPendingViewOnce(view_once) => {
                self.set_pending_view_once(view_once);
            }
            Action::EditPicture(target) => {
                // Whatever was being waited for is not what is wanted now.
                self.picture_inspecting = None;
                // Read out before anything is written back, so the borrow of
                // the strip ends here.
                let pasted = match self.staged_at(target) {
                    Some(at) => match &self.pending[at].item {
                        Pending::Picture {
                            width,
                            height,
                            rgba,
                            ..
                        } => Some((*width as u32, *height as u32, rgba.clone())),
                        Pending::File(_) | Pending::Document(_) => None,
                    },
                    None => None,
                };
                let file = match self.staged_at(target) {
                    Some(at) => match &self.pending[at].item {
                        Pending::File(path) => Some(path.clone()),
                        Pending::Picture { .. } | Pending::Document(_) => None,
                    },
                    None => None,
                };
                if let Some((width, height, rgba)) = pasted {
                    self.picture_edit = Some(crate::model::PictureEdit::new(
                        target,
                        crate::model::PictureSource::Pasted(rgba),
                        width,
                        height,
                    ));
                } else if let Some(path) = file {
                    // A picture that was cropped before opens on the original
                    // with the crop it had, so cropping it again does not
                    // stack another lossy pass on the one before it.
                    if let Some(origin) = self.picture_origins.get(&target).cloned() {
                        self.picture_edit = Some(crate::model::PictureEdit {
                            target,
                            source: origin.source,
                            width: origin.width,
                            height: origin.height,
                            crop: origin.crop,
                            turns: origin.turns,
                            marks: origin.marks,
                        });
                    } else if Pending::is_picture_file(&path) {
                        // Its size has to be read before the cropper can open
                        // on it, and only this answer may open it.
                        self.picture_inspecting = Some(target);
                        self.backend.send(Command::InspectPicture { target, path });
                    }
                }
            }
            Action::ApplyPictureEdit => {
                // The editor is closing, and its picture and picker go with it.
                self.picture_texture = None;
                self.picker = None;
                if let Some(edit) = self.picture_edit.take() {
                    // Held against the attachment until the file lands, so a
                    // second edit started meanwhile cannot take its origin.
                    self.picture_applying.insert(
                        edit.target,
                        crate::model::PictureOrigin {
                            source: edit.source.clone(),
                            width: edit.width,
                            height: edit.height,
                            crop: edit.crop,
                            turns: edit.turns,
                            marks: edit.marks.clone(),
                        },
                    );
                    self.backend.send(Command::ApplyPictureEdit {
                        target: edit.target,
                        source: edit.source,
                        width: edit.width,
                        height: edit.height,
                        crop: edit.crop,
                        turns: edit.turns,
                        marks: edit.marks,
                    });
                }
            }
            Action::CancelPictureEdit => {
                self.picker = None;
                self.picture_edit = None;
                self.picture_texture = None;
                self.picture_inspecting = None;
            }
            Action::ClearPending => {
                self.pending.clear();
                self.pending_view_once = false;
                self.forget_unstaged_pictures();
            }
            Action::PlayVoice { message, path } => self.play_voice(message, path),
            Action::PlayVideo { message, path } => self.play_video(message, path),
            Action::PlayVideoWhenDownloaded(message) => {
                self.voice_chat = None;
                self.voice_wanted = None;
                self.video_wanted = self.open_chat.clone().map(|chat| (chat, message));
            }
            Action::SeekVideo { message, fraction } => self.video.seek(&message, fraction),
            Action::ToggleVideoSound => self.video.toggle_mute(),
            Action::CycleVideoSpeed => self.video.cycle_speed(),
            Action::ExpandVideo { message, path } => self.expand_video(message, path, ctx),
            Action::SeekVoice {
                message,
                path,
                fraction,
            } => {
                // One sound at a time, and the clip the reader picked wins
                // over one a run is still fetching.
                self.video.stop();
                self.voice_wanted = None;
                self.voice_chat = self.open_chat.clone();
                self.voice_clip_chat = self.open_chat.clone();
                self.sync_voice_speed();
                if let Err(error) = self.player.seek(&message, &path, fraction) {
                    self.toast_error(error);
                }
            }
            Action::SetVoiceSpeed(speed) => {
                self.settings.voice_speed = crate::audio::supported_speed(speed);
                self.sync_voice_speed();
                self.mark_settings_dirty();
            }
            Action::StartRecording => {
                if self.open_chat.is_some() && self.recording.is_none() {
                    self.picker = None;
                    self.composer_tools_open = false;
                    // An offline demo never opens the microphone.
                    #[cfg(any(test, feature = "demo"))]
                    let recorder = if self.backend.is_offline() {
                        Recorder::simulated(self.waker.clone())
                    } else {
                        Recorder::start(self.waker.clone(), self.settings.microphone_id())
                    };
                    #[cfg(not(any(test, feature = "demo")))]
                    let recorder =
                        Recorder::start(self.waker.clone(), self.settings.microphone_id());
                    self.recording = Some(recorder);
                }
            }
            Action::CancelRecording => {
                self.recording = None;
                self.refocus_composer(ctx);
            }
            Action::SendRecording => {
                self.send_recording();
                self.refocus_composer(ctx);
            }
            Action::DiscardUnsentVoice => self.unsent_voice = None,
            Action::SetMuted(chat, until) => {
                if let Some(known) = self.chat_mut(&chat) {
                    known.muted_until = until;
                }
                self.backend.send(Command::SetMuted(chat, until));
            }
            Action::SetLocked(chat, locked) => {
                if let Some(known) = self.chat_mut(&chat) {
                    known.locked = locked;
                }
                // Locking the open chat closes it, as the phone does.
                if locked && self.open_chat.as_deref() == Some(chat.as_str()) {
                    self.hide_locked_chat(&chat);
                }
                self.backend.send(Command::SetLocked(chat, locked));
            }
            Action::TogglePicker(tab) => {
                self.composer_tools_open = false;
                self.emoji_start = None;
                self.mention_start = None;
                self.reaction_target = None;
                self.reaction_anchor = None;
                if self.picker == Some(tab) {
                    self.picker = None;
                    if self.picture_edit.is_none() {
                        self.refocus_composer(ctx);
                    }
                } else {
                    self.picker = Some(tab);
                    if self.settings.picker_mode != tab {
                        self.settings.picker_mode = tab;
                        self.mark_settings_dirty();
                    }
                    self.picker_search.clear();
                    self.picker_focus = tab == PickerTab::Emoji;
                    if tab == PickerTab::Emoji {
                        crate::emoji::prewarm(
                            ctx,
                            crate::ui::picker::first_page(&self.settings.recent_emoji),
                        );
                    }
                    self.emoji_selected = 0;
                    self.emoji_jump = None;
                    if tab == PickerTab::Stickers {
                        self.stickers_pending = self.stickers.is_empty()
                            && self.stickers_saved.is_empty()
                            && self.sticker_packs.is_empty();
                        self.backend.send(Command::RecentStickers);
                    }
                    if tab == PickerTab::Gifs && self.gif_results.is_empty() {
                        self.actions.push(Action::SearchGifs(String::new()));
                    }
                }
            }
            Action::ClosePicker => {
                let was_reaction = self.reaction_target.is_some();
                if let Some((chat, message)) = &self.reaction_target {
                    egui::Popup::close_id(
                        ctx,
                        crate::ui::conversation::bubble_id(chat, message).with("popup"),
                    );
                }
                self.picker = None;
                self.reaction_target = None;
                self.reaction_anchor = None;
                self.emoji_jump = None;
                if !was_reaction && self.picture_edit.is_none() {
                    self.refocus_composer(ctx);
                }
            }
            Action::OpenReactionPicker {
                chat,
                message,
                beside_menu,
            } => {
                self.focus_composer = false;
                self.emoji_start = None;
                self.mention_start = None;
                self.picker = None;
                let id = crate::ui::conversation::bubble_id(&chat, &message);
                // Anchor to the menu when it stays open, else to the hover
                // button that opened the picker.
                let anchor = if beside_menu {
                    "menu-rect"
                } else {
                    "react-rect"
                };
                self.reaction_anchor =
                    ctx.data(|data| data.get_temp::<egui::Rect>(id.with(anchor)));
                self.reaction_beside_menu = beside_menu;
                self.reaction_target = Some((chat, message));
                let frequent: Vec<String> = self
                    .settings
                    .reaction_emoji
                    .iter()
                    .map(|(emoji, _)| emoji.clone())
                    .collect();
                crate::emoji::prewarm(ctx, crate::ui::picker::first_page(&frequent));
                self.picker_search.clear();
                self.picker_focus = true;
                self.emoji_selected = 0;
                self.emoji_jump = None;
            }
            Action::InsertEmoji(emoji) => {
                self.insert_in_composer(ctx, &emoji);
                self.remember_emoji(&emoji);
                self.focus_composer = true;
            }
            Action::InsertEmojiCompletion { emoji, start, end } => {
                let starts_with_colon = start
                    .checked_add(1)
                    .is_some_and(|after| self.composer.get(start..after) == Some(":"));
                if starts_with_colon
                    && start <= end
                    && self.composer.is_char_boundary(start)
                    && self.composer.is_char_boundary(end)
                {
                    self.composer.replace_range(start..end, &emoji);
                    let cursor = self.composer[..start].chars().count() + emoji.chars().count();
                    self.set_composer_cursor(ctx, cursor);
                    self.remember_emoji(&emoji);
                    self.focus_composer = true;
                }
                self.emoji_start = None;
            }
            Action::CloseEmojiSuggestions => {
                self.emoji_start = None;
                self.focus_composer = true;
            }
            Action::InsertMention {
                id,
                name,
                start,
                end,
            } => {
                let chat = self.current_chat();
                let everyone =
                    id == crate::mentions::ALL_ID && chat.is_some_and(Chat::can_mention_everyone);
                let member = chat.is_some_and(|chat| {
                    chat.is_group() && chat.participants.iter().any(|known| known == &id)
                });
                // The list opens on `@` or on the trigger Settings picked;
                // either way the person goes in as `@Name`, the form
                // `encode_composer_mentions` turns into WhatsApp's token.
                let trigger = self.settings.mention_trigger;
                let mention_at = self.composer.get(start..).is_some_and(|rest| {
                    rest.chars()
                        .next()
                        .is_some_and(|first| first.is_ascii() && trigger.starts_mention(first))
                });
                if (member || everyone)
                    && start <= end
                    && self.composer.is_char_boundary(start)
                    && self.composer.is_char_boundary(end)
                    && mention_at
                {
                    let mention = if everyone {
                        format!("@{}", crate::mentions::ALL_USER)
                    } else {
                        format!("@{name}")
                    };
                    let inserted = format!("{mention} ");
                    // A deleted selection may still be in the text editor's
                    // undo history. When a new person is actually picked,
                    // discard selections no longer in the rest of the draft:
                    // an old person with the same name could otherwise win.
                    let before = &self.composer[..start];
                    let after = &self.composer[end..];
                    self.composer_mentions.retain(|old| {
                        let shown = format!("@{}", old.name);
                        find_named_mention(before, &shown).is_some()
                            || find_named_mention(after, &shown).is_some()
                    });
                    self.composer.replace_range(start..end, &inserted);
                    if !everyone {
                        self.composer_mentions.push(ComposerMention { id, name });
                    }
                    let cursor = self.composer[..start + inserted.len()].chars().count();
                    self.set_composer_cursor(ctx, cursor);
                    self.focus_composer = true;
                    ctx.request_discard("picked composer mention");
                }
                self.emoji_start = None;
                self.mention_start = None;
            }
            Action::CloseMentions => {
                if self.mention_start.take().is_some() {
                    ctx.request_discard("closed composer mentions");
                }
            }
            Action::SaveSticker(path) => {
                self.backend.send(Command::SaveSticker { path });
                self.toast(crate::i18n::gettext(self.locale, "Added to favorites"));
            }
            Action::RemoveRecentSticker(path) => {
                self.stickers.retain(|recent| *recent != path);
                self.backend.send(Command::RemoveRecentSticker { path });
            }
            Action::ForgetSticker(path) => {
                self.backend.send(Command::ForgetSticker { path });
            }
            Action::ImportStickerUrl(url) => {
                self.sticker_import_pending = true;
                self.sticker_link.clear();
                self.backend.send(Command::ImportStickerUrl { url });
            }
            Action::PickStickerArchive => {
                self.sticker_import_pending = true;
                self.backend.send(Command::PickStickerArchive);
            }
            Action::DeleteStickerPack(dir) => {
                if self.sticker_shelf == StickerShelf::Pack(dir.clone()) {
                    self.sticker_shelf = StickerShelf::Recent;
                }
                self.backend.send(Command::DeleteStickerPack { dir });
            }
            Action::CreateStickerPack(name) => {
                let name = name.trim().to_owned();
                if !name.is_empty() {
                    // The backend picks the folder; select the pack once the
                    // next Stickers event lists it.
                    self.sticker_pack_created = Some(name.clone());
                    self.backend.send(Command::CreateStickerPack { name });
                }
            }
            Action::SelectStickerShelf(shelf) => {
                self.sticker_shelf = shelf;
            }
            Action::ViewStickerPack(message) => {
                if let Some(chat) = self.open_chat.clone() {
                    self.sticker_preview = None;
                    self.sticker_preview_pending = true;
                    self.dialog = Some(Dialog::StickerPack);
                    self.backend
                        .send(Command::ViewStickerPack { chat, message });
                }
            }
            Action::DropOnSticker(path) => {
                if !is_sound_file(&path) {
                    self.backend.send(Command::OpenStickerSource { path });
                } else if self.sticker_draft.is_some() {
                    self.stop_sticker_preview_sound();
                    let video = draft_source(&self.sticker_draft);
                    if let Some(draft) = self.sticker_draft.as_mut() {
                        draft.sound_loading = true;
                    }
                    self.backend.send(Command::LoadStickerSound {
                        file: Some(path),
                        video,
                    });
                }
            }
            Action::PickStickerPicture => {
                self.backend.send(Command::PickStickerPicture);
            }
            Action::MakeSticker { send } => {
                // The creator stays open with a spinner while the sticker
                // encodes, and closes once it is made.
                let chat = if send { self.open_chat.clone() } else { None };
                let quoting = chat.as_ref().and(self.reply_to.clone());
                if let Some(draft) = self.sticker_draft.as_mut()
                    && !draft.making
                {
                    draft.making = true;
                    let command = Command::MakeSticker {
                        source: draft.source.clone(),
                        crop: draft.crop,
                        transparent: draft.transparent && draft.keep_transparent,
                        emojis: crate::sticker_meta::clean_emojis(&draft.emojis),
                        kind: draft.kind,
                        trim: draft.trim,
                        sound: draft
                            .sound
                            .as_ref()
                            .map(|sound| (sound.file.clone(), sound.start_ms, sound.end_ms)),
                        chat,
                        quoting,
                    };
                    self.backend.send(command);
                    self.stop_sticker_preview_sound();
                }
            }
            Action::PickStickerSound => {
                if let Some(draft) = &self.sticker_draft {
                    self.backend.send(Command::PickStickerSound {
                        video: draft.source.clone(),
                    });
                }
            }
            Action::SetStickerVideoSound(on) => {
                self.stop_sticker_preview_sound();
                if let Some(draft) = self.sticker_draft.as_mut() {
                    if on {
                        // The track's own length arrives once it is read;
                        // until then it follows the picture.
                        draft.sound = Some(sound_draft_of(draft, None, draft.length_ms));
                        draft.sound_loading = true;
                        let video = draft.source.clone();
                        self.backend
                            .send(Command::LoadStickerSound { file: None, video });
                    } else if draft
                        .sound
                        .as_ref()
                        .is_some_and(|sound| sound.file.is_none())
                    {
                        draft.sound = None;
                    }
                }
            }
            Action::RemoveStickerSound => {
                self.stop_sticker_preview_sound();
                if let Some(draft) = self.sticker_draft.as_mut() {
                    draft.sound = None;
                }
            }
            Action::StopStickerSoundPreview => self.stop_sticker_preview_sound(),
            Action::ToggleStickerSoundPreview => {
                let playing = matches!(
                    self.player.status(STICKER_PREVIEW_KEY).state,
                    crate::audio::State::Playing | crate::audio::State::Loading
                );
                if playing {
                    self.sticker_preview_sound = None;
                    self.player.stop();
                } else if let Some(draft) = self.sticker_draft.as_mut()
                    && let Some(sound) = &draft.sound
                {
                    if draft.preview_waiting {
                        draft.preview_waiting = false;
                    } else {
                        let command = Command::PreviewStickerSound {
                            file: sound.file.clone(),
                            video: draft.source.clone(),
                            start_ms: sound.start_ms,
                            end_ms: sound.end_ms,
                        };
                        draft.preview_waiting = true;
                        self.backend.send(command);
                    }
                }
            }
            Action::AddStickerPack => {
                if let Some((pack, _)) = &self.sticker_preview {
                    self.backend.send(Command::AddStickerPack {
                        dir: pack.dir.clone(),
                        name: pack.name.clone(),
                    });
                }
                self.dialog = None;
            }
            Action::ShareStickerPack(dir) => {
                if let Some(chat) = self.open_chat.clone() {
                    self.picker = None;
                    self.toast(crate::i18n::gettext(
                        self.locale,
                        "Sending the sticker pack…",
                    ));
                    self.backend.send(Command::SendStickerPack { chat, dir });
                    self.follow_sent_chat();
                }
            }
            Action::SetStickerPack {
                pack,
                sticker,
                member,
            } => {
                self.backend.send(Command::SetStickerPack {
                    pack,
                    sticker,
                    member,
                });
            }
            Action::SendSticker(path) => {
                if let Some(chat) = self.open_chat.clone() {
                    let quoting = self.reply_to.take();
                    let quoted = quoting.clone();
                    // The sticker shows at the end of the chat at once,
                    // popping in as a sent bubble does, until its message
                    // arrives.
                    let upload = self.begin_upload(
                        &chat,
                        crate::model::UploadKind::Sticker,
                        String::new(),
                        Some(crate::model::UploadPreview::File(path.clone())),
                    );
                    self.backend.send(Command::SendSticker {
                        chat,
                        path,
                        quoting,
                        upload: Some(upload),
                    });
                    self.picker = None;
                    self.follow_outgoing(quoted.as_ref());
                    self.refocus_composer(ctx);
                }
            }
            Action::FormatComposer { format, start, end } => {
                self.format_composer(ctx, format, start, end);
            }
            Action::ReplaceComposerWord {
                start,
                end,
                word,
                with,
            } => {
                self.replace_composer_word(ctx, start..end, &word, &with);
            }
            Action::SpellingWord(word, add) => {
                let known = |known: &String| known.to_lowercase() == word.to_lowercase();
                self.settings
                    .spelling_words
                    .retain(|known_word| !known(known_word));
                if add {
                    self.settings.spelling_words.push(word);
                }
                self.mark_settings_dirty();
                self.refocus_composer(ctx);
            }
            Action::IgnoreSpelling(word) => {
                crate::spelling::ignore(&word);
                self.refocus_composer(ctx);
            }
            Action::SearchGifs(query) => {
                self.gif_query = query.clone();
                self.gif_pending = true;
                self.gif_error = None;
                self.backend.send(Command::SearchGifs {
                    query,
                    key: self.settings.effective_giphy_key().unwrap_or_default(),
                });
            }
            Action::SendGif(gif) => {
                if let Some(chat) = self.open_chat.clone() {
                    self.toast("Sending GIF…");
                    let quoting = self.reply_to.take();
                    let quoted = quoting.clone();
                    self.backend.send(Command::SendGif { chat, gif, quoting });
                    self.picker = None;
                    self.follow_outgoing(quoted.as_ref());
                    self.refocus_composer(ctx);
                }
            }
            Action::PasteImage {
                width,
                height,
                rgba,
            } => {
                // Stage the files so the user can add a caption.
                if self.open_chat.is_some() {
                    self.stage(Pending::Picture {
                        width,
                        height,
                        rgba: std::sync::Arc::new(rgba),
                        texture: None,
                    });
                    self.focus_composer = true;
                    ctx.memory_mut(|memory| {
                        memory.request_focus(egui::Id::new("composer-text"));
                    });
                }
            }
            Action::React {
                chat,
                message,
                emoji,
            } => {
                if !emoji.is_empty() {
                    let count = self
                        .settings
                        .reaction_emoji
                        .iter()
                        .find(|(known, _)| known == &emoji)
                        .map_or(1, |(_, count)| count.saturating_add(1));
                    self.settings
                        .reaction_emoji
                        .retain(|(known, _)| known != &emoji);
                    self.settings
                        .reaction_emoji
                        .insert(0, (emoji.clone(), count));
                    self.settings
                        .reaction_emoji
                        .sort_by_key(|(_, count)| std::cmp::Reverse(*count));
                    self.settings.reaction_emoji.truncate(36);
                    self.remember_emoji(&emoji);
                }
                egui::Popup::close_id(
                    ctx,
                    crate::ui::conversation::bubble_id(&chat, &message).with("popup"),
                );
                self.reaction_target = None;
                self.reaction_anchor = None;
                self.backend.send(Command::React {
                    chat,
                    message,
                    emoji,
                });
            }
            Action::LeaveGroup { chat, archive } => {
                self.dialog = None;
                let ours: Vec<String> = self.our_ids().into_iter().map(str::to_owned).collect();
                if let Some(known) = self.chat_mut(&chat) {
                    known.read_only = true;
                    known.left = true;
                    known.participants.retain(|id| !ours.contains(id));
                }
                // Archiving and closing the open conversation both wait for the
                // phone: a refused leave rolls the mark back, and a chat that
                // archived and closed itself would not come back. The
                // confirmed update does both.
                self.backend.send(Command::LeaveGroup { chat, archive });
            }
            Action::SetArchived(chat, archived) => {
                if let Some(known) = self.chat_mut(&chat) {
                    known.archived = archived;
                }
                if archived && self.open_chat.as_deref() == Some(chat.as_str()) {
                    self.actions.push(Action::CloseChat);
                }
                self.backend.send(Command::SetArchived(chat, archived));
            }
            // The chat leaves the list once the phone confirmed, through
            // `Event::ChatRemoved`.
            Action::DeleteChat(chat) => self.backend.send(Command::DeleteChat(chat)),
            // The messages go once the phone confirmed, through
            // `Event::ChatCleared`; the chat stays either way.
            Action::ClearChat(chat) => self.backend.send(Command::ClearChat(chat)),
            Action::SetPinned(chat, pinned) => {
                if pinned && self.pinned_count() >= self.pin_limit {
                    self.toast(format!("You can only pin {} chats", self.pin_limit));
                    return;
                }
                if let Some(known) = self.chat_mut(&chat) {
                    known.pinned = pinned;
                    known.pinned_at = if pinned {
                        jiff::Timestamp::now().as_millisecond()
                    } else {
                        0
                    };
                }
                self.backend.send(Command::SetPinned(chat, pinned));
            }
            Action::SetMessagePinned {
                chat,
                message,
                pinned,
                duration,
            } => {
                // WhatsApp keeps three active pins per chat, and the phone
                // replaces an existing one when a fourth arrives. Refuse the
                // fourth here, where the count is already known.
                let now = crate::util::now();
                let active = self.chat_pins.get(&chat).map_or(0, |rows| {
                    rows.iter()
                        .filter(|row| row.expires_at > now && row.id != message)
                        .count()
                });
                if pinned && active >= 3 {
                    self.toast(crate::i18n::gettext(
                        self.locale,
                        "This chat already has three pinned messages",
                    ));
                } else {
                    self.backend.send(Command::SetMessagePinned {
                        chat,
                        message,
                        pinned,
                        duration,
                    });
                }
            }
            Action::SetFavorite(chat, favorite) => {
                if let Some(known) = self.chat_mut(&chat) {
                    known.favorite = favorite;
                    // A new favorite joins the end until the archive numbers it.
                    known.favorite_position = u32::MAX;
                }
                self.backend.send(Command::SetFavorite(chat, favorite));
            }
            Action::ShowDialog(dialog) => {
                if dialog == Dialog::BlockedContacts {
                    self.backend.send(Command::FetchBlocklist);
                }
                self.cancel_contact_dialog_request();
                self.clear_chat_lock_entry();
                if dialog == Dialog::NewChat {
                    self.new_chat_search.clear();
                    self.new_group = None;
                }
                if let Dialog::AddGroupMembers(chat) = &dialog {
                    let Some(existing) = self
                        .chat(chat)
                        .filter(|chat| chat.can_add_members())
                        .map(|chat| chat.participants.clone())
                    else {
                        return;
                    };
                    self.new_chat_search.clear();
                    self.new_group = Some(crate::new_group::Draft::adding(chat.clone(), existing));
                }
                if let Dialog::MemberTag(chat) = &dialog {
                    let existing = {
                        let ours = self.our_ids();
                        let Some(row) =
                            self.chat(chat).filter(|row| row.can_edit_member_tag(&ours))
                        else {
                            return;
                        };
                        row.own_member_tag(&ours).map(str::to_owned)
                    };
                    let keep = self
                        .member_tag_draft
                        .as_ref()
                        .is_some_and(|draft| draft.chat == *chat)
                        && self.member_tag_saving.contains(chat);
                    if !keep {
                        self.member_tag_draft = Some(MemberTagDraft {
                            chat: chat.clone(),
                            text: existing.unwrap_or_default(),
                            error: None,
                        });
                    }
                }
                self.emoji_start = None;
                self.mention_start = None;
                if matches!(&dialog, Dialog::CreatePoll(_)) && !self.poll_creating {
                    self.poll_draft = Default::default();
                }
                if matches!(&dialog, Dialog::SendLocation(_)) {
                    self.location_draft.clear();
                }
                if let Dialog::Forward { chat, messages } = &dialog {
                    self.forward_search.clear();
                    self.forward_recipients.clear();
                    self.forward_reviewing = false;
                    // Until the worker has read the messages' forwarding
                    // scores; it refuses a batch over the real limit anyway.
                    self.forward_limit = crate::model::FORWARD_LIMIT;
                    self.backend.send(Command::ForwardLimit {
                        from_chat: chat.clone(),
                        messages: messages.clone(),
                    });
                }
                if dialog == Dialog::PairWithPhone {
                    self.pair_phone.clear();
                }
                if dialog == Dialog::NewContact {
                    self.new_contact_to_phone = self.account().settings.save_contacts_to_phone;
                    self.new_contact_phone.clear();
                    self.new_contact_name.clear();
                    self.new_contact_last.clear();
                    self.new_contact_pending = false;
                }
                self.contact_edit = None;
                self.group_name_edit = None;
                self.group_description_edit = None;
                self.group_description_edit = None;
                self.dialog = Some(dialog);
            }
            Action::CloseDialog => {
                if self.dialog == Some(Dialog::StickerMaker) {
                    self.stop_sticker_preview_sound();
                }
                if matches!(self.dialog, Some(Dialog::ExportChat { .. }))
                    && self.chat_export.is_some()
                {
                    self.backend.send(Command::CancelChatExport);
                }
                self.cancel_contact_dialog_request();
                self.clear_chat_lock_entry();
                self.dialog = None;
                self.invite = None;
                self.forward_search.clear();
                self.forward_recipients.clear();
                self.forward_reviewing = false;
                self.contact_edit = None;
                self.group_name_edit = None;
                self.group_description_edit = None;
                self.group_description_edit = None;
                // A group on its way still opens once WhatsApp makes it.
                self.new_group = None;
                self.member_tag_draft = None;
                self.refocus_composer(ctx);
            }
            Action::EditContact { id, name } => {
                let first = self.contacts.get(&id).and_then(Contact::first_name);
                self.contact_edit = Some(crate::util::editor_names(&name, first));
            }
            Action::SaveContact { id, first, last } => {
                self.contact_edit = None;
                let (full_name, first_name) = compose_name(&first, &last);
                let Some(full_name) = full_name else {
                    return;
                };
                self.backend.send(Command::SaveContact {
                    id,
                    full_name,
                    first_name,
                    to_phone: self.account().settings.save_contacts_to_phone,
                });
            }
            Action::NewContact {
                phone,
                first,
                last,
                to_phone,
            } => {
                let Some(phone) = crate::util::international_phone(&phone) else {
                    self.toast_error(
                        crate::i18n::gettext(
                            self.locale,
                            "Enter a valid international phone number",
                        )
                        .into_owned(),
                    );
                    return;
                };
                self.new_contact_pending = true;
                self.new_contact_sequence = self.new_contact_sequence.wrapping_add(1);
                let request = self.new_contact_sequence;
                self.new_contact_request = Some(request);
                self.new_contact_dialog_request =
                    matches!(self.dialog, Some(Dialog::NewContact)).then_some(request);
                let (full_name, first_name) = compose_name(&first, &last);
                // The dialog's choice starts the next one.
                if let Some(to_phone) = to_phone
                    && full_name.is_some()
                    && to_phone != self.account().settings.save_contacts_to_phone
                {
                    self.account_mut().settings.save_contacts_to_phone = to_phone;
                    self.account_mut().mark_settings_dirty();
                }
                self.backend.send(Command::NewContact {
                    request,
                    phone,
                    full_name,
                    first_name,
                    to_phone: to_phone.unwrap_or(self.account().settings.save_contacts_to_phone),
                });
            }
            Action::ToggleSidebar => self.sidebar_visible = !self.sidebar_visible,
            Action::SetChatFilter(filter) => {
                if self.locked_folder {
                    self.close_locked_folder();
                    self.search.clear();
                    self.search_hits.clear();
                }
                self.chat_filter = filter;
                self.label_filter = None;
                self.show_archived = false;
                self.unread_kept.clear();
                self.remember_list_filter();
            }
            Action::SetCallFilter(filter) => {
                self.call_filter = filter;
                // Kept for the next start, as the chat list's chip is.
                let key = filter.key();
                if self.account().settings.call_filter != key {
                    self.account_mut().settings.call_filter = key;
                    self.account_mut().mark_settings_dirty();
                }
            }
            Action::JoinGroup => {
                use crate::model::InviteState;
                let ready = self.invite.as_ref().and_then(|invite| match &invite.state {
                    InviteState::Ready(info) => {
                        Some((info.id.clone(), invite.code.clone(), info.clone()))
                    }
                    _ => None,
                });
                if let Some((id, code, info)) = ready {
                    if self.chats.iter().any(|chat| chat.id == id) {
                        self.invite = None;
                        self.dialog = None;
                        self.actions.push(Action::OpenChat(id));
                    } else if let Some(invite) = self.invite.as_mut() {
                        invite.state = InviteState::Joining(info);
                        self.backend.send(Command::JoinInvite(code));
                    }
                }
            }
            Action::MuteAllChannels(mute) => {
                let channels: Vec<ChatId> = self
                    .chats
                    .iter()
                    .filter(|chat| chat.is_channel())
                    .map(|chat| chat.id.clone())
                    .collect();
                for chat in channels {
                    self.actions.push(Action::SetMuted(chat, mute.then_some(0)));
                }
            }
            Action::ShowArchived(show) => {
                if self.locked_folder {
                    self.close_locked_folder();
                    self.search.clear();
                    self.search_hits.clear();
                }
                self.show_archived = show;
                self.unread_kept.clear();
            }
            Action::ToggleStarred => {
                // The rail, the list header's Back and Escape all land here. The
                // sidebar has to be open for the list to be visible.
                self.sidebar_visible = true;
                self.show_starred = !self.show_starred;
                if self.show_starred {
                    self.show_archived = false;
                    // The starred list takes the panel the folder held, and
                    // the folder is a locked one: leave it on the way in.
                    if self.locked_folder {
                        self.close_locked_folder();
                        self.search.clear();
                        self.search_hits.clear();
                    }
                    self.backend.send(Command::LoadStarred);
                }
            }
            Action::SelectLabel(label) => self.select_label(label),
            Action::SetChatLabels { chat, labels } => {
                self.backend.send(Command::SetChatLabels { chat, labels });
            }
            Action::CreateLabel {
                name,
                color_hex,
                synced,
            } => {
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return;
                }
                if let Some(refusal) = self.label_limit_refusal(synced) {
                    self.toast_error(refusal);
                    return;
                }
                if let Some(refusal) = self.label_name_refusal(&name, None) {
                    self.toast_error(refusal);
                    return;
                }
                self.backend.send(Command::CreateLabel {
                    name,
                    color_hex,
                    synced,
                });
                self.label_name.clear();
                self.label_color = crate::archive::DEFAULT_COLOR.to_owned();
            }
            Action::UpdateLabel {
                id,
                name,
                color_hex,
            } => {
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return;
                }
                if let Some(refusal) = self.label_name_refusal(&name, Some(&id)) {
                    self.toast_error(refusal);
                    return;
                }
                self.backend.send(Command::UpdateLabel {
                    id,
                    name,
                    color_hex,
                });
            }
            Action::DeleteLabel(id) => {
                self.backend.send(Command::DeleteLabel(id));
                self.label_editing = None;
            }
            // Reading a chat must not pull its row out from under the pointer.
            // Only the filtered list sends this: search results and
            // notifications open chats without keeping them.
            Action::KeepUnread(id) => {
                if self.chat_filter == ChatFilter::Unread {
                    self.unread_kept.insert(id);
                }
            }
            // Ctrl+K and Ctrl+Shift+F search the chat list everywhere; Ctrl+F
            // searches the open chat when there is one.
            Action::FocusSearch => self.actions.push(Action::FocusChatList),
            Action::FocusChatList => {
                // The list search takes over Escape and Enter from the chat's.
                self.close_chat_search();
                self.sidebar_visible = true;
                self.page = Page::Chats;
                self.focus_composer = false;
                self.focus_search = true;
                self.emoji_start = None;
                self.mention_start = None;
            }
            Action::FocusSettingsSearch => {
                self.page = Page::Settings;
                self.focus_settings_search = true;
            }
            Action::SearchSettings(text) => self.settings_search = text,
            Action::FocusComposer => {
                self.focus_search = false;
                self.focus_composer = true;
            }
            Action::ScrollToBottom => {
                self.scroll_to_bottom = true;
                // Ctrl+End and the return-to-bottom button are explicit: they
                // must win over a message bubble's retained keyboard focus.
                self.scroll_to_bottom_forced = true;
            }
            Action::ScrollPage(scroll) => {
                // Reaching the top releases stick-to-bottom, as the wheel and
                // the edge-scroll drag do; reaching the bottom (paging down or
                // End) lets it take over again, so it is left alone here.
                if matches!(scroll, Scroll::PageUp | Scroll::Top) {
                    self.scroll_to_bottom = false;
                }
                self.scroll_page = Some(scroll);
            }
            Action::ScrollTo(id) => {
                self.scroll_to_bottom = false;
                let Some(chat) = self.open_chat.clone() else {
                    return;
                };
                let load = {
                    let conversation = self.conversations.entry(chat.clone()).or_default();
                    if conversation.message(&id).is_none() && !conversation.loading_older {
                        conversation.messages.first().map(|oldest| {
                            conversation.loading_older = true;
                            (oldest.timestamp, oldest.id.clone())
                        })
                    } else {
                        None
                    }
                };
                if let Some(before) = load {
                    self.backend.send(Command::LoadUntil {
                        chat: chat.clone(),
                        id: id.clone(),
                        before,
                    });
                }
                self.jump_highlight = Some(JumpHighlight::new(chat, id.clone()));
                self.scroll_anchor = Some(id);
            }
            Action::Search(text) => {
                self.search = text;
                self.search_selected = None;
                let query = self.search.trim().to_owned();
                // Editing the search away from the secret code hides the
                // locked folder again, like leaving the phone's home screen.
                if !self.chat_lock_authenticated() && !self.secret_code_matched() {
                    self.close_locked_folder();
                }
                if query.is_empty() || self.locked_folder_open() || self.secret_code_matched() {
                    self.search_hits.clear();
                    self.search_send_at = None;
                } else {
                    // The archive is searched once typing pauses, so letters
                    // typed in quick succession make one scan, not one each.
                    self.search_send_at = Some(Instant::now() + SEARCH_DEBOUNCE);
                    ctx.request_repaint_after(SEARCH_DEBOUNCE);
                }
            }
            Action::OpenChatSearch => self.open_chat_search(),
            Action::OpenInfo(chat) => self.open_info(chat),
            Action::CloseInfo => {
                self.close_info();
                self.refocus_composer(ctx);
            }
            Action::ShowInfo(view) => {
                if let Some(info) = self.info.as_mut() {
                    // The keyboard follows the view: Back after the media row
                    // opened the media view, the row after Back closed it.
                    self.info_focus = match (info.view, view) {
                        (InfoView::Overview, InfoView::Media(_) | InfoView::Permissions) => {
                            Some(InfoFocus::Back)
                        }
                        (InfoView::Media(_), InfoView::Overview) => Some(InfoFocus::MediaRow),
                        _ => None,
                    };
                    info.view = view;
                }
            }
            Action::RetryInfoMedia => self.request_info_media(),
            Action::CloseContactEdit => self.contact_edit = None,
            Action::CloseChatSearch => {
                self.close_chat_search();
                self.refocus_composer(ctx);
            }
            Action::ChatSearch(query) => {
                self.chat_search = query;
                if self.chat_search.trim().is_empty() {
                    self.chat_search_send_at = None;
                    self.request_chat_search();
                } else {
                    self.chat_search_send_at = Some(Instant::now() + SEARCH_DEBOUNCE);
                    ctx.request_repaint_after(SEARCH_DEBOUNCE);
                }
            }
            Action::SetChatSearchDay(day) => {
                self.chat_search_day = day;
                self.chat_search_calendar = false;
                if let Some(day) = day {
                    self.chat_search_month = day;
                }
                self.request_chat_search();
            }
            Action::ShowUpdate => {
                self.show_update = self.update.is_some();
                self.inspect_update();
            }
            Action::CloseUpdate => self.show_update = false,
            Action::CheckForUpdates => self.check_for_updates_now(),
            Action::StartBenchmark => {
                if crate::benchmark::AVAILABLE
                    && !self.benchmark.as_ref().is_some_and(|run| run.running())
                {
                    let ctx = ctx.clone();
                    self.benchmark_share = false;
                    self.benchmark = Some(crate::benchmark::Benchmark::start(move || {
                        ctx.request_repaint();
                    }));
                }
            }
            Action::StopBenchmark => {
                if let Some(run) = &self.benchmark {
                    run.stop();
                }
            }
            Action::SaveBenchmark => {
                if let Some(run) = &self.benchmark {
                    let ctx = ctx.clone();
                    run.save(move || ctx.request_repaint());
                }
            }
            Action::DownloadUpdate => self.download_update(),
            Action::InstallUpdate => {
                if matches!(
                    self.update_download,
                    crate::updates::DownloadState::Ready(_)
                ) {
                    let crate::updates::DownloadState::Ready(prepared) = std::mem::replace(
                        &mut self.update_download,
                        crate::updates::DownloadState::Installing,
                    ) else {
                        unreachable!()
                    };
                    self.backend.send(Command::InstallUpdate {
                        prepared,
                        arguments: self.update_arguments.clone(),
                    });
                }
            }
            Action::SetTheme(choice) => {
                self.settings.set_theme(choice);
                self.settings.custom_theme = None;
                self.settings.custom_theme_cache = None;
                self.mark_settings_dirty();
                self.apply_theme(ctx);
            }
            Action::SetChatTheme(choice) => {
                self.settings.choose_chat_theme(choice);
                self.mark_settings_dirty();
                self.apply_theme(ctx);
            }
            Action::OpenSettingsSection(index) => {
                self.settings_section = index;
                self.settings_search.clear();
                // The preview is on the page being left.
                self.camera_check = None;
            }
            Action::RevealThemeFrom(origin) => self.theme_reveal.arm(origin),
            Action::SetMode(mode) => {
                self.settings.mode = mode;
                self.mark_settings_dirty();
                self.apply_theme(ctx);
            }
            Action::SetAccent(accent) => {
                self.settings.accent = accent;
                // A named accent replaces a colour from the wheel.
                self.settings.custom_accent = None;
                self.mark_settings_dirty();
                self.apply_theme(ctx);
            }
            Action::SetCustomAccent(custom) => {
                self.settings.custom_accent = custom;
                self.mark_settings_dirty();
                // The wheel is dragged: each step lands at once, since a
                // crossfade per frame would only stutter behind the pointer.
                let reveal = std::mem::replace(&mut self.reveal_theme_changes, false);
                self.apply_theme(ctx);
                self.reveal_theme_changes = reveal;
            }
            Action::SetTintWallpaper(on) => {
                self.settings.tint_wallpaper = on;
                self.mark_settings_dirty();
                ctx.request_repaint();
            }
            Action::SetImessageStyle(on) => {
                self.settings.imessage_style = on;
                self.mark_settings_dirty();
                self.apply_theme(ctx);
            }
            Action::SetMotion(preference) => {
                self.settings.motion_preference = preference;
                crate::motion::set_preference(preference);
                self.mark_settings_dirty();
                ctx.request_repaint();
            }
            Action::SetFramelessWindow(choice) => {
                self.settings.frameless_window = choice;
                self.mark_settings_dirty();
                ctx.request_repaint();
            }
            Action::SetFont(choice) => {
                self.settings.font = choice;
                self.mark_settings_dirty();
                crate::theme::set_font(ctx, choice);
                ctx.request_repaint();
            }
            Action::ToastUndo { message, undo } => self.toast_with_undo(message, undo),
            Action::SetSwipe(slot, action) => {
                self.settings.swipes.set(slot, action);
                self.mark_settings_dirty();
            }
            Action::SetInterfaceLanguage(choice) => {
                self.settings.interface_language = choice;
                self.locale = crate::i18n::resolve(choice);
                self.mark_settings_dirty();
            }
            Action::SetCustomTheme(filename) => {
                if let Some(theme) = self.custom_themes.find(&filename) {
                    self.settings.custom_theme_cache = Some(theme.clone());
                    self.settings.custom_theme = Some(filename);
                    self.mark_settings_dirty();
                    self.apply_theme(ctx);
                }
            }
            Action::SetWallpaperColor(color) => {
                if self.palette.dark {
                    self.settings.dark_wallpaper_color = color;
                } else {
                    self.settings.wallpaper_color = color;
                }
                self.mark_settings_dirty();
            }
            Action::SetWallpaperDoodles(show) => {
                self.settings.show_wallpaper = show;
                self.mark_settings_dirty();
            }
            Action::SetDoodleStyle(style) => {
                self.settings.doodle_style = style;
                self.settings.show_wallpaper = true;
                self.mark_settings_dirty();
            }
            Action::SetDoodleColor(color) => {
                self.settings.doodle_color = color;
                self.mark_settings_dirty();
            }
            Action::SetDoodleCustom(place) => {
                self.settings.doodle_custom = Some(place);
                self.mark_settings_dirty();
            }
            Action::SetDoodleIntensity(intensity) => {
                self.settings.doodle_intensity = intensity.clamp(
                    *crate::settings::DOODLE_INTENSITY.start(),
                    *crate::settings::DOODLE_INTENSITY.end(),
                );
                self.mark_settings_dirty();
            }
            Action::SetDoodleDensity(density) => {
                self.settings.doodle_density = density.clamp(
                    *crate::settings::DOODLE_DENSITY.start(),
                    *crate::settings::DOODLE_DENSITY.end(),
                );
                self.mark_settings_dirty();
            }
            Action::SetAppIcon(icon) => {
                self.settings.app_icon = icon;
                self.mark_settings_dirty();
                self.apply_app_icon(ctx);
            }
            Action::PickWallpaperImage => self.backend.send(Command::PickWallpaperImage),
            Action::RemoveWallpaperImage => {
                if self.account_mut().settings.wallpaper_image.take().is_some() {
                    self.account_mut().mark_settings_dirty();
                }
                crate::wallpaper::forget_image(ctx);
                self.backend.send(Command::RemoveWallpaperImage);
            }
            Action::PickChatWallpaper(chat) => self.backend.send(Command::PickChatWallpaper(chat)),
            Action::RemoveChatWallpaper(chat) => {
                if self
                    .account_mut()
                    .settings
                    .chat_wallpapers
                    .remove(&chat)
                    .is_some()
                {
                    self.account_mut().mark_settings_dirty();
                }
                crate::wallpaper::forget_image(ctx);
                self.backend.send(Command::RemoveChatWallpaper(chat));
            }
            Action::ReloadThemes => self.load_custom_themes(),
            Action::OpenThemesFolder => {
                let directory = self.dirs.config.join("themes");
                std::thread::spawn(move || {
                    if std::fs::create_dir_all(&directory).is_ok() {
                        let _ = open::that(directory);
                    }
                });
            }
            Action::SetShortcutHints(show) => {
                self.settings.show_shortcut_hints = show;
                self.mark_settings_dirty();
            }
            Action::DismissChatLockHint => {
                self.settings.chat_lock_hint_dismissed = true;
                self.mark_settings_dirty();
            }
            Action::OpenLockedFolder => {
                if self.locked_folder_open() || self.secret_code_matched() {
                    self.enter_locked_folder();
                } else {
                    self.clear_chat_lock_entry();
                    self.dialog = Some(Dialog::UnlockLockedChats);
                }
            }
            Action::UnlockLockedFolder(code) => {
                if self.settings.verifies_chat_lock_code(code.trim()) {
                    self.enter_locked_folder();
                } else {
                    self.chat_lock_entry.clear();
                    self.chat_lock_error = true;
                }
            }
            Action::CreateChatLockCode(code) => {
                if self.settings.chat_lock_code_hash.is_none() && !code.trim().is_empty() {
                    self.settings.set_chat_lock_code(Some(code.trim()));
                    self.mark_settings_dirty();
                    self.enter_locked_folder();
                }
            }
            Action::CloseLockedFolder => {
                self.close_locked_folder();
                self.search.clear();
                self.search_hits.clear();
            }
            Action::SetChatLockCode(code) => {
                self.settings.set_chat_lock_code(code.as_deref());
                let saved = if self.settings.chat_lock_code_hash.is_some() {
                    "Locked chats code saved"
                } else {
                    "Locked chats code removed"
                };
                self.toast(crate::i18n::gettext(self.locale, saved).into_owned());
                self.close_locked_folder();
                self.search.clear();
                self.search_hits.clear();
                self.mark_settings_dirty();
            }
            Action::SettingsChanged => {
                self.mark_settings_dirty();
                self.drop_disabled_experiments();
                self.send_scheduled_setting();
            }
            Action::SetAccountPrivacy { kind, choice } => {
                // The value lives on the phone: nothing is written without a
                // connection and a snapshot to write against.
                if self.is_connected()
                    && self.account_privacy.editable()
                    && self.account_privacy.begin_set(kind, choice)
                {
                    self.backend
                        .send(Command::SetAccountPrivacy { kind, choice });
                }
            }
            Action::SetNotificationSound { mention, sound } => {
                if mention {
                    self.settings.mention_sound = sound;
                } else {
                    self.settings.message_sound = sound;
                }
                self.mark_settings_dirty();
            }
            Action::PickNotificationSound { mention } => {
                self.backend
                    .send(Command::PickNotificationSound { mention });
            }
            Action::PreviewSound(sound) => crate::notify::play_sound(sound),
            Action::PickDownloadFolder => self.backend.send(Command::PickDownloadFolder),
            Action::SetProfile { name, about } => {
                self.backend.send(Command::SetProfile { name, about });
            }
            Action::PickProfilePicture => self.backend.send(Command::PickProfilePicture),
            Action::KeepPhotoCrop => {
                if let Some(crop) = self.photo_crop.take() {
                    let new_group_gone = crop.target == crate::photo_crop::PhotoFor::NewGroup
                        && self.new_group.is_none();
                    if !new_group_gone {
                        self.backend.send(Command::SetCroppedPhoto {
                            crop: crop.crop(),
                            target: crop.target,
                            path: crop.path,
                        });
                    }
                }
            }
            Action::CancelPhotoCrop => self.photo_crop = None,
            Action::EditGroupName(name) => self.group_name_edit = Some(name),
            Action::CloseGroupName => self.group_name_edit = None,
            Action::EditGroupDescription(text) => self.group_description_edit = Some(text),
            Action::CloseGroupDescription => self.group_description_edit = None,
            Action::SetGroupDescription { chat, description } => {
                self.group_description_edit = None;
                self.backend
                    .send(Command::SetGroupDescription { chat, description });
            }
            Action::SetGroupName { chat, name } => {
                self.group_name_edit = None;
                self.group_description_edit = None;
                self.group_description_edit = None;
                self.backend.send(Command::SetGroupName { chat, name });
            }
            Action::StartNewGroup => {
                self.new_chat_search.clear();
                self.new_group = Some(Default::default());
            }
            Action::ToggleNewGroupMember(id) => {
                let Some(draft) = self.new_group.as_mut() else {
                    return;
                };
                let adding = !draft.picked(&id);
                if draft.toggle(&id) == crate::new_group::Step::Leave {
                    self.new_group = None;
                } else if adding {
                    // Ready for the next name, as on the phone.
                    self.new_chat_search.clear();
                }
            }
            Action::NewGroupNext => {
                if let Some(draft) = self.new_group.as_mut() {
                    draft.advance();
                }
            }
            Action::NewGroupBack => {
                let adding = self
                    .new_group
                    .as_ref()
                    .is_some_and(|draft| draft.adding.is_some());
                if self
                    .new_group
                    .as_mut()
                    .is_some_and(|draft| draft.back() == crate::new_group::Step::Leave)
                {
                    self.new_group = None;
                    // Add members has no plain list to step back to.
                    if adding {
                        self.actions.push(Action::CloseDialog);
                    }
                }
            }
            Action::PickNewGroupPicture => {
                if self.new_group.is_some() {
                    self.backend.send(Command::PickNewGroupPicture);
                }
            }
            Action::RemoveNewGroupPicture => {
                if let Some(draft) = self.new_group.as_mut() {
                    draft.picture = None;
                }
            }
            Action::CreateGroup => self.create_group(),
            Action::FetchInviteLink(chat) => {
                let asked = self.info_invite.as_ref().is_some_and(|(shown, state)| {
                    shown == &chat && !matches!(state, crate::group_admin::LinkState::Failed(_))
                });
                if !asked && self.chat(&chat).is_some_and(Chat::can_share_invite_link) {
                    self.info_invite = Some((chat.clone(), crate::group_admin::LinkState::Loading));
                    self.backend
                        .send(Command::GroupInviteLink { chat, reset: false });
                }
            }
            Action::CopyInviteLink(chat) => {
                if let Some((_, crate::group_admin::LinkState::Known(link))) = self
                    .info_invite
                    .as_ref()
                    .filter(|(shown, _)| shown == &chat)
                {
                    ctx.copy_text(link.as_str().to_owned());
                    let said = crate::i18n::gettext(self.locale, "Invite link copied");
                    self.toast(said.into_owned());
                }
            }
            Action::ResetInviteLink(chat) => {
                if self.dialog == Some(Dialog::ConfirmResetInviteLink(chat.clone())) {
                    self.dialog = None;
                }
                if self.chat(&chat).is_some_and(Chat::can_manage_group) {
                    self.info_invite = Some((chat.clone(), crate::group_admin::LinkState::Loading));
                    self.backend
                        .send(Command::GroupInviteLink { chat, reset: true });
                }
            }
            Action::AddGroupMembers => {
                let Some(draft) = self.new_group.as_mut().filter(|draft| draft.can_add()) else {
                    return;
                };
                let Some(chat) = draft.adding.clone() else {
                    return;
                };
                draft.creating = true;
                let members = draft.members.clone();
                let share_history = draft.share_history;
                self.backend.send(Command::AddGroupMembers {
                    chat,
                    members,
                    share_history,
                });
            }
            Action::SetGroupPermission {
                chat,
                permission,
                members,
            } => {
                if self.chat(&chat).is_some_and(Chat::can_manage_group) {
                    self.backend.send(Command::SetGroupPermission {
                        chat,
                        permission,
                        members,
                    });
                }
            }
            Action::ChangeGroupMember {
                chat,
                member,
                change,
            } => {
                if matches!(&self.dialog, Some(Dialog::ConfirmRemoveMember { .. })) {
                    self.dialog = None;
                }
                let allowed = match change {
                    crate::group_admin::MemberChange::ShareHistory => Chat::can_share_history,
                    _ => Chat::can_manage_group,
                };
                if self.chat(&chat).is_some_and(allowed) {
                    self.backend.send(Command::ChangeGroupMember {
                        chat,
                        member,
                        change,
                    });
                }
            }
            Action::SetMemberTag { chat, tag } => {
                let eligible = {
                    let ours = self.our_ids();
                    self.chat(&chat)
                        .is_some_and(|row| row.can_edit_member_tag(&ours))
                };
                if !eligible || self.member_tag_saving.contains(&chat) {
                    return;
                }
                let normalized = match tag {
                    None => None,
                    Some(raw) => match crate::group_admin::validate_member_tag(&raw) {
                        Ok(valid) => valid,
                        Err(error) => {
                            let message = error.message(self.locale);
                            if let Some(draft) = self
                                .member_tag_draft
                                .as_mut()
                                .filter(|draft| draft.chat == chat)
                            {
                                draft.error = Some(message);
                            } else {
                                self.toast_error(message);
                            }
                            return;
                        }
                    },
                };
                if let Some(draft) = self
                    .member_tag_draft
                    .as_mut()
                    .filter(|draft| draft.chat == chat)
                {
                    draft.error = None;
                }
                self.member_tag_saving.insert(chat.clone());
                self.backend.send(Command::SetMemberTag {
                    chat,
                    tag: normalized,
                });
            }
            Action::PickGroupPicture(chat) => self.backend.send(Command::PickGroupPicture(chat)),
            Action::RemoveGroupPicture(chat) => {
                self.backend
                    .send(Command::SetGroupPicture { chat, jpeg: None });
            }
            Action::SetChatSound { chat, sound } => {
                if let Some(known) = self.chat_mut(&chat) {
                    known.notification_sound = sound.clone();
                }
                self.backend.send(Command::SetChatSound { chat, sound });
            }
            Action::PickChatSound(chat) => self.backend.send(Command::PickChatSound(chat)),
            Action::SetChatVoiceSpeed { chat, speed } => self.set_chat_voice_speed(chat, speed),
            Action::SetDownloadFolder(folder) => {
                self.settings.download_folder = folder.clone();
                self.mark_settings_dirty();
                for account in &self.accounts {
                    account
                        .backend
                        .send(Command::SetDownloadFolder(folder.clone()));
                }
            }
            Action::SetCacheAge(age) => {
                self.settings.cache_age = age;
                self.mark_settings_dirty();
                self.last_cache_prune = None;
            }
            Action::SetCacheLimit(limit) => {
                self.settings.cache_limit = limit;
                self.mark_settings_dirty();
                self.last_cache_prune = None;
            }
            Action::SetMicrophone(device) => {
                self.settings.microphone = device;
                self.mark_settings_dirty();
                self.send_call_input();
                // A check in progress moves to the new microphone.
                if self.mic_check.is_some() {
                    self.start_mic_check();
                }
            }
            Action::RefreshMicrophones => self.refresh_microphones(),
            Action::SetCamera(device) => {
                self.settings.camera = device;
                self.mark_settings_dirty();
                self.send_call_input();
                // A look in progress moves to the new camera.
                if self.camera_check.is_some() {
                    self.start_camera_check();
                }
            }
            Action::RefreshCameras => self.refresh_cameras(),
            Action::CheckCamera(on) => {
                if on {
                    self.start_camera_check();
                } else {
                    self.camera_check = None;
                }
            }
            Action::CheckMicrophone(on) => {
                if on {
                    self.start_mic_check();
                } else {
                    self.mic_check = None;
                }
            }
            Action::SetPushToTalk(on) => {
                self.settings.push_to_talk = on;
                self.mark_settings_dirty();
                self.send_call_input();
            }
            Action::SetPushToTalkKey(name) => {
                self.settings.push_to_talk_key = name;
                self.mark_settings_dirty();
            }
            Action::SetKeepChatsArchived(keep) => {
                self.settings.keep_chats_archived = keep;
                self.mark_settings_dirty();
                for account in &self.accounts {
                    account.backend.send(Command::SetKeepChatsArchived(keep));
                }
            }
            Action::SetProxy(value) => {
                let value = value.trim().to_owned();
                if value == self.settings.proxy_url() {
                    return;
                }
                if !value.is_empty()
                    && let Err(error) = crate::proxy::Proxy::parse(&value)
                {
                    self.toast_error(error);
                    return;
                }
                // The sign-in goes to the OS keyring; settings.json keeps
                // the address.
                self.settings.set_proxy(&value, &self.proxy_keyring);
                self.mark_settings_dirty();
                crate::proxy::configure(&value);
                for account in &self.accounts {
                    account.backend.send(Command::SetProxy(value.clone()));
                }
            }
            Action::SetStartWithSystem(enabled) => {
                let waker = self.waker.clone();
                self.login_item.set(enabled, move || waker.wake());
            }
            Action::ZoomBy(delta) => {
                self.settings.zoom = (self.settings.zoom + delta).clamp(0.6, 2.0);
                self.zoom_applied = false;
                self.mark_settings_dirty();
            }
            Action::ResetZoom => {
                self.settings.zoom = 1.0;
                self.zoom_applied = false;
                self.mark_settings_dirty();
            }
            Action::PairWithPhone(phone) => {
                let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
                if digits.len() < 7 {
                    self.toast_error(
                        "Enter the phone number with its country code, using digits only",
                    );
                } else {
                    self.backend.send(Command::PairWithPhone(digits));
                }
            }
            Action::Unlink => {
                self.dialog = None;
                self.backend.send(Command::Unlink);
            }
            Action::LockApp => self.lock_app(),
            Action::UnlockApp => {
                if let Some(stored) = self.settings.app_lock_hash.clone() {
                    let waker = self.waker.clone();
                    self.app_lock.try_unlock(&stored, move || waker.wake());
                }
            }
            Action::ForgotAppPassword(open) => {
                use crate::app_lock::Forgetting;
                if self.app_lock.forgetting != Forgetting::Unlinking {
                    self.app_lock.forgetting = if open {
                        Forgetting::Confirming
                    } else {
                        Forgetting::No
                    };
                }
            }
            Action::UnlinkLockedApp => {
                // The lock lifts only once WhatsApp has unlinked and the
                // chats are gone (`LinkStatus::LoggedOut`), never before.
                // Every number linked here goes: the lock guards them all.
                if self.app_lock.is_locked() {
                    self.app_lock.forgetting = crate::app_lock::Forgetting::Unlinking;
                    for account in &self.accounts {
                        account.backend.send(Command::Unlink);
                    }
                }
            }
            Action::AppLockForm(mode) => {
                use crate::app_lock::{Form, FormMode};
                // Setting a password must not replace one without it, and
                // changing or removing one needs one to exist.
                let fits = |mode: FormMode| {
                    (mode == FormMode::Set) == self.settings.app_lock_hash.is_none()
                };
                if !self.app_lock.checking() {
                    self.app_lock.form = mode.filter(|mode| fits(*mode)).map(Form::new);
                }
            }
            Action::SubmitAppLockForm => {
                use crate::app_lock::FormMode;
                let stored = self.settings.app_lock_hash.clone();
                let fits = self
                    .app_lock
                    .form
                    .as_ref()
                    .is_some_and(|form| (form.mode == FormMode::Set) == stored.is_none());
                if fits {
                    let waker = self.waker.clone();
                    self.app_lock
                        .submit_form(stored.as_deref(), move || waker.wake());
                } else {
                    self.app_lock.form = None;
                }
            }
            Action::SetAutoLock(after) => {
                self.settings.app_lock_after = after;
                self.app_lock.note_input();
                self.mark_settings_dirty();
            }
            Action::Reconnect => self.backend.send(Command::Reconnect),
            Action::StartOverArchive => {
                self.dialog = None;
                self.backend.send(Command::StartOverArchive);
            }
            Action::Quit => {
                if self.hides_to_tray() && !self.window_hidden {
                    self.hide_intent = true;
                } else {
                    self.quit_requested = true;
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Action::QuitCompletely => {
                self.quit_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Action::ShowWindow => {
                if self.window_hidden {
                    // The headless loop in `main` will create the window.
                    self.wants_show = true;
                } else if self.wayland && self.raise_on_compositor() {
                    // The compositor (niri) focused the existing window and
                    // switched to its workspace, so nothing is reopened.
                } else if self.wayland {
                    // Wayland drops a programmatic focus or unminimize
                    // request, so a minimized or covered window cannot come
                    // forward that way. Close it and let the shell open a
                    // fresh one at once: the compositor raises a new toplevel,
                    // and a notification click lands on a visible window.
                    self.reopen = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    // Focus alone leaves a minimized window where it is on
                    // Windows, so restore it first.
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            }
            Action::HideWindow => {
                if self.tray_shown() {
                    self.hide_intent = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            // Route through the configured window-close behavior.
            Action::CloseWindow => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Action::SwitchAccount(id) => self.switch_account(&id),
            Action::AddAccount => self.add_account(),
            Action::CancelAddAccount => {
                // Back to the account the window showed before; leaving an
                // unlinked new account removes it.
                if self.adding_account
                    && let Some(back) = self.account_before_adding.clone().or_else(|| {
                        self.accounts
                            .iter()
                            .find(|account| account.id != self.account().id)
                            .map(|account| account.id.clone())
                    })
                {
                    self.switch_account(&back);
                }
            }
            Action::RemoveAccount(id) => self.remove_account(id),
            Action::ClearMediaCache(id) => {
                if let Some(account) = self.accounts.iter_mut().find(|known| known.id == id) {
                    account.storage_token += 1;
                    account.storage_clearing = true;
                    let token = account.storage_token;
                    account.backend.send(Command::ClearMediaCache { token });
                }
            }
        }
    }

    /// What a screen reader hears for a toast. One raised by an account that
    /// is not on screen shows over another account's chats, so it is said
    /// with its account's name first: "Studio: History loaded".
    fn toast_said(&self, message: &str) -> String {
        if !self.events_hidden {
            return message.to_owned();
        }
        let account = self.account().display_label(self.locale);
        // Translators: an announcement from an account that is not on screen:
        // the account's name, then what it announced.
        let template = crate::i18n::gettext(self.locale, "{}: {}");
        let mut parts = template.splitn(3, "{}");
        format!(
            "{}{}{}{}{}",
            parts.next().unwrap_or_default(),
            account,
            parts.next().unwrap_or_default(),
            message,
            parts.next().unwrap_or_default(),
        )
    }

    /// Sends the group the New chat dialog put together to WhatsApp.
    fn create_group(&mut self) {
        let Some(draft) = self.new_group.as_mut() else {
            return;
        };
        if draft.stage != crate::new_group::Stage::Naming || draft.creating {
            return;
        }
        if let Some(problem) = draft.problem() {
            let said = problem.message(self.locale);
            self.toast_error(said);
            return;
        }
        draft.creating = true;
        let subject = draft.subject().to_owned();
        let members = draft.members.clone();
        let picture = draft.picture.clone();
        self.new_group_sequence = self.new_group_sequence.wrapping_add(1);
        let request = self.new_group_sequence;
        self.new_group_request = Some(request);
        self.backend.send(Command::CreateGroup {
            request,
            subject,
            members,
            picture,
        });
    }

    /// WhatsApp answered `CreateGroup`: the new group opens, or the dialog
    /// says why not and stays for another try. An answer the window no
    /// longer waits for opens nothing; its group is filed all the same.
    fn group_created(
        &mut self,
        request: u64,
        result: Result<crate::new_group::Created, crate::new_group::CreateFailure>,
        live: bool,
    ) {
        if self.new_group_request != Some(request) {
            return;
        }
        self.new_group_request = None;
        match result {
            Ok(created) => {
                self.new_group = None;
                if !live {
                    return;
                }
                if self.dialog == Some(Dialog::NewChat) {
                    self.dialog = None;
                }
                self.actions.push(Action::OpenChat(created.chat));
                if !created.unadded.is_empty() {
                    let names: Vec<String> = created
                        .unadded
                        .iter()
                        .map(|id| self.display_name(id))
                        .collect();
                    let said = crate::new_group::unadded_message(self.locale, &names);
                    self.toast(said);
                }
            }
            Err(failure) => {
                if let Some(draft) = self.new_group.as_mut() {
                    draft.creating = false;
                }
                if live {
                    let said = failure.message(self.locale);
                    self.toast_error(said);
                }
            }
        }
    }

    /// WhatsApp answered for a group's invite link: the panel's row shows
    /// it, and a reset says so.
    fn group_invite_link(
        &mut self,
        chat: ChatId,
        reset: bool,
        result: Result<crate::group_admin::InviteLink, crate::group_admin::Failure>,
        live: bool,
    ) {
        use crate::group_admin::LinkState;
        // The panel is the window's: another account's answer is not for it.
        if !live
            || self
                .info_invite
                .as_ref()
                .is_none_or(|(shown, _)| shown != &chat)
        {
            return;
        }
        match result {
            Ok(link) => {
                self.info_invite = Some((chat, LinkState::Known(link)));
                if reset {
                    let said = crate::i18n::gettext(
                        self.locale,
                        "The old link no longer works. Here is a new one.",
                    );
                    self.toast(said.into_owned());
                }
            }
            Err(failure) => {
                self.info_invite = Some((chat, LinkState::Failed(failure)));
                if reset {
                    let said = failure.message(self.locale);
                    self.toast_error(said);
                }
            }
        }
    }

    /// WhatsApp answered Add members: the dialog closes, and the toasts say
    /// who joined and who could not be added, by name.
    fn group_members_added(
        &mut self,
        chat: ChatId,
        result: Result<crate::group_admin::Added, crate::group_admin::Failure>,
        live: bool,
    ) {
        let waiting = self
            .new_group
            .as_ref()
            .is_some_and(|draft| draft.adding.as_deref() == Some(chat.as_str()));
        match result {
            Ok(added) => {
                if waiting {
                    self.new_group = None;
                    if self.dialog == Some(Dialog::AddGroupMembers(chat.clone())) {
                        self.dialog = None;
                    }
                }
                if !live {
                    return;
                }
                if !added.added.is_empty() {
                    let count = added.added.len();
                    let said = crate::i18n::ngettext(
                        self.locale,
                        "{count} person added to the group",
                        "{count} people added to the group",
                        count as u32,
                    )
                    .replace("{count}", &count.to_string());
                    self.toast(said);
                }
                let refused: Vec<(String, crate::group_admin::Refusal)> = added
                    .refused
                    .iter()
                    .map(|(id, why)| (self.display_name(id), *why))
                    .collect();
                for said in crate::group_admin::refused_messages(self.locale, &refused) {
                    self.toast(said);
                }
                if let Some(history) = added.history {
                    self.toast_history_share(history);
                }
            }
            Err(failure) => {
                if waiting && let Some(draft) = self.new_group.as_mut() {
                    draft.creating = false;
                }
                if live {
                    let said = failure.message(self.locale);
                    self.toast_error(said);
                }
            }
        }
    }

    /// What became of sharing a group's recent messages.
    fn toast_history_share(&mut self, history: crate::group_admin::HistoryShare) {
        let said = history.message(self.locale);
        if history.failed() {
            self.toast_error(said);
        } else {
            self.toast(said);
        }
    }

    pub fn toast(&mut self, message: impl Into<String>) {
        self.toast_with_undo(message.into(), Vec::new());
    }

    /// An info toast whose Undo button applies `undo`, when there is any.
    pub fn toast_with_undo(&mut self, message: String, undo: Vec<Action>) {
        let said = self.toast_said(&message);
        self.announcer.say(crate::announcer::Category::Toast, said);
        self.toasts.push(Toast {
            message,
            kind: ToastKind::Info,
            created: Instant::now(),
            undo,
            offer: None,
        });
        while self
            .toasts
            .iter()
            .filter(|toast| toast.kind == ToastKind::Info)
            .count()
            > 4
        {
            if let Some(oldest) = self
                .toasts
                .iter()
                .position(|toast| toast.kind == ToastKind::Info)
            {
                self.toasts.remove(oldest);
            }
        }
    }

    pub fn toast_error(&mut self, message: impl Into<String>) {
        self.toast_error_offering(message, None);
    }

    /// An error toast with a button that offers a way on. A system's error
    /// code is for the log: the toast says what happened in plain words.
    pub fn toast_error_offering(
        &mut self,
        message: impl Into<String>,
        offer: Option<(&'static str, Action)>,
    ) {
        let full = message.into();
        let message = crate::util::without_error_codes(&full);
        if message != full {
            log::warn!("an operation failed: {full}");
        } else {
            log::warn!("an operation failed; details are shown in the window");
        }
        let said = self.toast_said(&message);
        self.announcer.say(crate::announcer::Category::Error, said);
        // Errors stay until dismissed: a repeat moves to the end instead of
        // stacking, and only the newest few are kept.
        self.toasts
            .retain(|toast| toast.kind != ToastKind::Error || toast.message != message);
        while self
            .toasts
            .iter()
            .filter(|toast| toast.kind == ToastKind::Error)
            .count()
            >= MAX_ERROR_TOASTS
        {
            let oldest = self
                .toasts
                .iter()
                .position(|toast| toast.kind == ToastKind::Error)
                .expect("counted above");
            self.toasts.remove(oldest);
        }
        self.toasts.push(Toast {
            message,
            kind: ToastKind::Error,
            created: Instant::now(),
            undo: Vec::new(),
            offer,
        });
    }

    /// Starts the quote a starred row asked for, once the message it points at
    /// is in the open chat. The composer drops a quote whose message has not
    /// loaded, so waiting for it here keeps Reply working from the list.
    fn settle_pending_reply(&mut self) {
        let Some((chat, id)) = self.reply_when_loaded.clone() else {
            return;
        };
        let loaded = self.open_chat.as_deref() == Some(chat.as_str())
            && self
                .conversations
                .get(&chat)
                .is_some_and(|conversation| conversation.message(&id).is_some());
        if !loaded {
            return;
        }
        self.reply_when_loaded = None;
        self.reply_to = Some(id.into());
        self.focus_composer = true;
    }

    /// Asks the worker for the starred list again, for the one on screen. A
    /// message that changed in the archive is a stale row otherwise.
    fn reload_lists(&mut self) {
        if self.show_starred {
            self.backend.send(Command::LoadStarred);
        }
    }

    /// Drops the star of a message that no longer exists. A message deleted
    /// here, and one revoked for everyone, keep no star: the mark would stay
    /// in the conversation and the open list would hold a row with nothing
    /// left to unstar.
    fn forget_star(&mut self, chat: &str, id: &str) {
        if let Some(ids) = self.stars.get_mut(chat) {
            ids.remove(id);
        }
        self.reload_lists();
    }

    /// Chats pinned to the top, counted the way WhatsApp limits them.
    fn pinned_count(&self) -> usize {
        self.chats
            .iter()
            .filter(|chat| chat.pinned && !chat.archived)
            .count()
    }

    /// Tells the backend whether the person is looking at the app, so the
    /// phone keeps its notifications while they are not.
    fn report_presence(&mut self) {
        let looking =
            self.window_focused && !self.window_hidden && !self.power.conditions().display_off;
        let active = self.active;
        for (index, account) in self.accounts.iter_mut().enumerate() {
            let online = looking && index == active;
            if account.reported_online != Some(online) {
                account.reported_online = Some(online);
                account.backend.send(Command::SetOnline(online));
            }
        }
    }

    /// Processes app state shared by windowed and headless modes.
    pub fn background_frame(&mut self, ctx: &egui::Context) {
        // Events are drained before frame_ui observes focus. Losing focus in
        // this frame must take effect before an incoming chat update can read it.
        if self.window_hidden || ctx.input(|input| input.viewport().focused) == Some(false) {
            self.window_focused = false;
        }
        self.window_unseen = !self.window_hidden
            && ctx.input(|input| {
                let viewport = input.viewport();
                viewport.occluded == Some(true) || viewport.minimized == Some(true)
            });
        self.tick_app_lock(ctx);
        self.tick_login_item();
        // Nobody reads behind the lock screen: messages stay unread, the
        // phone keeps notifying, and notifications here say nothing.
        if self.app_lock.is_locked() {
            self.window_focused = false;
        }
        self.report_presence();
        self.handle_power();
        self.handle_tray();
        #[cfg(target_os = "macos")]
        self.actions.extend(crate::macos::drain(self.window_hidden));
        self.handle_control_commands();
        self.poll_custom_themes();
        let wallpaper = self.wallpaper_path().map(std::path::Path::to_path_buf);
        self.wallpaper_image.sync(wallpaper.as_deref(), &self.waker);
        self.handle_notification_opens();
        self.handle_events();
        self.release_held_reminders();
        self.poll_call_access();
        for uri in std::mem::take(&mut self.stale_images) {
            crate::image_cache::forget(ctx, &uri);
        }
        for path in std::mem::take(&mut self.removed_avatars) {
            crate::avatars::forget(ctx, &path);
        }
        for path in std::mem::take(&mut self.stale_avatars) {
            crate::avatars::refresh(ctx, &path);
        }
        self.tick(ctx);
        self.tick_audio(ctx);
        self.tick_video(ctx);
        self.tick_voice_input();
        self.apply_actions(ctx);
        self.release_viewer_picture();
        self.sync_push_to_talk();
        self.sync_prefetch();
        self.hold_media();
        self.follow_receipts();
        self.sync_badge();
        self.request_attention(ctx);
        self.log_memory(ctx, false);
        self.follow_font_atlas(ctx);
    }

    /// Rebuilds the font atlas once the zoom or the display's scale has held
    /// for `ATLAS_SETTLE`, and once the window has been unfocused for
    /// `ATLAS_IDLE`: epaint never forgets a glyph it drew, so the old scale's
    /// glyphs would stay in the atlas, on the CPU and on the GPU. The wait ends
    /// in a repaint request, never a timer, and the rebuild of an unfocused
    /// window runs then, not as a hitch when the reader comes back.
    fn follow_font_atlas(&mut self, ctx: &egui::Context) {
        if self.window_hidden {
            // The window's context, and its atlas, went with it.
            self.atlas_watch = AtlasWatch::default();
            return;
        }
        // Without a device nothing is drawn, so the atlas gathers nothing,
        // and a rebuild would only upload it again when the device is back.
        #[cfg(target_os = "macos")]
        if self.gpu_idle.state() != crate::gpu_idle::State::Active {
            return;
        }
        let now = Instant::now();
        let scale = (
            ctx.zoom_factor(),
            ctx.native_pixels_per_point().unwrap_or(1.0),
        );
        let focused = self.window_focused;
        let watch = &mut self.atlas_watch;
        match watch.scale {
            Some(seen) if seen == scale => {}
            Some(_) => {
                watch.scale = Some(scale);
                watch.changed = Some(now);
            }
            None => watch.scale = Some(scale),
        }
        let mut rebuild = false;
        if let Some(changed) = watch.changed {
            let left = ATLAS_SETTLE.saturating_sub(now.saturating_duration_since(changed));
            if left.is_zero() {
                watch.changed = None;
                rebuild = true;
            } else {
                ctx.request_repaint_after(left);
            }
        }
        if focused {
            watch.away = None;
            watch.rebuilt_away = false;
        } else if !watch.rebuilt_away {
            let since = *watch.away.get_or_insert(now);
            let left = ATLAS_IDLE.saturating_sub(now.saturating_duration_since(since));
            if left.is_zero() {
                watch.rebuilt_away = true;
                rebuild = true;
            } else {
                ctx.request_repaint_after(left);
            }
        }
        if rebuild {
            crate::theme::rebuild_font_atlas(ctx);
        }
    }

    /// Whether the window's passes paint: always, except on macOS while its
    /// graphics device is away (see [`crate::gpu_idle`]).
    #[cfg(target_os = "macos")]
    fn gpu_paints(&self) -> bool {
        self.gpu_idle.state() == crate::gpu_idle::State::Active
    }

    #[cfg(not(target_os = "macos"))]
    fn gpu_paints(&self) -> bool {
        true
    }

    /// Takes eframe's graphics device state at the start of a window pass,
    /// before [`Self::background_frame`]. Call it from the shell's `logic`.
    #[cfg(target_os = "macos")]
    pub fn observe_gpu(&mut self, state: crate::gpu_idle::State) {
        self.gpu_idle.observe(state, Instant::now());
    }

    /// Whether something on screen moves, plays, or is under way, so the
    /// window must keep drawing at full resolution: a call (placed, ringing
    /// or up), a recording or the microphone check, a voice message, video
    /// or motion photo playing, the image preview or a picture or sticker
    /// editor, uploads or button replies being sent, a theme change being
    /// revealed, the app lock checking a password, or chat bubbles and the
    /// pop-out, which draw with the same device.
    #[cfg(target_os = "macos")]
    fn gpu_busy(&self) -> bool {
        self.call.is_some()
            || self.recording.is_some()
            || self.mic_check.is_some()
            || self.camera_check.is_some()
            || self.player.is_playing()
            || self.video.is_active()
            || self.motion_playing.is_some()
            || self.image_preview.is_some()
            || self.pdf_viewer.is_some()
            || self.markdown_viewer.is_some()
            || !self.doc_windows.is_empty()
            || self.sticker_view.is_some()
            || self.picture_edit.is_some()
            || self.sticker_draft.is_some()
            || self.accounts.iter().any(|account| {
                !account.uploads.is_empty() || !account.interactive_sending.is_empty()
            })
            || self.theme_reveal.active()
            || self.theme_transition.active()
            || self.app_lock.checking()
            || (self.settings.chat_bubbles && !self.bubbles.is_empty())
            || self.pop_out.is_some()
    }

    /// What the shell asks eframe for after this pass's logic: the device
    /// goes once nothing of the window is on screen — minimized or covered —
    /// it has been unfocused for `ATLAS_IDLE` (the font atlas's rebuild runs
    /// in the same pass) with nothing busy; a visible window keeps its
    /// device, since the last frame before a release is drawn at half
    /// resolution. It comes back for what `handle_events` noted, or a change
    /// of the app lock.
    /// The pictures and animations a minimized window lets go are let go in
    /// the first pass without the device, not before: the last frame keeps
    /// them, and eframe does not keep a copy of what is freed while it is
    /// away. Waits end in a repaint request, never a timer.
    #[cfg(target_os = "macos")]
    pub fn gpu_change(&mut self, ctx: &egui::Context) -> Option<crate::gpu_idle::Change> {
        use crate::gpu_idle::{Change, State};
        let now = Instant::now();
        let locked = self.app_lock.is_locked();
        if self.gpu_idle.state() == State::Active {
            let busy = self.gpu_busy();
            let left = self.gpu_idle.release_after(
                now,
                self.atlas_watch.away,
                self.window_unseen,
                ATLAS_IDLE,
                busy,
            )?;
            if !left.is_zero() {
                ctx.request_repaint_after(left);
                return None;
            }
            self.gpu_idle.released(locked);
            return Some(Change::Release);
        }
        if self.gpu_idle.take_gone() {
            crate::image_cache::release(ctx);
            crate::avatars::release(ctx);
            crate::animation::release(ctx);
        }
        self.gpu_idle.note_lock(locked, now);
        // `background_frame` set `window_unseen` this pass: a minimized or
        // covered window gets its device back from eframe once it is shown.
        let (change, wait) = self.gpu_idle.wake(now, !self.window_unseen);
        if let Some(wait) = wait {
            ctx.request_repaint_after(wait);
        }
        change
    }

    /// One line a minute when `ZAPFAST_MEMORY_LOG` is `1`.
    ///
    /// `interface` is the call from [`Self::frame_ui`], after the image sweep,
    /// and that is the line a window frame writes. The call from
    /// [`Self::background_frame`] writes only when no interface frame will
    /// follow (the window is hidden, minimized, or not up yet), or when a
    /// sample was held for an interface frame that never ran. Checking the
    /// variable is a single load after the first frame, and a minute with no
    /// frame logs nothing: this never asks for a repaint.
    fn log_memory(&self, ctx: &egui::Context, interface: bool) {
        if !crate::memory::enabled() {
            return;
        }
        let write = if interface {
            crate::memory::interface_due()
        } else {
            let follows = !self.window_hidden
                && !self.hide_intent
                && ctx.input(|input| input.viewport().minimized) != Some(true)
                && self.gpu_paints();
            crate::memory::background_due(follows)
        };
        if !write {
            return;
        }
        #[cfg(target_os = "macos")]
        let gpu = Some(self.gpu_idle.describe(Instant::now()));
        #[cfg(not(target_os = "macos"))]
        let gpu = None;
        crate::memory::sample(
            ctx,
            gpu,
            self.accounts
                .iter()
                .map(|account| crate::memory::AccountCounts {
                    id: account.id.as_str(),
                    conversations: account.conversations.len(),
                    messages: account
                        .conversations
                        .values()
                        .map(|conversation| conversation.messages.len())
                        .sum(),
                }),
        );
    }

    /// Answers the system's sleep and wake. Every account reconnects its link
    /// after a wake (Linux and Windows report it; macOS does not yet, so
    /// there the worker's link watch notices the sleep on its own). Settings
    /// waiting for their debounced save are saved before the machine sleeps
    /// or the session ends.
    fn handle_power(&mut self) {
        let mut nudge = false;
        for event in self.power.events() {
            match event {
                fastframe_power::Event::Suspending(ack)
                | fastframe_power::Event::EndingSession(ack) => {
                    self.save_state();
                    // Within the time the system waits for the app.
                    self.files.flush(Duration::from_millis(1500));
                    ack.done();
                }
                fastframe_power::Event::Resumed => {
                    #[cfg(windows)]
                    crate::backdrop::invalidate();
                    nudge = true;
                }
            }
        }
        // Windows often fires Resumed before Wi-Fi/Ethernet comes back. When
        // connectivity returns (false -> true), nudge every account again so
        // it does not sit in slow reconnect backoff.
        let online = self.power.conditions().online;
        if !self.network_online && online {
            nudge = true;
        }
        self.network_online = online;
        if nudge {
            for account in &self.accounts {
                account.backend.send(Command::Resumed);
            }
        }
    }

    /// Highlights the taskbar entry for a message that notified while the
    /// window is open behind others, as KDE Plasma's task manager shows for
    /// chat apps. The desktop clears it once the window is focused. Linux
    /// only: elsewhere it would bounce the Dock or flash the taskbar. Asks the
    /// viewport too, since `window_focused` stays false behind the app lock
    /// even while the lock screen has the focus.
    fn request_attention(&mut self, ctx: &egui::Context) {
        let skip = fastframe_desktop::is_gnome()
            || hyprland(
                std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some(),
                std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref(),
            );
        self.request_attention_on(ctx, skip);
    }

    /// [`Self::request_attention`] on a desktop that marks no taskbar entry
    /// for the request (`skip`) or one that does. GNOME shows its own "is
    /// ready" notice instead (#466), and Hyprland focuses the window when
    /// `misc:focus_on_activate` is on (#530).
    fn request_attention_on(&mut self, ctx: &egui::Context, skip: bool) {
        if std::mem::take(&mut self.wants_attention)
            && cfg!(target_os = "linux")
            && !skip
            && !self.window_hidden
            && !self.window_focused
            && ctx.input(|input| input.viewport().focused) != Some(true)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
    }

    /// Collects a finished read or change of the login item.
    fn tick_login_item(&mut self) {
        let Some(outcome) = self.login_item.poll() else {
            return;
        };
        match outcome.state {
            Ok(state) => {
                self.start_with_system = crate::autostart::switch(state);
                if outcome.changed && matches!(state, fastframe_autostart::State::NeedsApproval(_))
                {
                    self.toast("Allow Zeus in System Settings, under Login Items.");
                }
            }
            Err(error) => {
                if outcome.changed {
                    self.toast_error(format!("Could not change the login item: {error}"));
                }
            }
        }
    }

    /// Collects a finished password check, and locks once ZapFast has gone
    /// unused for the chosen time. Inactivity counts while the window is
    /// hidden too: only input in the window restarts it.
    fn tick_app_lock(&mut self, ctx: &egui::Context) {
        if let Some(outcome) = self.app_lock.poll() {
            self.app_lock_outcome(outcome);
        }
        if self.settings.app_lock_hash.is_none() {
            // Nothing to unlock with; never leave the window stuck.
            if self.app_lock.is_locked() {
                self.app_lock.release();
            }
            return;
        }
        if self.app_lock.is_locked() {
            return;
        }
        // Recording a voice message is using ZapFast, keys or not.
        if self.recording.is_some() {
            self.app_lock.note_input();
        }
        let left = self
            .app_lock
            .idle_left(self.settings.app_lock_after.duration());
        if left.is_zero() {
            self.lock_app();
        } else {
            ctx.request_repaint_after(left);
        }
    }

    /// Hides everything behind the lock screen. What was open stays open
    /// for after the unlock, except what plays, records, or shows beyond the
    /// window: media stops, a recording is discarded, the locked-chats folder
    /// closes, and notifications already on the desktop are withdrawn.
    pub fn lock_app(&mut self) {
        if self.settings.app_lock_hash.is_none() || self.app_lock.is_locked() {
            return;
        }
        self.app_lock.lock();
        // Nothing private stays readable in the tree behind the lock screen.
        self.announcer.forget_private();
        self.window_focused = false;
        self.flush_open_draft();
        self.recording = None;
        self.player.stop();
        self.video.stop();
        self.voice_chat = None;
        self.voice_wanted = None;
        self.video_wanted = None;
        self.dropping = false;
        self.notifications.clear_all();
        self.clear_chat_lock_entry();
        if self.dialog == Some(Dialog::UnlockLockedChats) {
            self.dialog = None;
        }
        if self.locked_folder || self.secret_code_matched() {
            self.close_locked_folder();
            self.search.clear();
            self.search_hits.clear();
        }
        self.copy_rows
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }

    /// Queues what a request held by the app lock asked for, in its own
    /// account: a notification's, or `here` for a link. The switch is queued
    /// too, so each request lands in its account after the ones before it.
    fn replay_deferred(&mut self, request: crate::app_lock::Deferred, here: &AccountId) {
        use crate::app_lock::Deferred;
        let account = match &request {
            Deferred::Message(target) => target.account.clone(),
            Deferred::Chat(_) | Deferred::Invite(_) => here.clone(),
        };
        self.actions.push(Action::SwitchAccount(account));
        match request {
            Deferred::Message(target) => {
                // A call's notification has no message: switching to its
                // account is all it asked for.
                if let Some(message) = target.message {
                    self.actions
                        .push(scheduled::notification_open(target.chat, message));
                }
            }
            Deferred::Chat(request) => {
                self.actions.push(Action::ShowWindow);
                self.actions.push(Action::StartChat {
                    dismiss_dialog: true,
                    name: request.display_name(),
                    id: request.chat.clone(),
                });
                if let Some(text) = request.text {
                    self.actions.push(Action::PrefillComposer {
                        chat: request.chat,
                        text,
                    });
                }
            }
            Deferred::Invite(code) => {
                self.actions
                    .push(Action::OpenUrl(format!("https://chat.whatsapp.com/{code}")));
            }
        }
    }

    /// Applies what the password thread worked out.
    fn app_lock_outcome(&mut self, outcome: crate::app_lock::Outcome) {
        use crate::app_lock::{FormError, Outcome};
        match outcome {
            Outcome::Unlock(matched) => {
                if !self.app_lock.is_locked() {
                    return;
                }
                self.app_lock.unlocked(matched);
                if matched {
                    // In the order they were asked for, so the last one is
                    // what the reader finds on screen. Nothing switches
                    // accounts while locked, so a link was meant for the
                    // account on screen now.
                    let here = self.account().id.clone();
                    for request in std::mem::take(&mut self.app_lock.deferred) {
                        self.replay_deferred(request, &here);
                    }
                }
            }
            Outcome::WrongCurrent => {
                if let Some(form) = &mut self.app_lock.form {
                    form.busy = false;
                    form.error = Some(FormError::WrongCurrent);
                }
            }
            Outcome::Set(verifier) => {
                if self.app_lock.form.take().is_none() {
                    return;
                }
                self.settings.app_lock_hash = Some(verifier);
                self.app_lock.note_input();
                self.save_settings();
                self.toast(crate::i18n::gettext(self.locale, "App lock password saved"));
            }
            Outcome::TurnOff => {
                if self.app_lock.form.take().is_none() {
                    return;
                }
                self.settings.app_lock_hash = None;
                self.save_settings();
                self.toast(crate::i18n::gettext(self.locale, "App lock turned off"));
            }
        }
    }

    /// Forgets the app lock password and lifts the lock: after unlinking,
    /// when nothing is left behind it.
    fn forget_app_lock(&mut self) {
        self.app_lock.form = None;
        self.app_lock.deferred.clear();
        self.app_lock.release();
        if self.settings.app_lock_hash.take().is_some() {
            self.save_settings();
        }
    }

    /// Mirrors the unread chat count onto the taskbar icon, where the desktop
    /// reads it, leaving out accounts with desktop notifications off. The badge ignores repeats, so calling this each frame is cheap.
    fn sync_badge(&mut self) {
        let count = self.icon_badge_count();
        if let Some(badge) = &mut self.badge {
            badge.set(count);
        }
    }

    /// The unread chat count for the Windows taskbar overlay, which the window
    /// applies itself; `None` in demo and test runs.
    #[cfg(target_os = "windows")]
    pub fn taskbar_badge_count(&self) -> Option<u32> {
        self.badge.as_ref()?.count()
    }

    /// Pauses other apps' music while recording or playing audio, as the
    /// settings allow, and resumes it once neither needs quiet.
    fn hold_media(&mut self) {
        let wanted = self.pauses_media && self.wants_quiet();
        if wanted != self.media_hold.is_some() {
            self.media_hold = wanted.then(crate::media_pause::hold);
        }
    }

    /// Whether recording or playback needs other apps' media paused now. A
    /// run of voice messages keeps it paused while the next clip downloads, so
    /// music does not resume and pause again between clips, but only for a
    /// while.
    fn wants_quiet(&self) -> bool {
        let fetching_next = self
            .voice_wanted
            .as_ref()
            .is_some_and(|(_, _, since)| since.elapsed() < VOICE_FETCH_HOLD);
        self.settings.pause_other_media
            && (self.recording.is_some()
                || self.call_live()
                || self.player.is_playing()
                || fetching_next
                || self.video.is_active() && !self.video.muted())
    }

    /// Keeps the backend following receipts for exactly the group message
    /// whose "Message info" is open. A direct message's times are on its row.
    fn follow_receipts(&mut self) {
        let wanted = match &self.dialog {
            Some(Dialog::MessageInfo { chat, message })
                if crate::model::ChatKind::from_id(chat) == crate::model::ChatKind::Group =>
            {
                Some((chat.clone(), message.clone()))
            }
            _ => None,
        };
        if wanted == self.receipts_watch {
            return;
        }
        self.message_receipts = None;
        self.receipts_watch = wanted.clone();
        self.backend.send(Command::WatchReceipts(wanted));
    }

    /// Polls audio state and schedules repaints while it changes.
    fn tick_audio(&mut self, ctx: &egui::Context) {
        if let Err(error) = self.player.poll() {
            self.sticker_preview_sound = None;
            self.toast_error(error);
        }
        if let Some(finished) = self.player.take_finished() {
            if finished == STICKER_PREVIEW_KEY {
                self.loop_sticker_preview_sound();
            } else {
                self.continue_voice(&finished);
            }
        }
        if let Some(error) = self.recording.as_ref().and_then(Recorder::failure) {
            self.recording = None;
            self.recording_failed(&error);
        }
        // The playback bar, the recording light and the waveform only show
        // progress, so they step while a screen reader is attached.
        let stepped = crate::motion::screen_reader_attached(ctx);
        if let Some(recorder) = &self.recording {
            recorder.set_stepped(stepped);
        }
        if self.player.is_playing() || self.recording.is_some() {
            self.waker.wake_after(if stepped {
                crate::motion::STEP
            } else {
                Duration::from_millis(40)
            });
        }
        // Let the media hold lapse on time if the next clip never lands.
        if let Some((_, _, since)) = &self.voice_wanted {
            let left = VOICE_FETCH_HOLD.saturating_sub(since.elapsed());
            if !left.is_zero() {
                self.waker.wake_after(left);
            }
        }
    }

    /// Lets go of the full-size picture the viewer showed once it shows
    /// another or closes, however it closed. Its texture counts toward the
    /// image cache's budget but its decoded pixels do not, so left to the
    /// sweep a few 12-megapixel photos held hundreds of megabytes after the
    /// viewer closed. Bubbles draw their own fitted copies, so nothing
    /// reloads.
    fn release_viewer_picture(&mut self) {
        let shown = self
            .image_preview
            .as_ref()
            .and_then(|preview| preview.path())
            .map(std::path::Path::to_path_buf);
        if shown != self.viewer_picture
            && let Some(old) = std::mem::replace(&mut self.viewer_picture, shown)
        {
            self.stale_images.push(crate::util::image_uri(&old));
        }
    }

    /// Shows the playing video's frames, stops it once its chat is left, and
    /// hands a video it cannot decode to the system player.
    fn tick_video(&mut self, ctx: &egui::Context) {
        if self.video.message().is_some() && self.video_chat != self.open_chat {
            self.video.stop();
        }
        // The viewer shows the open chat's media, and leaves with it.
        if self
            .image_preview
            .as_ref()
            .is_some_and(|preview| self.open_chat.as_deref() != Some(preview.chat()))
        {
            self.image_preview = None;
            self.viewer_media.clear();
            self.viewer_media_chat = None;
            self.viewer_media_state.clear();
        }
        // Larger frames while the viewer shows the clip, the bubble's size
        // otherwise. Only a clip on the viewer plays while it is open.
        self.video.set_expanded(self.image_preview.is_some());
        if let Some(crate::video::Notice::Unsupported(path)) = self.video.poll(ctx) {
            self.toast(crate::i18n::gettext(
                self.locale,
                "This video opens in your system player",
            ));
            self.actions.push(Action::OpenFile(path));
        }
    }

    /// Plays or pauses a video in its message. A video message, the round
    /// kind, sends its played receipt like a voice message.
    fn play_video(&mut self, message: String, path: PathBuf) {
        let Some(chat) = self.open_chat.clone() else {
            return;
        };
        // One sound at a time; a video also ends a run of voice messages.
        self.player.stop();
        self.voice_chat = None;
        self.voice_wanted = None;
        let starting = self.video.message() != Some(message.as_str());
        self.video.toggle(&message, &path);
        self.video_chat = Some(chat.clone());
        let note = self
            .conversations
            .get(&chat)
            .and_then(|conversation| conversation.message(&message))
            .is_some_and(|row| matches!(row.content, Content::Video { note: true, .. }));
        if starting && note {
            self.tell_played(message);
        }
    }

    /// Opens a downloaded document: a PDF in the app's own viewer, which
    /// reads it in the background and says so if it cannot, and anything
    /// else (or a file that will not read) in its default app.
    fn view_document(
        &mut self,
        path: PathBuf,
        title: String,
        mime: &str,
        chat: ChatId,
        message: String,
        ctx: &egui::Context,
    ) {
        if let Some(tab) = self.document_tab_of(&path) {
            self.show_document_tab(tab);
            return;
        }
        // Word, Excel and PowerPoint files read in the Markdown reader.
        if let Some(kind) = documents::office_kind(&path, &title, mime) {
            self.view_markdown(path, title, Some(kind), chat, message, ctx);
            return;
        }
        if path.is_file()
            && (crate::markdown::is_markdown(&title, mime)
                || crate::markdown::is_markdown(&path.to_string_lossy(), ""))
        {
            self.view_markdown(path, title, None, chat, message, ctx);
            return;
        }
        if !(path.is_file() && crate::pdf::sniff(&path)) {
            self.actions.push(Action::OpenFile(path));
            return;
        }
        let title = if title.trim().is_empty() {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            title
        };
        match crate::pdf::Viewer::open(path.clone(), title, chat, message, ctx) {
            Ok(mut viewer) => {
                if let Some(&(offset, zoom)) = self.pdf_places.get(&path) {
                    viewer.zoom = zoom;
                    viewer.restore = Some(offset);
                }
                if let Some(query) = self.demo_pdf_search.take() {
                    viewer.search.query = query;
                    viewer.search.open = true;
                }
                if let Some(selection) = self.demo_pdf_selection.take() {
                    viewer.select(selection);
                }
                self.pdf_viewer = Some(viewer);
                self.pdf_retired = None;
                self.dialog = None;
                self.picker = None;
                // As with the media viewer: a focused composer would take
                // Enter until the modal has been shown once.
                ctx.memory_mut(|memory| {
                    if let Some(focused) = memory.focused() {
                        memory.surrender_focus(focused);
                    }
                });
            }
            Err(error) => {
                log::warn!("could not read a document: {error}");
                self.actions.push(Action::OpenFile(path));
            }
        }
    }

    /// Opens the full-window viewer on `preview`, and asks for the album
    /// around it, so stepping through the chat's photos and clips works from
    /// the first frame.
    fn open_viewer(&mut self, preview: PreviewState, ctx: &egui::Context) {
        // The viewer takes the screen: a clip playing in the chat behind it
        // would keep its sound over whatever opens here.
        if self.video.message() != Some(preview.message()) {
            self.video.stop();
        }
        self.viewer_media.clear();
        self.viewer_media_state.clear();
        self.viewer_media_chat = Some(preview.chat().to_owned());
        self.backend.send(Command::LoadChatMedia {
            chat: preview.chat().to_owned(),
            around: Some(preview.message().to_owned()),
        });
        self.image_preview = Some(preview);
        self.dialog = None;
        self.picker = None;
        // egui drops the focus of widgets behind a modal only from the frame
        // after it first shows; until then a focused composer would still
        // take Enter and send the draft.
        ctx.memory_mut(|memory| {
            if let Some(focused) = memory.focused() {
                memory.surrender_focus(focused);
            }
        });
    }

    /// Plays a video, or a motion photo's clip, across the window: in the
    /// viewer, which opens on it unless it is already showing that message.
    fn expand_video(&mut self, message: String, path: PathBuf, ctx: &egui::Context) {
        let Some(chat) = self.open_chat.clone() else {
            return;
        };
        // A motion photo's clip plays over its photo, which stays the item.
        let photo = self
            .conversations
            .get(&chat)
            .and_then(|conversation| conversation.message(&message))
            .and_then(|row| match &row.content {
                Content::Image {
                    media,
                    motion: Some(motion),
                    ..
                } if motion.path.as_deref() == Some(path.as_path()) => media.path.clone(),
                _ => None,
            });
        let showing = self
            .image_preview
            .as_ref()
            .is_some_and(|preview| preview.chat() == chat && preview.message() == message);
        if !showing {
            let preview = match &photo {
                Some(photo) => PreviewState::new(Some(photo.clone()), chat, message.clone()),
                None => PreviewState::new_clip(path.clone(), chat, message.clone()),
            };
            self.open_viewer(preview, ctx);
        }
        if photo.is_some()
            && let Some(preview) = &mut self.image_preview
        {
            preview.play_motion(path.clone());
        }
        self.video.set_expanded(true);
        if self.video.message() != Some(message.as_str())
            || self.video.path() != Some(path.as_path())
        {
            self.play_video(message, path);
        }
        if self.video.message().is_some() {
            self.video.resume();
        }
    }

    /// Plays or pauses audio and sends the first played receipt when needed.
    fn play_voice(&mut self, message: String, path: PathBuf) {
        self.video.stop();
        self.voice_wanted = None;
        self.voice_chat = self.open_chat.clone();
        self.voice_clip_chat = self.open_chat.clone();
        self.sync_voice_speed();
        if let Err(error) = self.player.toggle(&message, &path) {
            self.toast_error(error);
            return;
        }
        self.tell_played(message);
    }

    /// Gives `chat` its own voice message speed, or `None` to follow
    /// Settings.
    fn set_chat_voice_speed(&mut self, chat: ChatId, speed: Option<f32>) {
        let speed = speed.map(crate::audio::supported_speed);
        if let Some(known) = self.chat_mut(&chat) {
            known.voice_speed = speed;
        }
        self.sync_voice_speed();
        self.backend
            .send(Command::SetChatVoiceSpeed { chat, speed });
    }

    /// Plays the clip in the player at the speed of its own chat, which may
    /// not be the one on screen.
    fn sync_voice_speed(&mut self) {
        let chat = self.voice_clip_chat.clone().or(self.open_chat.clone());
        self.player.set_speed(self.voice_speed_in(chat.as_deref()));
    }

    fn tell_played(&mut self, message: String) {
        let Some(chat) = self.open_chat.clone() else {
            return;
        };
        if self.played_told.contains(&message) {
            return;
        }
        let Some(row) = self
            .conversations
            .get(&chat)
            .and_then(|conversation| conversation.message(&message))
        else {
            return;
        };
        if row.from_me {
            return;
        }
        let sender = row.sender.clone();
        self.played_told.insert(message.clone());
        self.backend.send(Command::MarkPlayed {
            chat,
            message,
            sender,
            receipts: true,
        });
    }

    /// Starts the next unheard voice message after one plays to its end, as
    /// the phone does. Only a clip that finished in the chat the reader is
    /// still in carries on. A clip that is not downloaded yet is fetched first
    /// and plays when it lands.
    fn continue_voice(&mut self, finished: &str) {
        let Some(chat) = self.open_chat.clone() else {
            return;
        };
        if self.voice_chat.as_ref() != Some(&chat) {
            return;
        }
        let Some(next) = self.next_voice_after(&chat, finished) else {
            return;
        };
        match self
            .conversations
            .get(&chat)
            .and_then(|conversation| conversation.message(&next))
            .and_then(|message| message.content.media())
            .and_then(|media| media.path.clone())
        {
            Some(path) => self.actions.push(Action::PlayVoice {
                message: next,
                path,
            }),
            None => {
                self.voice_wanted = Some((chat.clone(), next.clone(), Instant::now()));
                self.actions.push(Action::Download {
                    manual: false,
                    card: None,
                    chat,
                    message: next,
                });
            }
        }
    }

    /// The next voice message after `finished` that the reader has not heard
    /// yet. As on the phone, the run goes through consecutive voice messages:
    /// the reader's own and those already played here are passed over, and
    /// anything else, an audio file included, ends it.
    fn next_voice_after(&self, chat: &str, finished: &str) -> Option<String> {
        let conversation = self.conversations.get(chat)?;
        let position = conversation
            .messages
            .iter()
            .position(|message| message.id == finished)?;
        let voice_note = |message: &Message| {
            matches!(
                message.content,
                Content::Audio {
                    voice_note: true,
                    ..
                }
            )
        };
        if !voice_note(&conversation.messages[position]) {
            return None;
        }
        conversation.messages[position + 1..]
            .iter()
            .take_while(|message| voice_note(message))
            .find(|message| !message.from_me && !self.played_told.contains(&message.id))
            .map(|message| message.id.clone())
    }

    /// Stops and sends a recording unless it is under one second. With no
    /// recorder running, sends the open chat's refused voice message again;
    /// it quotes whatever the reply banner shows now, so a reply the worker
    /// refused for its missing original is only sent unquoted after the
    /// user cancels the reply.
    fn send_recording(&mut self) {
        let Some(recorder) = self.recording.take() else {
            if let Some(chat) = self.open_chat.clone()
                && self
                    .unsent_voice
                    .as_ref()
                    .is_some_and(|(unsent, _)| *unsent == chat)
            {
                if self
                    .reply_to
                    .as_ref()
                    .is_some_and(|target| !self.reply_source_visible(target, &chat))
                {
                    self.send_refused(
                        chat,
                        self.reply_to.clone(),
                        Unsent::Text(String::new()),
                        Refusal::QuoteUnavailable,
                    );
                    return;
                }
                let Some((_, samples)) = self.unsent_voice.take() else {
                    return;
                };
                let quoting = self.reply_to.take();
                let quoted = quoting.clone();
                self.backend.send(Command::SendVoice {
                    chat,
                    samples,
                    quoting,
                });
                self.follow_outgoing(quoted.as_ref());
            }
            return;
        };
        let Some(chat) = self.open_chat.clone() else {
            return;
        };
        match recorder.finish() {
            Ok(samples) if samples.len() < crate::voice::RATE as usize / 2 => {}
            Ok(samples) => {
                if self
                    .reply_to
                    .as_ref()
                    .is_some_and(|target| !self.reply_source_visible(target, &chat))
                {
                    self.send_refused(
                        chat,
                        self.reply_to.clone(),
                        Unsent::Voice(samples),
                        Refusal::QuoteUnavailable,
                    );
                    return;
                }
                let quoting = self.reply_to.take();
                let quoted = quoting.clone();
                self.backend.send(Command::SendVoice {
                    chat,
                    samples,
                    quoting,
                });
                self.follow_outgoing(quoted.as_ref());
            }
            Err(error) => self.recording_failed(&error),
        }
    }

    fn recording_failed(&mut self, error: &str) {
        // Microphone errors name only the device and its stream, never what
        // was said, so the log keeps them for bug reports (#382).
        log::warn!("recording failed: {error}");
        self.toast_error(format!("Could not record: {error}"));
    }

    pub fn frame_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        crate::motion::set_speed(self.settings.motion.factor());
        self.settle_pending_reply();
        self.copy_rows
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        *self
            .selection_view
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        self.apply_theme(ctx);
        if ctx.input(|input| input.events.iter().any(is_user_input)) {
            self.app_lock.note_input();
        }
        let locked = self.app_lock.is_locked();
        // Behind the lock screen nobody is reading; unlocking counts as
        // coming back to the window.
        let focused = ctx.input(|input| input.viewport().focused.unwrap_or(true)) && !locked;
        let regained_focus = focused && !self.window_focused;
        // Mark messages received while hidden as read on window return.
        if regained_focus
            && self.chat_view()
            && let Some(open) = self.open_chat.clone()
            && self.chat(&open).is_some_and(|chat| chat.unread > 0)
        {
            self.mark_read(&open);
        }
        if regained_focus {
            self.refocus_composer(ctx);
        }
        self.window_focused = focused;
        self.report_presence();
        if locked {
            // Files dropped or pasted on the lock screen go nowhere.
            self.dropping = false;
        } else {
            self.scrolling.apply(ctx);
            self.route_scroll(ctx);
            // The rows beneath must not follow the fingers.
            let covered = self.panes_covered(ctx);
            crate::ui::swipe::update(ctx, covered);
            Self::paste_shift_insert(ctx);
            self.take_drops_and_pastes(ctx);
        }
        crate::ui::show(self, ui);
        self.apply_actions(ctx);
        self.sync_chat_export_permission();
        // After the view and its actions, so a change this frame starts the
        // pause from now. Nobody types behind the lock screen.
        if !self.app_lock.is_locked()
            && let Some(wait) = self.watch_link_preview(ctx.input(|input| input.time))
        {
            ctx.request_repaint_after(wait);
        }
        // The key went down or up this frame: the call hears it now, not on
        // the next event.
        self.sync_push_to_talk();
        // Menus and dialogs that closed this frame leave as they came.
        crate::ui::closing::paint(ctx);
        // The old colours, if a change is being revealed, go over everything.
        self.theme_transition.paint(ctx);
        self.theme_reveal.paint(ctx);
        // Release the image caches of everything that scrolled away.
        crate::image_cache::sweep(ctx);
        crate::avatars::sweep(ctx);
        // And, once idle, the frosts' render targets, after this frame paints.
        crate::ui::glass::release_when_idle(ctx, crate::image_cache::idle_left(ctx));
        // Likewise the decoded frames of stickers and GIFs nothing draws now.
        crate::animation::sweep(ctx);
        self.log_memory(ctx, true);
        // Only fading info toasts animate. Errors wait for the reader.
        if self
            .toasts
            .iter()
            .any(|toast| toast.kind == ToastKind::Info)
        {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }

    fn format_composer(
        &mut self,
        ctx: &egui::Context,
        format: crate::model::ComposerFormat,
        start: usize,
        end: usize,
    ) {
        if self.open_chat.is_none()
            || self.current_chat().is_some_and(|chat| !chat.can_send())
            || start >= end
            || end > self.composer.chars().count()
        {
            return;
        }
        let spans = composer_format_spans(&self.composer, start, end, format);
        let (Some(first), Some(last)) = (spans.first(), spans.last()) else {
            return;
        };
        let marker = format.marker();
        let selected = (
            first.0 + marker.len(),
            last.1 + marker.len() * (2 * spans.len() - 1),
        );
        let byte = |at| {
            self.composer
                .char_indices()
                .nth(at)
                .map_or(self.composer.len(), |(byte, _)| byte)
        };
        let bytes: Vec<(usize, usize)> = spans
            .iter()
            .map(|&(from, to)| (byte(from), byte(to)))
            .collect();
        let id = egui::Id::new("composer-text");
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        let original = egui::text::CCursorRange::two(
            egui::text::CCursor::new(start),
            egui::text::CCursor::new(end),
        );
        let mut undo = state.undoer();
        undo.add_undo(&(original, self.composer.clone()));
        // From the end, so each insertion leaves the offsets before it valid.
        for &(from, to) in bytes.iter().rev() {
            self.composer.insert_str(to, marker);
            self.composer.insert_str(from, marker);
        }
        let range = egui::text::CCursorRange::two(
            egui::text::CCursor::new(selected.0),
            egui::text::CCursor::new(selected.1),
        );
        // Feeding the edited state clears redos left by an earlier Undo.
        undo.feed_state(
            ctx.input(|input| input.time),
            &(range, self.composer.clone()),
        );
        state.set_undoer(undo);
        state.cursor.set_char_range(Some(range));
        egui::TextEdit::store_state(ctx, id, state);
        ctx.memory_mut(|memory| memory.request_focus(id));
        self.emoji_start = None;
        self.mention_start = None;
        self.focus_composer = true;
    }

    /// Puts `with` in place of the composer's characters `chars`, if they
    /// still read `word`, as one step Undo takes back, with the caret after
    /// it.
    fn replace_composer_word(
        &mut self,
        ctx: &egui::Context,
        chars: std::ops::Range<usize>,
        word: &str,
        with: &str,
    ) {
        let byte = |text: &str, at: usize| {
            text.char_indices()
                .nth(at)
                .map_or(text.len(), |(byte, _)| byte)
        };
        let bytes = byte(&self.composer, chars.start)..byte(&self.composer, chars.end);
        if self.composer.get(bytes.clone()) != Some(word) {
            return;
        }
        let id = egui::Id::new("composer-text");
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        let before = state
            .cursor
            .char_range()
            .unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(chars.end)));
        let mut undo = state.undoer();
        undo.add_undo(&(before, self.composer.clone()));
        self.composer.replace_range(bytes, with);
        let caret = egui::text::CCursorRange::one(egui::text::CCursor::new(
            chars.start + with.chars().count(),
        ));
        undo.feed_state(
            ctx.input(|input| input.time),
            &(caret, self.composer.clone()),
        );
        state.set_undoer(undo);
        state.cursor.set_char_range(Some(caret));
        egui::TextEdit::store_state(ctx, id, state);
        ctx.memory_mut(|memory| memory.request_focus(id));
        self.focus_composer = true;
    }

    /// Inserts text at the composer cursor or end.
    fn insert_in_composer(&mut self, ctx: &egui::Context, text: &str) {
        let id = egui::Id::new("composer-text");
        let at = egui::TextEdit::load_state(ctx, id)
            .and_then(|state| state.cursor.char_range())
            .map(|range| range.primary.index.0)
            .unwrap_or_else(|| self.composer.chars().count());
        let at = at.min(self.composer.chars().count());
        let byte = self
            .composer
            .char_indices()
            .nth(at)
            .map_or(self.composer.len(), |(byte, _)| byte);
        self.composer.insert_str(byte, text);
        self.set_composer_cursor(ctx, at + text.chars().count());
    }

    fn invalidate_composer_undo(&mut self) {
        self.composer_undo_epoch = self.composer_undo_epoch.wrapping_add(1);
    }

    /// Keep the fixed editor id for focus/cursor handling, but discard undo
    /// snapshots before keyboard input reaches a different composer owner.
    pub(crate) fn prepare_composer_undo(&self, ctx: &egui::Context) {
        let id = egui::Id::new("composer-text");
        let owner_id = id.with("undo-owner");
        let owner = (
            self.account().id.clone(),
            self.open_chat.clone(),
            self.editing.clone(),
            self.composer_undo_epoch,
        );
        let previous = ctx.data(|data| {
            data.get_temp::<(AccountId, Option<ChatId>, Option<String>, u64)>(owner_id)
        });
        if previous.as_ref() != Some(&owner) {
            if let Some(mut state) = egui::TextEdit::load_state(ctx, id) {
                state.clear_undoer();
                egui::TextEdit::store_state(ctx, id, state);
            }
            ctx.data_mut(|data| data.insert_temp(owner_id, owner));
        }
    }

    /// Ends the edit the composer holds, if any, and puts back the draft it
    /// set aside: its text, mentions, attachments and reply. Returns the id
    /// of the message that was being edited.
    fn end_edit(&mut self) -> Option<String> {
        let id = self.editing.take()?;
        let stash = self.edit_stash.take().unwrap_or_default();
        self.composer = stash.text;
        self.composer_mentions = stash.mentions;
        // Anything attached while editing stays, after what was set aside.
        let mut pending = stash.attachments.pending;
        pending.append(&mut self.pending);
        self.pending = pending;
        self.pending_view_once |= stash.attachments.view_once;
        self.reply_to = stash.attachments.quoting;
        self.emoji_start = None;
        self.mention_start = None;
        self.composer_caret_end = !self.composer.is_empty();
        Some(id)
    }

    fn set_composer_cursor(&self, ctx: &egui::Context, at: usize) {
        let id = egui::Id::new("composer-text");
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(at),
            )));
        egui::TextEdit::store_state(ctx, id, state);
    }

    /// While the picture editor is open, an emoji or sticker picked in the
    /// picker is laid on the picture and the picker closes; a GIF cannot be,
    /// and is dropped. Anything else is handed back to be applied.
    fn pick_for_picture(&mut self, action: Action) -> Option<Action> {
        let Some(edit) = self.picture_edit.as_mut() else {
            return Some(action);
        };
        match action {
            Action::InsertEmoji(emoji) => {
                edit.lay_sticker(crate::model::StickerArt::Emoji(emoji.clone()));
                self.remember_emoji(&emoji);
                self.picker = None;
                None
            }
            Action::SendSticker(path) => {
                edit.lay_sticker(crate::model::StickerArt::File(path));
                self.picker = None;
                None
            }
            Action::SendGif(_) => None,
            other => Some(other),
        }
    }

    fn remember_emoji(&mut self, emoji: &str) {
        self.settings.recent_emoji.retain(|known| known != emoji);
        self.settings.recent_emoji.insert(0, emoji.to_owned());
        self.settings.recent_emoji.truncate(36);
        self.mark_settings_dirty();
    }

    /// Pastes the clipboard's text on Shift+Insert, as Linux applications do.
    ///
    /// egui-winit turns only Ctrl/Cmd+V into a `Paste` event, but on Wayland
    /// espanso pastes clipboard-based expansions (non-ASCII text, long
    /// replacements) with Shift+Insert, so without this their trigger is
    /// deleted and nothing appears.
    fn paste_shift_insert(ctx: &egui::Context) {
        if !ctx.text_edit_focused() {
            return;
        }
        let is_shift_insert = |event: &egui::Event| {
            matches!(
                event,
                egui::Event::Key {
                    key: egui::Key::Insert,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.shift && !modifiers.command && !modifiers.alt
            )
        };
        if !ctx.input(|input| input.events.iter().any(&is_shift_insert)) {
            return;
        }
        // Tests inject fixtures and must never read the system clipboard.
        let text = if cfg!(test) {
            ctx.data_mut(|data| data.remove_temp::<String>(egui::Id::new("fixture-clipboard-text")))
        } else {
            clipboard_text()
        };
        let text = text.filter(|text| !text.is_empty());
        // Replacing the key event where it is keeps the paste's place in the
        // frame's event order, ahead of anything typed after it.
        ctx.input_mut(|input| {
            input.events.retain_mut(|event| {
                if !is_shift_insert(event) {
                    return true;
                }
                match &text {
                    Some(text) => {
                        *event = egui::Event::Paste(text.clone());
                        true
                    }
                    None => false,
                }
            });
        });
    }

    /// Handles dropped files and pasted images for the open chat.
    fn take_drops_and_pastes(&mut self, ctx: &egui::Context) {
        let (dropped, hovering) = ctx.input(|input| {
            let dropped: Vec<PathBuf> = input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect();
            let hovering = !input.raw.hovered_files.is_empty();
            (dropped, hovering)
        });
        // A file dropped on the sticker creator becomes its picture or its
        // sound, never an attachment.
        let creating = self.dialog == Some(Dialog::StickerMaker);
        self.dropping = hovering && self.open_chat.is_some() && !creating;
        let frame = ctx.cumulative_frame_nr();
        let drop_id = egui::Id::new("dropped-files-input-frame");
        let already_staged = ctx.data(|data| data.get_temp::<u64>(drop_id) == Some(frame));
        if !dropped.is_empty() && !already_staged {
            ctx.data_mut(|data| data.insert_temp(drop_id, frame));
            if creating {
                if let Some(path) = dropped.into_iter().next() {
                    self.actions.push(Action::DropOnSticker(path));
                }
            } else {
                self.stage_clipboard(ctx, ClipboardPaste::Files(dropped));
            }
        }
        // A text paste reads the clipboard too, and finding no file or
        // picture there is then nothing to report.
        let text = ctx.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Paste(_)))
        });
        // Tests inject fixtures and must never read the system clipboard.
        let clipboard = self.clipboard_reader.clone();
        self.take_clipboard_paste(ctx, || {
            let contents = if cfg!(test) {
                clipboard_contents(
                    || {
                        ctx.data_mut(|data| {
                            data.remove_temp::<Vec<PathBuf>>(egui::Id::new(
                                "fixture-clipboard-files",
                            ))
                        })
                        .ok_or_else(|| "no fixture files".to_owned())
                    },
                    || {
                        ctx.data_mut(|data| {
                            data.remove_temp::<(usize, usize, Vec<u8>)>(egui::Id::new(
                                "fixture-clipboard-image",
                            ))
                        })
                        .ok_or_else(|| "no fixture picture".to_owned())
                    },
                )
            } else {
                clipboard_contents(|| clipboard.files(), || clipboard.image())
            };
            contents
                .inspect_err(|why| {
                    if !text {
                        // Only the reason: never the paths or the pixels.
                        log::info!("Ctrl+V found nothing to attach: {why}");
                    }
                })
                .ok()
        });
    }

    /// Stages only detected attachments before drawing; queued view actions
    /// remain deferred until the frame ends.
    fn stage_clipboard(&mut self, ctx: &egui::Context, contents: ClipboardPaste) {
        match contents {
            ClipboardPaste::Files(paths) => self.stage_files(paths),
            ClipboardPaste::Image {
                width,
                height,
                rgba,
            } => {
                if self.open_chat.is_some() {
                    self.stage(Pending::Picture {
                        width,
                        height,
                        rgba: std::sync::Arc::new(rgba),
                        texture: None,
                    });
                }
            }
        }
        if !self.pending.is_empty() {
            self.focus_composer = true;
            ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("composer-text")));
        }
    }

    /// Stages pasted files or a pasted picture for the open chat.
    fn take_clipboard_paste(
        &mut self,
        ctx: &egui::Context,
        read_clipboard: impl FnOnce() -> Option<ClipboardPaste>,
    ) {
        let frame = ctx.cumulative_frame_nr();
        let frame_id = egui::Id::new("clipboard-input-frame");
        if let Some((last, staged)) = ctx.data(|data| data.get_temp::<(u64, bool)>(frame_id))
            && last == frame
        {
            if staged {
                ctx.input_mut(|input| {
                    input
                        .events
                        .retain(|event| !matches!(event, egui::Event::Paste(_)))
                });
            }
            return;
        }
        ctx.data_mut(|data| data.insert_temp(frame_id, (frame, false)));
        let requested = ctx.input(|input| self.paste_keys.read(input));
        // A message or button may retain keyboard focus after clicking it.
        // Other text fields still own their clipboard input.
        let editing_text = ctx.text_edit_focused();
        let composing = ctx.memory(|memory| {
            memory.has_focus(egui::Id::new("composer-text"))
                || (!editing_text
                    && !memory.has_focus(egui::Id::new("search"))
                    && !memory.has_focus(egui::Id::new("chat-search")))
        });
        if requested
            && composing
            && self.chat_view()
            && self.dialog.is_none()
            && self.image_preview.is_none()
            && self.pdf_viewer.is_none()
            && self.markdown_viewer.is_none()
            && self.picker.is_none()
            && self.reaction_target.is_none()
            && self.recording.is_none()
            && !egui::Popup::is_any_open(ctx)
            && !self.show_update
            && self
                .open_chat
                .as_deref()
                .and_then(|id| self.chat(id))
                .is_some_and(Chat::can_send)
            && let Some(contents) = read_clipboard()
        {
            ctx.data_mut(|data| data.insert_temp(frame_id, (frame, true)));
            // A browser can offer both pixels and its source URL, and a file
            // manager both paths and their text. Consume the text before the
            // composer sees it, keeping any existing caption.
            ctx.input_mut(|input| {
                input
                    .events
                    .retain(|event| !matches!(event, egui::Event::Paste(_)))
            });
            self.stage_clipboard(ctx, contents);
        }
    }

    /// Whether a dialog, a menu, the image preview or a document viewer lies
    /// over the chat list and the messages.
    fn panes_covered(&self, ctx: &egui::Context) -> bool {
        self.dialog.is_some()
            || self.image_preview.is_some()
            || self.pdf_viewer.is_some()
            || self.markdown_viewer.is_some()
            || egui::Popup::is_any_open(ctx)
    }

    /// Keeps this frame's scrolling with the pane its gesture began over,
    /// after fastframe-scroll's axis lock and glide have had their say.
    fn route_scroll(&mut self, ctx: &egui::Context) {
        let (moved, lifted) = ctx.input(|input| {
            input
                .events
                .iter()
                .fold((false, false), |(moved, lifted), event| match event {
                    egui::Event::MouseWheel { delta, phase, .. } => (
                        moved || *delta != egui::Vec2::ZERO,
                        lifted || matches!(phase, egui::TouchPhase::End | egui::TouchPhase::Cancel),
                    ),
                    _ => (moved, lifted),
                })
        });
        let gliding = self.scrolling.gliding();
        let covered = self.panes_covered(ctx);
        self.scroll_route
            .route(ctx, moved, lifted, gliding, covered);
    }

    pub fn save_state(&mut self) {
        if self.settings_dirty {
            self.save_settings();
        }
        for account in &mut self.accounts {
            if account.settings_dirty {
                account.save_settings(&self.files);
            }
        }
    }

    pub fn shutdown(&mut self) {
        self.call_tones.set(None);
        self.save_state();
        self.flush_open_draft();
        self.recording = None;
        // A background resume would die with the process.
        if self.media_hold.take().is_some() {
            crate::media_pause::settle(Duration::from_secs(2));
        }
        // Every account stops at once, and none holds quitting up for good.
        for account in &mut self.accounts {
            account.backend.request_shutdown();
        }
        let deadline = Instant::now() + QUIT_WAIT;
        for account in &mut self.accounts {
            account.backend.wait_for_shutdown(deadline);
        }
        self.files.flush(fastframe_file::FLUSH_TIMEOUT);
    }

    /// Stores the open chat's unsent text, which otherwise only moves into
    /// the archive when another chat opens.
    fn flush_open_draft(&self) {
        if let Some(chat) = self.open_chat.as_deref()
            && self.editing.is_none()
            && !self.is_untouched_prefill(chat, &self.composer)
        {
            self.store_draft(chat, &self.composer);
        }
    }

    /// Returns attachment state for a loaded message.
    pub fn media_of(&self, chat: &str, id: &str) -> Option<&Media> {
        self.conversations.get(chat)?.message(id)?.content.media()
    }

    fn handle_clipboard_image(
        &mut self,
        result: Result<crate::model::DecodedImage, String>,
        writer: impl FnOnce(&crate::model::DecodedImage) -> Result<(), String>,
    ) {
        match result {
            Ok(image) => match writer(&image) {
                Ok(()) => self.toast(crate::i18n::gettext(self.locale, "Copied image")),
                Err(error) => {
                    log::warn!("failed to write image to clipboard: {error}");
                    self.toast_error(crate::i18n::gettext(self.locale, "Failed to copy image"));
                }
            },
            Err(error) => {
                log::warn!("failed to decode image for clipboard: {error}");
                self.toast_error(crate::i18n::gettext(self.locale, "Failed to copy image"));
            }
        }
    }
}

/// Detects paste from the key release. egui consumes the press and emits a
/// `Paste` event only for text, so image paste has no key-press event.
/// Builds WhatsApp's full and short contact names. A first name is required.
fn compose_name(first: &str, last: &str) -> (Option<String>, Option<String>) {
    let first = first.trim();
    let last = last.trim();
    if first.is_empty() && last.is_empty() {
        return (None, None);
    }
    let full = if last.is_empty() {
        first.to_owned()
    } else if first.is_empty() {
        last.to_owned()
    } else {
        format!("{first} {last}")
    };
    // A number-only name would read back as none: see `archive::saved_name`.
    if crate::model::is_number_only(&full) {
        return (None, None);
    }
    let short = (!first.is_empty()).then(|| first.to_owned());
    (Some(full), short)
}

fn contains_mention_token(text: &str, user: &str) -> bool {
    let token = format!("@{user}");
    let mut rest = text;
    while let Some(at) = rest.find(&token) {
        let after = &rest[at + token.len()..];
        if after
            .chars()
            .next()
            .is_none_or(|character| !character.is_ascii_digit())
        {
            return true;
        }
        rest = &rest[at + 1..];
    }
    false
}

fn find_named_mention(text: &str, token: &str) -> Option<usize> {
    text.match_indices(token).find_map(|(at, _)| {
        let after = &text[at + token.len()..];
        after
            .chars()
            .next()
            .is_none_or(|character| !character.is_alphanumeric())
            .then_some(at)
    })
}

fn mention_refs(ids: &[String]) -> Vec<crate::model::MentionRef> {
    ids.iter()
        .filter_map(|id| {
            let user = id.split('@').next()?.to_owned();
            (!user.is_empty()).then(|| crate::model::MentionRef {
                user,
                id: id.clone(),
            })
        })
        .collect()
}

/// How long after Ctrl/Cmd goes up a V release still completes the paste
/// shortcut: a quick tap often lets go of the modifier first (#494).
const PASTE_RELEASE_GRACE: f64 = 0.5;

/// Follows the Ctrl/Cmd+V shortcut across frames.
///
/// egui-winit swallows the shortcut's key press and sends a `Paste` event
/// only when the clipboard holds text, so on Linux and Windows a picture or
/// file paste shows up only as the V release. That release carries the
/// modifiers of its own moment, which no longer include Ctrl when a quick tap
/// lets go of Ctrl first. So a V release is the shortcut when no V press of
/// its own reached us (a delivered press is typing) and Ctrl/Cmd was down at
/// most [`PASTE_RELEASE_GRACE`] before. macOS's Edit menu sends `Paste` for
/// Cmd+V whatever the clipboard holds, and its release is then ignored.
#[derive(Debug, Default)]
struct PasteKeys {
    /// Ctrl/Cmd is down, as of the last event that said.
    command: bool,
    /// When Ctrl/Cmd was last seen down.
    command_at: Option<f64>,
    /// Shift is down, as of the last modifier event.
    shift: bool,
    /// When Ctrl/Cmd+Shift was last held, for an image-only clipboard's
    /// swallowed press whose modifiers may be released before V.
    plain_at: Option<f64>,
    /// A V press reached us since the last V release: typing, not a paste.
    typed_v: bool,
    /// This shortcut's `Paste` event was handled, so its release must not
    /// read the clipboard again, including after a plain-text paste.
    handled: bool,
    /// When a `Paste` event last arrived with Ctrl/Cmd held.
    held_paste_at: Option<f64>,
}

impl PasteKeys {
    /// Reads one frame's events, in order, and says whether they ask for an
    /// attachment paste: an unshifted `Paste` event, or the release of a
    /// swallowed Ctrl/Cmd+V. Ctrl/Cmd+Shift+V leaves text for its field,
    /// including the native macOS Option+Shift+Cmd+V combination.
    fn read(&mut self, input: &egui::InputState) -> bool {
        let now = input.time;
        if !input.focused {
            *self = Self::default();
            return false;
        }
        if self.command {
            // Still held when this frame's events arrived.
            self.command_at = Some(now);
            if self.shift {
                self.plain_at = Some(now);
            }
        }
        let recent = |at: Option<f64>| at.is_some_and(|at| now - at <= PASTE_RELEASE_GRACE);
        let mut requested = false;
        for event in &input.events {
            match event {
                egui::Event::WindowFocused(_) => *self = Self::default(),
                egui::Event::ModifiersChanged(modifiers) => self.set_modifiers(*modifiers, now),
                egui::Event::Paste(_) => {
                    // egui-winit supplies text for Ctrl/Cmd+Shift+V too.
                    // Leave it for the text field instead of staging pixels.
                    requested |= !(self.command && self.shift);
                    // A menu paste has no key release to wait for. The Edit
                    // menu's Cmd+V may arrive after Cmd is already up.
                    self.handled = recent(self.command_at);
                    self.held_paste_at = self.command.then_some(now);
                }
                egui::Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } => {
                    self.set_modifiers(*modifiers, now);
                    if *key != egui::Key::V {
                        continue;
                    }
                    if *pressed {
                        self.typed_v = true;
                        continue;
                    }
                    requested |= !self.typed_v
                        && !self.handled
                        && recent(self.command_at)
                        && !recent(self.plain_at);
                    self.typed_v = false;
                    self.handled = false;
                    self.plain_at = None;
                    if !self.command {
                        // The next release needs a Ctrl/Cmd of its own.
                        self.command_at = None;
                    }
                }
                _ => {}
            }
        }
        requested
    }

    fn set_modifiers(&mut self, modifiers: egui::Modifiers, now: f64) {
        let down = modifiers.command;
        if down {
            if !self.command {
                // A new press starts another shortcut, including after a
                // menu paste that had no V release. One right after a paste
                // with Ctrl/Cmd held is still that shortcut: Omarchy's
                // Super+V sends V down and up apart, with Control up in
                // between.
                let same_shortcut = self
                    .held_paste_at
                    .is_some_and(|at| now - at <= PASTE_RELEASE_GRACE);
                if !same_shortcut {
                    self.handled = false;
                }
                self.plain_at = None;
            }
            self.command_at = Some(now);
            if modifiers.shift {
                self.plain_at = Some(now);
            }
        }
        self.command = down;
        self.shift = modifiers.shift;
    }
}

/// What a paste into the composer stages.
#[derive(Debug)]
enum ClipboardPaste {
    /// Files copied in a file manager, staged like dropped files.
    Files(Vec<PathBuf>),
    /// Picture data as width, height, and straight-alpha RGBA.
    Image {
        width: usize,
        height: usize,
        rgba: Vec<u8>,
    },
}

#[derive(Clone, Default)]
struct ClipboardReader {
    #[cfg(target_os = "linux")]
    wayland: Option<winit::platform::wayland::Clipboard>,
}

impl ClipboardReader {
    fn files(&self) -> Result<Vec<PathBuf>, String> {
        #[cfg(target_os = "linux")]
        if let Some(clipboard) = &self.wayland {
            let bytes = clipboard
                .load_bytes("text/uri-list")
                .map_err(|error| error.to_string())?;
            return native_clipboard_files(&bytes);
        }
        clipboard_files()
    }

    fn image(&self) -> Result<(usize, usize, Vec<u8>), String> {
        #[cfg(target_os = "linux")]
        if let Some(clipboard) = &self.wayland {
            let bytes = clipboard
                .load_bytes("image/png")
                .map_err(|error| error.to_string())?;
            return native_clipboard_image(&bytes);
        }
        clipboard_image()
    }
}

#[cfg(any(target_os = "linux", test))]
fn native_clipboard_files(bytes: &[u8]) -> Result<Vec<PathBuf>, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "the clipboard's file list is not UTF-8".to_owned())?;
    Ok(text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let url = reqwest::Url::parse(line).ok()?;
            if url.host_str().is_some_and(|host| host != "localhost") {
                return None;
            }
            url.to_file_path().ok()
        })
        .collect())
}

#[cfg(any(target_os = "linux", test))]
fn native_clipboard_image(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|error| error.to_string())?
        .to_rgba8();
    Ok((
        image.width() as usize,
        image.height() as usize,
        image.into_raw(),
    ))
}

#[cfg(test)]
mod native_clipboard_tests {
    use super::*;

    #[test]
    fn a_native_png_keeps_dimensions_alpha_and_pixels() {
        let pixels = vec![17, 34, 51, 255, 90, 80, 70, 64];
        let image = image::RgbaImage::from_raw(2, 1, pixels.clone()).unwrap();
        let mut encoded = std::io::Cursor::new(Vec::new());
        image
            .write_to(&mut encoded, image::ImageFormat::Png)
            .unwrap();
        assert_eq!(
            native_clipboard_image(encoded.get_ref()).unwrap(),
            (2, 1, pixels)
        );
        assert!(native_clipboard_image(b"not a PNG").is_err());
    }

    #[test]
    fn native_file_uris_decode_escaped_names_and_keep_file_precedence() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("clipboard photo ✓.png");
        std::fs::write(&path, b"fixture").unwrap();
        let uri = reqwest::Url::from_file_path(&path).unwrap();
        let bytes = format!(
            "# copied files\r\n{uri}\r\n\r\nhttps://example.com/image.png\r\nfile://remote/share/image.png\r\n"
        );
        let contents = clipboard_contents(
            || native_clipboard_files(bytes.as_bytes()),
            || panic!("a copied file must win over its offered icon"),
        )
        .unwrap();
        assert!(matches!(contents, ClipboardPaste::Files(paths) if paths == [path]));
        assert!(native_clipboard_files(b"\xff").is_err());
    }
}

/// Prefers the clipboard's file list over its picture: Finder, Explorer and
/// Linux file managers offer the file's icon as an image alongside the path,
/// so a copied PDF or ZIP would otherwise arrive as its icon (#285).
///
/// Says why when there is neither, without naming any file, so a paste that
/// stages nothing leaves its reason in the log (#404).
fn clipboard_contents(
    read_files: impl FnOnce() -> Result<Vec<PathBuf>, String>,
    read_image: impl FnOnce() -> Result<(usize, usize, Vec<u8>), String>,
) -> Result<ClipboardPaste, String> {
    let listed = read_files();
    let files: Vec<PathBuf> = listed
        .as_ref()
        .map(|paths| {
            paths
                .iter()
                .filter_map(|path| {
                    // text/uri-list lines end in CRLF, and arboard splits only on LF.
                    let path = match path.to_str() {
                        Some(text) if text.ends_with('\r') => {
                            PathBuf::from(text.trim_end_matches('\r'))
                        }
                        _ => path.clone(),
                    };
                    path.exists().then_some(path)
                })
                .collect()
        })
        .unwrap_or_default();
    if !files.is_empty() {
        return Ok(ClipboardPaste::Files(files));
    }
    let files = match &listed {
        Ok(paths) => format!("{} copied files, none found on disk", paths.len()),
        Err(why) => format!("no copied files ({why})"),
    };
    match read_image() {
        Ok((width, height, rgba)) => Ok(ClipboardPaste::Image {
            width,
            height,
            rgba,
        }),
        Err(why) => Err(format!("{files}, no picture ({why})")),
    }
}

/// The clipboard's text, if it holds any.
fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

/// Files copied to the clipboard by a file manager.
fn clipboard_files() -> Result<Vec<PathBuf>, String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
    clipboard
        .get()
        .file_list()
        .map_err(|error| error.to_string())
}

/// Clipboard image as width, height, and straight-alpha RGBA.
fn clipboard_image() -> Result<(usize, usize, Vec<u8>), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
    let image = clipboard.get_image().map_err(|error| error.to_string())?;
    if image.width == 0 || image.height == 0 {
        return Err("the picture is empty".to_owned());
    }
    Ok((image.width, image.height, image.bytes.into_owned()))
}

/// Writes decoded straight-alpha RGBA image bytes to the system clipboard.
///
/// The handle stays open: on X11 the copying process serves the data, and
/// dropping arboard's last handle leaves the image only to a clipboard
/// manager, if there is one.
fn write_clipboard_image(image: &crate::model::DecodedImage) -> Result<(), String> {
    thread_local! {
        static CLIPBOARD: std::cell::RefCell<Option<arboard::Clipboard>> =
            const { std::cell::RefCell::new(None) };
    }
    CLIPBOARD.with_borrow_mut(|slot| {
        let clipboard = match slot {
            Some(clipboard) => clipboard,
            None => slot.insert(arboard::Clipboard::new().map_err(|error| error.to_string())?),
        };
        clipboard
            .set_image(arboard::ImageData {
                width: image.width,
                height: image.height,
                bytes: std::borrow::Cow::Borrowed(&image.bytes),
            })
            .map_err(|error| error.to_string())
    })
}

impl Delivery {
    /// Whether an outgoing message is still pending.
    pub fn in_flight(self) -> bool {
        matches!(self, Delivery::Pending)
    }
}

/// Whether an incoming message in this chat warrants a desktop notification.
///
/// Archived chats stay silent, direct and group alike, and speak up again once
/// they are unarchived. Muted and locked chats give no signal that one arrived,
/// and delayed reconnect backlogs are not news.
/// The sound a notification plays. A chat's own sound wins, even for
/// mentions, so a chat set to no sound stays silent. Otherwise a group message
/// that mentions or answers us plays the mention sound, and other group
/// messages stay silent while group sounds are off.
fn notification_sound(
    settings: &Settings,
    chat_sound: Option<NotificationSound>,
    is_group: bool,
    for_us: bool,
) -> NotificationSound {
    match chat_sound {
        Some(sound) => sound,
        None if for_us => settings.mention_sound.clone(),
        None if is_group && !settings.group_sounds => NotificationSound::None,
        None => settings.message_sound.clone(),
    }
}

/// What may still happen while the app lock is on: the lock screen's own
/// actions, the window and the tray, and settings results that show
/// nothing. Everything else would show or change what the lock hides.
fn allowed_while_locked(action: &Action) -> bool {
    matches!(
        action,
        Action::UnlockApp
            | Action::LockApp
            | Action::ForgotAppPassword(_)
            | Action::UnlinkLockedApp
            | Action::ShowWindow
            | Action::HideWindow
            | Action::CloseWindow
            | Action::Quit
            | Action::QuitCompletely
            | Action::ReloadThemes
            | Action::ZoomBy(_)
            | Action::ResetZoom
            | Action::SettingsChanged
            | Action::SetChatSound { .. }
            | Action::SetNotificationSound { .. }
            | Action::SetDownloadFolder(_)
    )
}

/// Whether an input event is someone using the window, which restarts the
/// app lock's inactivity count. Focus changes and the pointer leaving are
/// the desktop's doing, not the person's.
fn is_user_input(event: &egui::Event) -> bool {
    matches!(
        event,
        egui::Event::Key { .. }
            | egui::Event::Text(_)
            | egui::Event::Copy
            | egui::Event::Cut
            | egui::Event::Paste(_)
            | egui::Event::PointerMoved(_)
            | egui::Event::MouseMoved(_)
            | egui::Event::PointerButton { .. }
            | egui::Event::MouseWheel { .. }
            | egui::Event::Zoom(_)
            | egui::Event::Touch { .. }
            | egui::Event::Ime(_)
    )
}

/// Whether the session is Hyprland, when both its instance signature and the
/// desktop name say so, since either alone can be left over from another
/// session (the rule `backdrop` uses). On Wayland an attention request is an
/// xdg-activation request, and Hyprland focuses the window for it when
/// `misc:focus_on_activate` is on, as Omarchy sets it: a window in a special
/// workspace then opens that workspace over what the user is doing (#530).
fn hyprland(signature: bool, desktop: Option<&str>) -> bool {
    signature
        && desktop.is_some_and(|desktop| {
            desktop
                .split(':')
                .any(|name| name.trim().eq_ignore_ascii_case("Hyprland"))
        })
}

fn notification_eligible(chat: &Chat, now: i64, message_at: i64) -> bool {
    if chat.archived || chat.unread == 0 || chat.muted(now) || chat.locked {
        return false;
    }
    now - message_at <= 60
}

mod calls;
pub use calls::{CallPerson, CallPip};
pub(crate) mod split;
pub use split::{PaneView, PopOut, Side, Split};
pub(crate) mod bubbles;
pub use bubbles::{Bubble, Bubbles, MAX_BUBBLES};
mod doc_panes;
pub(crate) mod documents;
pub use documents::{Doc, DocWindow};
mod conversations;
pub(crate) use conversations::PhoneHistory;
mod scheduled;
mod voice_input;
#[cfg(any(test, feature = "demo"))]
pub(crate) use voice_input::{demo_cameras, demo_microphones};

/// The character ranges of `text` to wrap in `format`'s markers for a
/// selection. Markup does not close a marker after a space and reads one line
/// at a time, so each range stops short of the whitespace at its edges, and a
/// selection over several lines gets a range per line that has text. Monospace
/// is one range, since its marker is not limited to a line on the phone.
fn composer_format_spans(
    text: &str,
    start: usize,
    end: usize,
    format: crate::model::ComposerFormat,
) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let trim = |from: usize, to: usize| {
        let lead = chars[from..to].iter().position(|c| !c.is_whitespace())?;
        let trail = chars[from..to].iter().rposition(|c| !c.is_whitespace())?;
        Some((from + lead, from + trail + 1))
    };
    if matches!(format, crate::model::ComposerFormat::Monospace) {
        return trim(start, end).into_iter().collect();
    }
    let mut from = start;
    let mut spans = Vec::new();
    for line in chars[start..end].split(|c| *c == '\n') {
        spans.extend(trim(from, from + line.len()));
        from += line.len() + 1;
    }
    spans
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod name_tests {
    use super::*;
    use crate::model::{Contact, Content, Delivery, MentionRef};

    fn app() -> App {
        let root = std::env::temp_dir().join(format!("zapfast-names-{}", std::process::id()));
        let (mut app, _events) = App::headless(AppDirs::under(&root), Settings::default());
        app.me = Some("15550001111@s.whatsapp.net".into());
        app.me_name = Some("Carmine".into());
        app.contacts.insert(Contact {
            id: "1@s.whatsapp.net".into(),
            full_name: Some("Ada Lovelace".into()),
            first_name: None,
            push_name: Some("Ada".into()),
        });
        app.contacts.insert(Contact {
            id: "2@s.whatsapp.net".into(),
            full_name: None,
            first_name: None,
            push_name: Some("Bob".into()),
        });
        app
    }

    #[test]
    fn group_members_go_by_their_whole_saved_first_name() {
        let mut app = app();
        let mut chat = Chat::new("fixture@g.us".into(), "Group".into());
        for (index, full_name, first_name) in [
            (0, "My Dih", Some("My Dih")),
            (1, "Grace Hopper", Some("Grace")),
            (2, "Mary Ann Evans", None),
            (3, "Stray Name", Some("")),
        ] {
            let id = format!("1555000001{index}@s.whatsapp.net");
            app.contacts.insert(Contact {
                id: id.clone(),
                full_name: Some(full_name.into()),
                first_name: first_name.map(Into::into),
                push_name: None,
            });
            chat.participants.push(id);
        }
        // Without a saved first name (a profile name, or a contact synced
        // before first names were kept) the line keeps the first word.
        chat.participants.push("2@s.whatsapp.net".into());
        app.contacts.insert(Contact {
            id: "2@s.whatsapp.net".into(),
            full_name: None,
            first_name: None,
            push_name: Some("Bob Builder".into()),
        });
        assert_eq!(
            app.participant_names(&chat),
            "Bob, Grace, Mary, My Dih, Stray"
        );
        // The sender before a group's last message goes by the same name.
        assert_eq!(
            app.short_name("15550000010@s.whatsapp.net", "My Dih"),
            "My Dih"
        );
        assert_eq!(
            app.short_name("15550000011@s.whatsapp.net", "Grace Hopper"),
            "Grace"
        );
        assert_eq!(app.short_name("2@s.whatsapp.net", "~Bob Builder"), "~Bob");
        assert_eq!(
            app.short_name("3@s.whatsapp.net", "+1 555 0100"),
            "+1 555 0100"
        );
        let me = app.me.clone().unwrap();
        assert_eq!(app.short_name(&me, "You"), "You");
    }

    #[test]
    fn the_contact_editor_opens_with_the_saved_first_name_whole() {
        let mut app = app();
        let ctx = egui::Context::default();
        let saved = |app: &mut App, id: &str, full: &str, first: Option<&str>| {
            app.contacts.insert(Contact {
                id: id.into(),
                full_name: Some(full.into()),
                first_name: first.map(Into::into),
                push_name: None,
            });
        };
        let edit = |app: &mut App, id: &str, name: &str| {
            app.apply(
                Action::EditContact {
                    id: id.into(),
                    name: name.into(),
                },
                &ctx,
            );
            app.contact_edit.take().expect("the editor opens")
        };
        let pair = |first: &str, last: &str| (first.to_owned(), last.to_owned());
        // #314: a first name of two words, without and with a last name.
        saved(
            &mut app,
            "15550000020@s.whatsapp.net",
            "first second",
            Some("first second"),
        );
        assert_eq!(
            edit(&mut app, "15550000020@s.whatsapp.net", "first second"),
            pair("first second", "")
        );
        saved(
            &mut app,
            "15550000021@s.whatsapp.net",
            "first second third",
            Some("first second"),
        );
        assert_eq!(
            edit(&mut app, "15550000021@s.whatsapp.net", "first second third"),
            pair("first second", "third")
        );
        // Without a saved first name the whole name stays first, so saving
        // it unchanged cannot shorten the first name to one word.
        saved(&mut app, "15550000022@s.whatsapp.net", "My Dih", None);
        assert_eq!(
            edit(&mut app, "15550000022@s.whatsapp.net", "My Dih"),
            pair("My Dih", "")
        );
        assert_eq!(
            compose_name("My Dih", ""),
            (Some("My Dih".into()), Some("My Dih".into()))
        );
        assert_eq!(compose_name("+55 41", "1234"), (None, None));
        assert_eq!(compose_name("-", ""), (Some("-".into()), Some("-".into())));
    }

    #[test]
    fn unnamed_and_cached_group_titles_share_counted_participant_names() {
        let mut app = app();
        let mut chat = Chat::new("fixture@g.us".into(), "Group".into());
        for (index, name) in [
            "Andrea North",
            "Andrea South",
            "Andrea West",
            "Giacomo East",
        ]
        .iter()
        .enumerate()
        {
            let id = format!("1555000000{index}@s.whatsapp.net");
            app.contacts.insert(Contact {
                id: id.clone(),
                full_name: Some((*name).into()),
                first_name: name.split(' ').next().map(Into::into),
                push_name: Some((*name).into()),
            });
            chat.participants.push(id);
        }
        // Duplicate entries for the same identity must not inflate the count.
        chat.participants.push(chat.participants[0].clone());
        chat.participants.push(app.me.clone().unwrap());
        assert_eq!(app.participant_names(&chat), "Andrea x3, Giacomo, You");
        assert_eq!(app.chat_title(&chat), app.participant_names(&chat));
        chat.name.clear();
        assert_eq!(app.chat_title(&chat), app.participant_names(&chat));
        chat.name = "Group".into();
        chat.group_subject_known = true;
        assert_eq!(
            app.chat_title(&chat),
            "Group",
            "an authoritative title is not a placeholder"
        );
        chat.name = "Weekend plans".into();
        assert_eq!(app.chat_title(&chat), "Weekend plans");
        chat.name.clear();
        chat.participants.clear();
        assert_eq!(
            app.chat_title(&chat),
            "Group",
            "no invented members while metadata is missing"
        );
    }

    /// A starred message names its chat by the chat's title: a group without
    /// a subject is named after its members, as in the chat list, not
    /// "Unknown" as a person lookup of a group id would have it.
    #[test]
    fn a_chat_is_titled_by_id_as_the_chat_list_titles_it() {
        let mut app = app();
        let mut chat = Chat::new("fixture@g.us".into(), String::new());
        let id = "15550000001@s.whatsapp.net".to_owned();
        app.contacts.insert(Contact {
            id: id.clone(),
            full_name: Some("Ada Lovelace".into()),
            first_name: Some("Ada".into()),
            push_name: None,
        });
        chat.participants.push(id);
        chat.participants.push(app.me.clone().unwrap());
        app.chats.push(chat.clone());
        assert_eq!(app.display_name(&chat.id), "Unknown");
        assert_eq!(app.chat_title_of(&chat.id), app.participant_names(&chat));
        assert_eq!(app.chat_title_of(&chat.id), "Ada, You");
        assert_eq!(app.chat_title_of("gone@g.us"), "Unknown");
    }

    #[test]
    fn saved_names_come_first_and_profile_names_fill_in() {
        let app = app();
        assert_eq!(app.display_name("1@s.whatsapp.net"), "Ada Lovelace");
        assert_eq!(app.display_name("2@s.whatsapp.net"), "~Bob");
        assert_eq!(
            app.display_name_or("3@s.whatsapp.net", Some("Cy")),
            "~Cy",
            "a name the message carried, for someone unknown"
        );
    }

    /// Checks that mention names and preview tokens resolve consistently in synthetic messages.
    #[test]
    fn mentions_use_our_own_name_and_previews_resolve_tokens() {
        let app = app();
        assert_eq!(app.mention_name("15550001111@s.whatsapp.net"), "Carmine");
        assert_eq!(app.display_name("15550001111@s.whatsapp.net"), "You");
        assert_eq!(
            app.resolve_mention_tokens("palestra oggi? @15550001111 e @1 ?"),
            "palestra oggi? @Carmine e @1 ?",
            "a short number is not a mention"
        );
        let message = Message {
            id: "m".into(),
            chat: "1@s.whatsapp.net".into(),
            sender: "1@s.whatsapp.net".into(),
            sender_name: None,
            from_me: false,
            timestamp: 0,
            content: Content::text("ciao @15550001111"),
            status: Delivery::None,
            delivered_at: None,
            read_at: None,
            quoted: None,
            reactions: Vec::new(),
            history_order: None,
            edited: false,
            mentions: vec![MentionRef {
                user: "15550001111".into(),
                id: "15550001111@s.whatsapp.net".into(),
            }],
            forwarded: false,
            thumbnail: None,
        };
        assert_eq!(app.message_text(&message), "ciao @Carmine");

        // A caption mentioning a privacy id is named through the message's
        // mentions, which carry the canonical id, in notifications and
        // search results alike.
        let photo = Message {
            content: Content::Image {
                motion: None,
                caption: Some("@987654321012345 looks sharp".into()),
                media: Media {
                    mime: "image/jpeg".into(),
                    size: 100,
                    width: None,
                    height: None,
                    path: None,
                    state: MediaState::Idle,
                    album: None,
                },
            },
            mentions: vec![MentionRef {
                user: "987654321012345".into(),
                id: "15550001111@s.whatsapp.net".into(),
            }],
            ..message
        };
        assert_eq!(app.message_text(&photo), "Photo: @Carmine looks sharp");
        assert_eq!(
            app.preview_line("@987654321012345 looks sharp", &photo),
            "@Carmine looks sharp"
        );
    }
}

#[cfg(test)]
mod app_lock_tests {
    use super::*;
    use crate::app_lock::{Clock, Form, FormError, FormMode};
    use std::sync::{Arc, Mutex};

    const PASSWORD: &str = "open-sesame";
    const CHAT: &str = "1@s.whatsapp.net";

    fn settings(password: Option<&str>) -> Settings {
        Settings {
            app_lock_hash: password.map(crate::app_lock::verifier),
            ..Settings::default()
        }
    }

    fn app_with(settings: Settings) -> App {
        let root = std::env::temp_dir().join(format!(
            "zapfast-app-lock-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        App::headless(AppDirs::under(&root), settings).0
    }

    /// An app with the lock set but not locked, as after unlocking.
    fn unlocked_app() -> App {
        let mut app = app_with(settings(Some(PASSWORD)));
        app.app_lock.release();
        app.settings.notification_cooldown = false;
        app
    }

    #[test]
    fn a_flood_of_messages_sounds_once_and_notifies_once_per_chat() {
        let mut app = unlocked_app();
        app.settings.notification_cooldown = true;
        let message = incoming(&mut app);
        app.maybe_notify(CHAT, &message);
        app.maybe_notify(CHAT, &message);
        app.maybe_notify(CHAT, &message);
        assert_eq!(app.notifications.shown.len(), 1);
        assert_ne!(
            app.notifications.shown[0].sound,
            crate::settings::NotificationSound::None
        );
    }

    fn manual_clock(app: &mut App) -> Arc<Mutex<Instant>> {
        let now = Arc::new(Mutex::new(Instant::now()));
        let read = Arc::clone(&now);
        let clock: Clock = Arc::new(move || *read.lock().unwrap());
        app.app_lock.set_clock(clock);
        now
    }

    fn advance(now: &Mutex<Instant>, by: Duration) {
        *now.lock().unwrap() += by;
    }

    /// Waits for the password thread and applies its answer.
    fn finish(app: &mut App, ctx: &egui::Context) {
        let outcome = app.app_lock.wait().expect("a finished check");
        app.app_lock_outcome(outcome);
        app.apply_actions(ctx);
    }

    fn try_password(app: &mut App, ctx: &egui::Context, password: &str) {
        app.app_lock.entry = password.into();
        app.apply(Action::UnlockApp, ctx);
        finish(app, ctx);
    }

    /// A link names a chat the lock hides, and the reader asked for it from
    /// outside, so it waits for the unlock rather than being dropped.
    #[test]
    fn a_link_waits_for_the_unlock() {
        let ctx = egui::Context::default();
        let mut app = app_with(settings(Some(PASSWORD)));
        assert!(app.app_lock.is_locked());
        app.chats = vec![Chat::new(CHAT.into(), "Ada Lovelace".into())];

        app.apply(
            Action::StartChat {
                dismiss_dialog: true,
                id: CHAT.into(),
                name: "+1 555 000 0000".into(),
            },
            &ctx,
        );
        app.apply(
            Action::PrefillComposer {
                chat: CHAT.into(),
                text: "Invoice 123 is attached".into(),
            },
            &ctx,
        );

        assert_eq!(app.open_chat, None, "the lock hides the chat");
        assert!(
            app.composer.is_empty(),
            "and hides the template: {:?}",
            app.composer
        );
        assert_eq!(
            app.app_lock.deferred,
            vec![crate::app_lock::Deferred::Chat(crate::target::Request {
                chat: CHAT.into(),
                text: Some("Invoice 123 is attached".into()),
            })],
            "the request is kept whole"
        );

        try_password(&mut app, &ctx, PASSWORD);

        assert_eq!(
            app.open_chat.as_deref(),
            Some(CHAT),
            "the unlock opens what the link asked for"
        );
        assert_eq!(app.composer, "Invoice 123 is attached");
        assert!(app.app_lock.deferred.is_empty(), "and forgets it");
    }

    /// A group invite from the command line waits for the unlock too, while
    /// any other link stays shut out.
    #[test]
    fn a_group_invite_waits_for_the_unlock() {
        let ctx = egui::Context::default();
        let mut app = app_with(settings(Some(PASSWORD)));
        assert!(app.app_lock.is_locked());

        app.apply(Action::OpenUrl("https://example.com/".into()), &ctx);
        assert!(app.app_lock.deferred.is_empty(), "other links are dropped");

        app.apply(
            Action::OpenUrl("https://chat.whatsapp.com/AbCdEf1234567890XyZ".into()),
            &ctx,
        );
        assert!(app.invite.is_none(), "the lock hides the invite");
        assert_eq!(
            app.app_lock.deferred,
            vec![crate::app_lock::Deferred::Invite(
                "AbCdEf1234567890XyZ".into()
            )]
        );

        try_password(&mut app, &ctx, PASSWORD);

        assert_eq!(
            app.invite.as_ref().map(|invite| invite.code.as_str()),
            Some("AbCdEf1234567890XyZ"),
            "the unlock shows the invite"
        );
        assert!(app.app_lock.deferred.is_empty(), "and forgets it");
    }

    /// An invite and a chat asked for while locked open in the order they
    /// arrived, so the later one is what the unlock leaves on screen.
    #[test]
    fn requests_held_by_the_lock_replay_in_the_order_they_arrived() {
        const INVITE: &str = "https://chat.whatsapp.com/AbCdEf1234567890XyZ";
        let ctx = egui::Context::default();

        // The invite first, then the chat: the chat ends up open.
        let mut app = app_with(settings(Some(PASSWORD)));
        app.chats = vec![Chat::new(CHAT.into(), "Ada Lovelace".into())];
        app.apply(Action::OpenUrl(INVITE.into()), &ctx);
        app.apply(
            Action::StartChat {
                id: CHAT.into(),
                name: "+1 555 000 0000".into(),
                dismiss_dialog: true,
            },
            &ctx,
        );
        try_password(&mut app, &ctx, PASSWORD);
        assert_eq!(app.open_chat.as_deref(), Some(CHAT));
        assert!(app.dialog.is_none(), "the chat came after the invite");

        // The chat first, then the invite: the invite stays up over it.
        let mut app = app_with(settings(Some(PASSWORD)));
        app.chats = vec![Chat::new(CHAT.into(), "Ada Lovelace".into())];
        app.apply(
            Action::StartChat {
                id: CHAT.into(),
                name: "+1 555 000 0000".into(),
                dismiss_dialog: true,
            },
            &ctx,
        );
        app.apply(Action::OpenUrl(INVITE.into()), &ctx);
        try_password(&mut app, &ctx, PASSWORD);
        assert_eq!(app.open_chat.as_deref(), Some(CHAT));
        assert_eq!(
            app.invite.as_ref().map(|invite| invite.code.as_str()),
            Some("AbCdEf1234567890XyZ")
        );
        assert!(
            app.dialog == Some(Dialog::JoinGroup),
            "the invite came after the chat"
        );

        // A second request of a kind replaces the first, keeping its turn
        // after everything asked for in between.
        let mut app = app_with(settings(Some(PASSWORD)));
        app.apply(Action::OpenUrl(INVITE.into()), &ctx);
        app.apply(
            Action::StartChat {
                id: CHAT.into(),
                name: "+1 555 000 0000".into(),
                dismiss_dialog: true,
            },
            &ctx,
        );
        app.apply(Action::OpenUrl(INVITE.into()), &ctx);
        assert_eq!(
            app.app_lock.deferred,
            vec![
                crate::app_lock::Deferred::Chat(crate::target::Request {
                    chat: CHAT.into(),
                    text: None,
                }),
                crate::app_lock::Deferred::Invite("AbCdEf1234567890XyZ".into()),
            ]
        );
    }

    /// Without a password there is nothing to wait for: the link opens.
    #[test]
    fn a_link_opens_at_once_when_no_lock_is_set() {
        let ctx = egui::Context::default();
        let mut app = unlocked_app();
        app.chats = vec![Chat::new(CHAT.into(), "Ada Lovelace".into())];

        app.apply(
            Action::StartChat {
                dismiss_dialog: true,
                id: CHAT.into(),
                name: "+1 555 000 0000".into(),
            },
            &ctx,
        );
        app.apply(
            Action::PrefillComposer {
                chat: CHAT.into(),
                text: "Invoice 123 is attached".into(),
            },
            &ctx,
        );

        assert_eq!(app.open_chat.as_deref(), Some(CHAT));
        assert_eq!(app.composer, "Invoice 123 is attached");
    }

    /// Forgetting the lock forgets what was waiting on it: after unlinking
    /// there is no chat left to open.
    #[test]
    fn forgetting_the_lock_forgets_a_waiting_link() {
        let ctx = egui::Context::default();
        let mut app = app_with(settings(Some(PASSWORD)));
        app.apply(
            Action::StartChat {
                dismiss_dialog: true,
                id: CHAT.into(),
                name: "+1 555 0000".into(),
            },
            &ctx,
        );
        assert!(!app.app_lock.deferred.is_empty());

        app.forget_app_lock();

        assert!(app.app_lock.deferred.is_empty());
    }

    fn incoming(app: &mut App) -> Message {
        let mut chat = Chat::new(CHAT.into(), "Ada Lovelace".into());
        chat.unread = 1;
        app.chats = vec![chat];
        Message {
            id: "m1".into(),
            chat: CHAT.into(),
            sender: CHAT.into(),
            sender_name: None,
            from_me: false,
            timestamp: crate::util::now(),
            content: Content::text("the engine is ready"),
            status: Delivery::None,
            delivered_at: None,
            read_at: None,
            quoted: None,
            reactions: Vec::new(),
            history_order: None,
            edited: false,
            mentions: Vec::new(),
            forwarded: false,
            thumbnail: None,
        }
    }

    #[test]
    fn it_starts_locked_only_with_a_password() {
        assert!(app_with(settings(Some(PASSWORD))).app_lock.is_locked());
        assert!(!app_with(settings(None)).app_lock.is_locked());
    }

    #[test]
    fn inactivity_locks_after_the_chosen_time_even_while_hidden() {
        let ctx = egui::Context::default();
        let mut app = unlocked_app();
        app.settings.app_lock_after = crate::settings::AutoLock::OneMinute;
        let now = manual_clock(&mut app);
        advance(&now, Duration::from_secs(59));
        app.background_frame(&ctx);
        assert!(!app.app_lock.is_locked());
        // Input restarts the count.
        app.app_lock.note_input();
        advance(&now, Duration::from_secs(59));
        app.background_frame(&ctx);
        assert!(!app.app_lock.is_locked());
        // Hidden in the tray, only the headless loop runs, and it locks.
        app.window_gone();
        advance(&now, Duration::from_secs(2));
        app.background_frame(&ctx);
        assert!(app.app_lock.is_locked());
    }

    #[test]
    fn a_longer_choice_waits_longer_and_no_password_never_locks() {
        let ctx = egui::Context::default();
        let mut app = unlocked_app();
        app.apply(
            Action::SetAutoLock(crate::settings::AutoLock::OneHour),
            &ctx,
        );
        let now = manual_clock(&mut app);
        advance(&now, Duration::from_secs(59 * 60));
        app.background_frame(&ctx);
        assert!(!app.app_lock.is_locked());
        advance(&now, Duration::from_secs(60));
        app.background_frame(&ctx);
        assert!(app.app_lock.is_locked());

        let mut app = app_with(settings(None));
        let now = manual_clock(&mut app);
        advance(&now, Duration::from_secs(24 * 60 * 60));
        app.background_frame(&ctx);
        app.apply(Action::LockApp, &ctx);
        assert!(!app.app_lock.is_locked());
    }

    #[test]
    fn window_input_counts_as_use() {
        let ctx = egui::Context::default();
        let mut app = unlocked_app();
        app.settings.app_lock_after = crate::settings::AutoLock::OneMinute;
        app.attach(&ctx);
        let now = manual_clock(&mut app);
        advance(&now, Duration::from_secs(50));
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::PointerMoved(egui::pos2(10.0, 10.0))],
                ..Default::default()
            },
            |ui| app.frame_ui(ui),
        );
        output.textures_delta.clear();
        advance(&now, Duration::from_secs(50));
        app.background_frame(&ctx);
        assert!(!app.app_lock.is_locked());
    }

    #[test]
    fn lock_now_stops_media_and_closes_the_locked_folder() {
        let ctx = egui::Context::default();
        let mut app = unlocked_app();
        app.locked_folder = true;
        app.chat_lock_entry = "half typed".into();
        app.window_focused = true;
        app.apply(Action::LockApp, &ctx);
        assert!(app.app_lock.is_locked());
        assert!(!app.locked_folder);
        assert!(app.chat_lock_entry.is_empty());
        assert!(!app.window_focused);
    }

    #[test]
    fn a_right_password_unlocks_and_wrong_ones_back_off() {
        let ctx = egui::Context::default();
        let mut app = app_with(settings(Some(PASSWORD)));
        let now = manual_clock(&mut app);
        for _ in 0..3 {
            try_password(&mut app, &ctx, "not the password");
            assert!(app.app_lock.is_locked());
            assert!(app.app_lock.wrong);
        }
        assert_eq!(app.app_lock.wait_left(), Some(Duration::from_secs(1)));
        // A try during the wait is not made at all.
        app.app_lock.entry = PASSWORD.into();
        app.apply(Action::UnlockApp, &ctx);
        assert!(!app.app_lock.checking());
        advance(&now, Duration::from_secs(1));
        try_password(&mut app, &ctx, PASSWORD);
        assert!(!app.app_lock.is_locked());
        assert!(app.app_lock.entry.is_empty());
    }

    #[test]
    fn while_locked_actions_do_nothing_and_a_clicked_notification_waits() {
        let ctx = egui::Context::default();
        let mut app = app_with(settings(Some(PASSWORD)));
        app.chats = vec![Chat::new(CHAT.into(), "Ada".into())];
        app.open_chat = None;
        app.apply(Action::OpenChat(CHAT.into()), &ctx);
        app.apply(Action::Open(Page::Settings), &ctx);
        app.apply(Action::ShowDialog(Dialog::NewChat), &ctx);
        app.apply(Action::Unlink, &ctx);
        assert_eq!(app.open_chat, None);
        assert_eq!(app.page, Page::Chats);
        assert_eq!(app.dialog, None);

        app.notification_opens
            .lock()
            .unwrap()
            .push(crate::notify::NotificationTarget {
                account: crate::model::AccountId::first(),
                chat: CHAT.into(),
                message: Some("m1".into()),
            });
        app.handle_notification_opens();
        app.apply_actions(&ctx);
        assert_eq!(app.open_chat, None, "not while locked");
        try_password(&mut app, &ctx, PASSWORD);
        assert_eq!(app.open_chat.as_deref(), Some(CHAT), "opened once unlocked");
    }

    fn attention_requested(ctx: &egui::Context) -> bool {
        ctx.viewport(|viewport| {
            viewport
                .commands
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::RequestUserAttention(_)))
        })
    }

    /// A notification highlights the taskbar entry of an open, unfocused
    /// window, once; a hidden window has no entry to highlight.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_notification_highlights_an_unfocused_window_in_the_taskbar() {
        let ctx = egui::Context::default();
        let mut app = unlocked_app();
        let message = incoming(&mut app);
        app.window_hidden = false;
        app.window_focused = false;
        app.maybe_notify(CHAT, &message);
        app.request_attention_on(&ctx, false);
        assert!(attention_requested(&ctx));

        let ctx = egui::Context::default();
        app.request_attention_on(&ctx, false);
        assert!(!attention_requested(&ctx), "only once per notification");

        app.window_hidden = true;
        app.maybe_notify(CHAT, &message);
        app.request_attention_on(&ctx, false);
        assert!(!attention_requested(&ctx));
    }

    /// GNOME shows its own "is ready" notice for a window that asks for
    /// attention, on top of the message's notification (#466).
    #[cfg(target_os = "linux")]
    #[test]
    fn gnome_gets_no_attention_request() {
        let ctx = egui::Context::default();
        let mut app = unlocked_app();
        let message = incoming(&mut app);
        app.window_hidden = false;
        app.window_focused = false;
        app.maybe_notify(CHAT, &message);
        app.request_attention_on(&ctx, true);
        assert!(!attention_requested(&ctx));
        // The request is spent, not kept for another desktop later.
        let ctx = egui::Context::default();
        app.request_attention_on(&ctx, false);
        assert!(!attention_requested(&ctx));
    }

    /// Hyprland is known by its instance signature and the desktop name
    /// together, in any entry of the desktop list.
    #[test]
    fn hyprland_needs_its_signature_and_its_desktop_name() {
        assert!(hyprland(true, Some("Hyprland")));
        assert!(hyprland(true, Some("Hyprland:wlroots")));
        assert!(hyprland(true, Some("hyprland")));
        // A signature left over, or a desktop name alone, is not enough.
        assert!(!hyprland(true, Some("KDE")));
        assert!(!hyprland(true, None));
        assert!(!hyprland(false, Some("Hyprland")));
    }

    /// Behind the app lock `window_focused` stays false, but a lock screen
    /// that has the focus is no window to point at.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_focused_lock_screen_is_not_highlighted() {
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input.viewports.insert(
            egui::ViewportId::ROOT,
            egui::ViewportInfo {
                focused: Some(true),
                ..Default::default()
            },
        );
        ctx.run_ui(input, |_| {}).textures_delta.clear();
        let mut app = unlocked_app();
        let message = incoming(&mut app);
        app.window_hidden = false;
        app.lock_app();
        assert!(!app.window_focused);
        app.maybe_notify(CHAT, &message);
        app.request_attention_on(&ctx, false);
        assert!(!attention_requested(&ctx));
    }

    #[test]
    fn a_message_read_as_it_arrives_takes_the_unread_divider_away() {
        let mut app = unlocked_app();
        let mut message = incoming(&mut app);
        let (backend, _commands, events) = Backend::recording_with_events();
        app.backend = backend;
        app.page = Page::Chats;
        app.open_chat = Some(CHAT.into());
        app.window_focused = true;
        app.at_bottom = true;
        app.unread_divider = Some(UnreadDivider {
            chat: CHAT.into(),
            count: 1,
            placed: true,
            first: Some("m0".into()),
        });
        message.id = "m2".into();
        events
            .send(Event::Messages {
                chat: CHAT.into(),
                messages: vec![message],
                older: false,
                complete: true,
            })
            .unwrap();
        app.handle_events();
        assert!(
            app.unread_divider.is_none(),
            "reading the end leaves nothing unread"
        );
    }

    #[test]
    fn reading_the_chat_asks_for_no_attention() {
        let ctx = egui::Context::default();
        let mut app = unlocked_app();
        let message = incoming(&mut app);
        app.window_hidden = false;
        app.window_focused = true;
        app.page = Page::Chats;
        app.open_chat = Some(CHAT.into());
        app.maybe_notify(CHAT, &message);
        app.request_attention_on(&ctx, false);
        assert!(!attention_requested(&ctx));
    }

    #[test]
    fn notifications_while_locked_carry_no_chat_sender_text_or_picture() {
        let mut app = unlocked_app();
        let message = incoming(&mut app);
        app.chats[0].notification_sound = Some(crate::settings::NotificationSound::Alert);
        app.maybe_notify(CHAT, &message);
        let shown = app.notifications.shown.last().unwrap().clone();
        assert_eq!(shown.title, "Ada Lovelace");
        assert_eq!(shown.body, "the engine is ready");

        app.lock_app();
        app.maybe_notify(CHAT, &message);
        let shown = app.notifications.shown.last().unwrap();
        assert_eq!(shown.title, "Zeus");
        assert_eq!(shown.body, "New message");
        assert_eq!(shown.picture, None);
        assert_eq!(
            shown.sound, app.settings.message_sound,
            "the chat's own sound would name it"
        );
    }

    #[test]
    fn a_reaction_to_our_message_notifies_quietly() {
        let ctx = egui::Context::default();
        let mut app = unlocked_app();
        let mut message = incoming(&mut app);
        app.chats[0].unread = 0;
        message.from_me = true;
        let now = crate::util::now();
        app.maybe_notify_reaction(CHAT, &message, CHAT, "😂", now);
        let shown = app.notifications.shown.last().unwrap().clone();
        assert_eq!(shown.title, "Ada Lovelace");
        assert!(
            shown
                .body
                .ends_with(" reacted 😂 to \"the engine is ready\""),
            "{}",
            shown.body
        );
        assert_eq!(shown.sound, crate::settings::NotificationSound::None);
        app.request_attention_on(&ctx, false);
        assert!(!attention_requested(&ctx), "a reaction is not a ping");
        assert_eq!(app.chats[0].unread, 0);

        app.maybe_notify_reaction(CHAT, &message, CHAT, "😂", now - 120);
        assert_eq!(
            app.notifications.shown.len(),
            1,
            "an old reaction stays quiet"
        );

        app.lock_app();
        app.maybe_notify_reaction(CHAT, &message, CHAT, "😂", now);
        let shown = app.notifications.shown.last().unwrap();
        assert_eq!(shown.title, "Zeus");
        assert_eq!(shown.body, "New reaction");
        assert_eq!(shown.picture, None);
        assert_eq!(shown.sound, crate::settings::NotificationSound::None);
    }

    #[test]
    fn reactions_in_a_muted_chat_do_not_notify() {
        let mut app = unlocked_app();
        let mut message = incoming(&mut app);
        message.from_me = true;
        app.chats[0].muted_until = Some(0);
        app.maybe_notify_reaction(CHAT, &message, CHAT, "😂", crate::util::now());
        assert!(app.notifications.shown.is_empty());
    }

    #[test]
    fn messages_do_not_notify_while_the_display_is_off() {
        let mut app = unlocked_app();
        let message = incoming(&mut app);
        app.power.set_conditions(fastframe_power::Conditions {
            display_off: true,
            ..Default::default()
        });

        app.maybe_notify(CHAT, &message);
        assert!(app.notifications.shown.is_empty());
        assert!(!app.wants_attention);

        app.power.set_conditions(Default::default());
        app.maybe_notify(CHAT, &message);
        assert_eq!(app.notifications.shown.len(), 1);
    }

    /// The open chat's messages are on screen while its window shows, even
    /// unfocused; minimized, covered or hidden with Cmd+H, nothing of the
    /// window shows, so they notify.
    #[test]
    fn the_open_chat_notifies_while_its_window_is_out_of_sight() {
        let mut app = unlocked_app();
        let message = incoming(&mut app);
        app.open_chat = Some(CHAT.into());
        app.window_focused = true;
        app.maybe_notify(CHAT, &message);
        assert!(
            app.notifications.shown.is_empty(),
            "read in the focused window"
        );

        app.window_focused = false;
        app.maybe_notify(CHAT, &message);
        if WINDOW_COVER_REPORTED {
            assert!(app.notifications.shown.is_empty(), "the window shows it");
        } else {
            // Windows never reports a covered window: unfocused, it may be
            // behind another app, so the message notifies.
            assert_eq!(app.notifications.shown.len(), 1);
            app.notifications.shown.clear();
        }

        for viewport in [
            egui::ViewportInfo {
                occluded: Some(true),
                ..Default::default()
            },
            egui::ViewportInfo {
                minimized: Some(true),
                ..Default::default()
            },
        ] {
            let ctx = egui::Context::default();
            let mut input = egui::RawInput::default();
            input.viewports.insert(egui::ViewportId::ROOT, viewport);
            let mut output = ctx.run_ui(input, |ui| app.background_frame(ui.ctx()));
            output.textures_delta.clear();
            assert!(app.window_unseen);
        }
        app.maybe_notify(CHAT, &message);
        assert_eq!(app.notifications.shown.len(), 1);

        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.background_frame(ui.ctx())
        });
        output.textures_delta.clear();
        assert!(!app.window_unseen, "back in sight");
    }

    /// The lock screen covers the chat that was open before locking, so a
    /// visible window still announces its messages, redacted, rather than
    /// dropping them as already on screen. The window is focused here, so
    /// the lock alone is what makes it notify, on every platform.
    #[test]
    fn the_open_chat_notifies_behind_the_lock_screen() {
        let mut app = unlocked_app();
        let message = incoming(&mut app);
        app.open_chat = Some(CHAT.into());
        app.window_focused = true;
        app.maybe_notify(CHAT, &message);
        assert!(app.notifications.shown.is_empty(), "the window shows it");

        app.lock_app();
        assert!(app.app_lock.is_locked());
        app.open_chat = Some(CHAT.into());
        app.window_focused = true;
        assert!(!app.window_hidden && !app.window_unseen, "still visible");
        app.maybe_notify(CHAT, &message);
        let shown = app.notifications.shown.last().expect("a notification");
        assert_eq!(shown.title, "Zeus");
        assert_eq!(shown.body, "New message");
        assert_eq!(shown.picture, None);
    }

    #[test]
    fn notifications_without_content_say_only_new_message() {
        let mut app = unlocked_app();
        let message = incoming(&mut app);
        app.chats[0].notification_sound = Some(crate::settings::NotificationSound::Alert);
        app.settings.notification_content = false;
        app.maybe_notify(CHAT, &message);
        let shown = app.notifications.shown.last().unwrap().clone();
        assert_eq!(shown.title, "Zeus");
        assert_eq!(shown.body, "New message");
        assert_eq!(shown.picture, None);
        assert_eq!(shown.sound, app.settings.message_sound);

        app.settings.notification_content = true;
        app.maybe_notify(CHAT, &message);
        let shown = app.notifications.shown.last().unwrap();
        assert_eq!(shown.title, "Ada Lovelace");
        assert_eq!(shown.body, "the engine is ready");
    }

    #[test]
    fn limited_direct_chats_notify_once_until_the_chat_is_opened() {
        let mut app = unlocked_app();
        let message = incoming(&mut app);
        app.maybe_notify(CHAT, &message);
        app.maybe_notify(CHAT, &message);
        assert_eq!(app.notifications.shown.len(), 2, "off by default");

        app.account_mut().settings.limit_notifications = crate::settings::NotificationLimit::Direct;
        app.notifications.shown.clear();
        app.maybe_notify(CHAT, &message);
        app.maybe_notify(CHAT, &message);
        assert_eq!(app.notifications.shown.len(), 1);

        app.open_chat(CHAT.into());
        app.chats[0].unread = 1;
        // Read in a visible window, a message has nothing to announce.
        app.window_hidden = false;
        app.window_focused = true;
        app.maybe_notify(CHAT, &message);
        assert_eq!(
            app.notifications.shown.len(),
            1,
            "the open chat is on screen"
        );
        app.window_hidden = true;
        app.maybe_notify(CHAT, &message);
        assert_eq!(app.notifications.shown.len(), 2, "opening reset the wait");
        app.maybe_notify(CHAT, &message);
        assert_eq!(app.notifications.shown.len(), 2);
    }

    #[test]
    fn a_chat_read_on_another_device_notifies_again() {
        let mut app = unlocked_app();
        let message = incoming(&mut app);
        app.account_mut().settings.limit_notifications = crate::settings::NotificationLimit::Direct;
        app.maybe_notify(CHAT, &message);
        app.maybe_notify(CHAT, &message);
        assert_eq!(app.notifications.shown.len(), 1);

        // An update that leaves the chat unread keeps the wait.
        let still_unread = app.chats[0].clone();
        app.handle_chat_updated(still_unread, true);
        app.maybe_notify(CHAT, &message);
        assert_eq!(app.notifications.shown.len(), 1);

        // The phone reads the chat, and the sync drops its unread count to 0.
        let mut read = app.chats[0].clone();
        read.unread = 0;
        app.handle_chat_updated(read, true);
        app.chats[0].unread = 1;
        app.maybe_notify(CHAT, &message);
        assert_eq!(
            app.notifications.shown.len(),
            2,
            "reading elsewhere reset the wait"
        );
        app.maybe_notify(CHAT, &message);
        assert_eq!(app.notifications.shown.len(), 2);
    }

    #[test]
    fn the_direct_and_group_limits_are_independent() {
        const GROUP: &str = "2@g.us";
        let mut app = unlocked_app();
        let direct = incoming(&mut app);
        let mut group_chat = Chat::new(GROUP.into(), "Engineers".into());
        group_chat.unread = 1;
        app.chats.push(group_chat);
        let group = Message {
            id: "m2".into(),
            chat: GROUP.into(),
            sender: CHAT.into(),
            ..direct.clone()
        };

        app.account_mut().settings.limit_notifications = crate::settings::NotificationLimit::Group;
        app.maybe_notify(CHAT, &direct);
        app.maybe_notify(CHAT, &direct);
        app.maybe_notify(GROUP, &group);
        app.maybe_notify(GROUP, &group);
        assert_eq!(
            app.notifications.shown.len(),
            3,
            "direct chats are unlimited, the group notified once"
        );

        app.account_mut().settings.limit_notifications = crate::settings::NotificationLimit::Direct;
        app.notifications.shown.clear();
        app.maybe_notify(GROUP, &group);
        app.maybe_notify(GROUP, &group);
        app.maybe_notify(CHAT, &direct);
        app.maybe_notify(CHAT, &direct);
        assert_eq!(app.notifications.shown.len(), 3);
    }

    #[test]
    fn mentions_and_replies_to_us_bypass_the_group_limit() {
        const GROUP: &str = "2@g.us";
        let mut app = unlocked_app();
        app.me = Some("15550001111@s.whatsapp.net".into());
        let direct = incoming(&mut app);
        let mut group_chat = Chat::new(GROUP.into(), "Engineers".into());
        group_chat.unread = 1;
        app.chats.push(group_chat);
        let plain = Message {
            id: "m2".into(),
            chat: GROUP.into(),
            sender: CHAT.into(),
            ..direct
        };
        let mut mention = plain.clone();
        mention.mentions = vec![crate::model::MentionRef {
            user: "15550001111".into(),
            id: "15550001111@s.whatsapp.net".into(),
        }];
        let mut reply = plain.clone();
        reply.quoted = Some(crate::model::Quoted {
            labelled: None,
            chat: None,
            id: "earlier".into(),
            sender: "15550001111@s.whatsapp.net".into(),
            sender_name: None,
            summary: "earlier".into(),
            mentions: Vec::new(),
        });

        app.account_mut().settings.limit_notifications = crate::settings::NotificationLimit::Group;
        app.maybe_notify(GROUP, &mention);
        app.maybe_notify(GROUP, &mention);
        app.maybe_notify(GROUP, &reply);
        assert_eq!(app.notifications.shown.len(), 3, "addressed to us");

        // They neither start nor use the wait: the first plain message
        // still notifies, and the second does not.
        app.maybe_notify(GROUP, &plain);
        app.maybe_notify(GROUP, &plain);
        assert_eq!(app.notifications.shown.len(), 4);
        app.maybe_notify(GROUP, &mention);
        assert_eq!(app.notifications.shown.len(), 5, "still addressed to us");
    }

    #[test]
    fn a_limited_chat_is_limited_while_the_app_is_locked_too() {
        let mut app = unlocked_app();
        let message = incoming(&mut app);
        app.account_mut().settings.limit_notifications = crate::settings::NotificationLimit::Direct;
        app.maybe_notify(CHAT, &message);
        app.lock_app();
        app.maybe_notify(CHAT, &message);
        assert_eq!(app.notifications.shown.len(), 1);
    }

    #[test]
    fn messages_arriving_while_locked_stay_unread() {
        let ctx = egui::Context::default();
        let mut app = app_with(settings(Some(PASSWORD)));
        app.open_chat = Some(CHAT.into());
        app.window_focused = true;
        app.background_frame(&ctx);
        let mut chat = Chat::new(CHAT.into(), "Ada".into());
        chat.unread = 1;
        app.handle_chat_updated(chat, true);
        assert_eq!(app.chat(CHAT).unwrap().unread, 1);
    }

    #[test]
    fn setting_changing_and_turning_off_the_password() {
        let ctx = egui::Context::default();
        let mut app = app_with(settings(None));
        // Changing needs a password to change.
        app.apply(Action::AppLockForm(Some(FormMode::Change)), &ctx);
        assert_eq!(app.app_lock.form, None);
        app.apply(Action::AppLockForm(Some(FormMode::Set)), &ctx);
        let form = app.app_lock.form.as_mut().unwrap();
        form.new = "first-password".into();
        form.confirm = "first-password".into();
        app.apply(Action::SubmitAppLockForm, &ctx);
        finish(&mut app, &ctx);
        assert_eq!(app.app_lock.form, None);
        let first = app.settings.app_lock_hash.clone().unwrap();
        assert!(crate::app_lock::verifies(&first, "first-password"));
        assert!(
            !app.app_lock.is_locked(),
            "setting a password does not lock"
        );

        // A second Set cannot replace it without the current password.
        app.apply(Action::AppLockForm(Some(FormMode::Set)), &ctx);
        assert_eq!(app.app_lock.form, None);

        let mut change = Form::new(FormMode::Change);
        change.current = "wrong".into();
        change.new = "second-password".into();
        change.confirm = "second-password".into();
        app.app_lock.form = Some(change.clone());
        app.apply(Action::SubmitAppLockForm, &ctx);
        finish(&mut app, &ctx);
        let form = app.app_lock.form.as_ref().unwrap();
        assert_eq!(form.error, Some(FormError::WrongCurrent));
        assert!(!form.busy);
        assert_eq!(app.settings.app_lock_hash.as_deref(), Some(first.as_str()));

        change.current = "first-password".into();
        app.app_lock.form = Some(change);
        app.apply(Action::SubmitAppLockForm, &ctx);
        finish(&mut app, &ctx);
        let second = app.settings.app_lock_hash.clone().unwrap();
        assert!(crate::app_lock::verifies(&second, "second-password"));

        // Turning off requires the password too.
        app.apply(Action::AppLockForm(Some(FormMode::TurnOff)), &ctx);
        app.app_lock.form.as_mut().unwrap().current = "first-password".into();
        app.apply(Action::SubmitAppLockForm, &ctx);
        finish(&mut app, &ctx);
        assert!(app.settings.app_lock_hash.is_some());
        app.app_lock.form.as_mut().unwrap().current = "second-password".into();
        app.apply(Action::SubmitAppLockForm, &ctx);
        finish(&mut app, &ctx);
        assert_eq!(app.settings.app_lock_hash, None);
        assert_eq!(app.app_lock.form, None);
    }

    #[test]
    fn forgetting_the_password_unlocks_only_after_unlinking() {
        let ctx = egui::Context::default();
        let mut app = app_with(settings(Some(PASSWORD)));
        app.apply(Action::ForgotAppPassword(true), &ctx);
        assert_eq!(
            app.app_lock.forgetting,
            crate::app_lock::Forgetting::Confirming
        );
        app.apply(Action::UnlinkLockedApp, &ctx);
        assert_eq!(
            app.app_lock.forgetting,
            crate::app_lock::Forgetting::Unlinking
        );
        assert!(app.app_lock.is_locked(), "still locked until unlinked");
        app.handle_link(LinkStatus::LoggedOut, true);
        assert!(!app.app_lock.is_locked());
        assert_eq!(app.settings.app_lock_hash, None);
    }

    #[test]
    fn the_lock_shortcut_needs_a_password() {
        let ctx = egui::Context::default();
        let press = |app: &mut App| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::L,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    }],
                    ..Default::default()
                },
                |ui| crate::ui::keys::handle(app, ui.ctx()),
            );
            output.textures_delta.clear();
            std::mem::take(&mut app.actions)
        };
        let mut app = unlocked_app();
        let actions = press(&mut app);
        assert!(actions.contains(&Action::LockApp), "{actions:?}");
        assert!(!actions.contains(&Action::FocusComposer));
        let mut app = app_with(settings(None));
        assert!(!press(&mut app).contains(&Action::LockApp));
    }
}

#[cfg(test)]
mod member_tag_tests {
    use super::*;
    use crate::account::Account;
    use crate::backend::{Command, Event, LinkStatus};
    use crate::group_admin::Failure;
    use crate::model::{AccountId, Action, Chat, Dialog, GroupSettings};

    const ME: &str = "15550001111@s.whatsapp.net";
    const GROUP_A: &str = "120363000000000001@g.us";
    const GROUP_B: &str = "120363000000000002@g.us";

    fn group(id: &str, name: &str, enabled: bool, own_tag: Option<&str>) -> Chat {
        let mut chat = Chat::new(id.into(), name.into());
        chat.participants = vec![ME.into(), "15550002222@s.whatsapp.net".into()];
        let mut tags = std::collections::BTreeMap::new();
        if let Some(tag) = own_tag {
            tags.insert(ME.into(), tag.into());
        }
        chat.group_settings = Some(GroupSettings {
            member_tags_enabled: enabled,
            member_tags: tags,
            ..GroupSettings::default()
        });
        chat
    }

    fn test_app() -> (tempfile::TempDir, App, std::sync::mpsc::Sender<Event>) {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, events) = App::headless(
            crate::paths::AppDirs::under(dir.path()),
            crate::settings::Settings::default(),
        );
        app.backend.record_demo_commands();
        app.me = Some(ME.into());
        app.chats = vec![
            group(GROUP_A, "Club", true, Some("Coach")),
            group(GROUP_B, "Team", true, None),
        ];
        (dir, app, events)
    }

    #[test]
    fn member_tag_dialog_is_scoped_to_account_and_group() {
        let (_dir, mut app, events_1) = test_app();
        let ctx = egui::Context::default();

        // Add a second account with the same group id to verify cross-account isolation.
        let (mut second, _events_2) = Account::detached(
            &app.dirs,
            AccountId::from("2"),
            crate::settings::AccountSettings::default(),
        )
        .unwrap();
        second.backend.record_demo_commands();
        second.me = Some(ME.into());
        second.chats = vec![group(GROUP_A, "Club (Work)", true, Some("Lead"))];
        app.accounts.push(second);

        // Opening for Group A prefills Group A's tag; opening for Group B replaces it cleanly.
        app.apply(Action::ShowDialog(Dialog::MemberTag(GROUP_A.into())), &ctx);
        assert_eq!(app.dialog, Some(Dialog::MemberTag(GROUP_A.into())));
        assert_eq!(
            app.member_tag_draft.as_ref().map(|d| (&d.chat, &d.text)),
            Some((&GROUP_A.to_owned(), &"Coach".to_owned()))
        );
        app.apply(Action::ShowDialog(Dialog::MemberTag(GROUP_B.into())), &ctx);
        assert_eq!(app.dialog, Some(Dialog::MemberTag(GROUP_B.into())));
        assert_eq!(
            app.member_tag_draft.as_ref().map(|d| (&d.chat, &d.text)),
            Some((&GROUP_B.to_owned(), &String::new()))
        );

        // Start a save on Account 1, then switch to Account 2.
        app.apply(
            Action::SetMemberTag {
                chat: GROUP_B.into(),
                tag: Some("Keeper".into()),
            },
            &ctx,
        );
        assert!(app.accounts[0].member_tag_saving.contains(GROUP_B));
        app.apply(Action::SwitchAccount(AccountId::from("2")), &ctx);
        assert_eq!(
            app.dialog, None,
            "switching accounts closes Account 1's dialog"
        );
        assert!(
            !app.member_tag_saving.contains(GROUP_B),
            "Account 2 has isolated pending state"
        );

        // Open Account 2's dialog on GROUP_A; a completion event from hidden Account 1
        // must clear Account 1's pending set without touching Account 2's dialog or toasts.
        app.apply(Action::ShowDialog(Dialog::MemberTag(GROUP_A.into())), &ctx);
        assert_eq!(
            app.member_tag_draft.as_ref().map(|d| d.text.as_str()),
            Some("Lead")
        );
        let toasts_before = app.toasts.len();
        events_1
            .send(Event::MemberTagSaved {
                chat: GROUP_B.into(),
                tag: Some("Keeper".into()),
                result: Ok(()),
            })
            .unwrap();
        app.handle_events();
        assert!(!app.accounts[0].member_tag_saving.contains(GROUP_B));
        assert_eq!(app.dialog, Some(Dialog::MemberTag(GROUP_A.into())));
        assert_eq!(app.toasts.len(), toasts_before);
    }

    #[test]
    fn member_tag_save_success_and_error_lifecycle() {
        let (_dir, mut app, events) = test_app();
        let ctx = egui::Context::default();

        app.apply(Action::ShowDialog(Dialog::MemberTag(GROUP_B.into())), &ctx);
        app.member_tag_draft.as_mut().unwrap().text = "Goalkeeper".into();
        app.apply(
            Action::SetMemberTag {
                chat: GROUP_B.into(),
                tag: Some("Goalkeeper".into()),
            },
            &ctx,
        );
        assert!(app.member_tag_saving.contains(GROUP_B));
        assert!(app.backend.take_demo_commands().iter().any(|cmd| matches!(
            cmd,
            Command::SetMemberTag { chat, tag: Some(tag) } if chat == GROUP_B && tag == "Goalkeeper"
        )));

        // Failure keeps the dialog open with inline error and preserves the draft.
        events
            .send(Event::MemberTagSaved {
                chat: GROUP_B.into(),
                tag: Some("Goalkeeper".into()),
                result: Err(Failure::Offline),
            })
            .unwrap();
        app.handle_events();
        assert!(!app.member_tag_saving.contains(GROUP_B));
        assert_eq!(app.dialog, Some(Dialog::MemberTag(GROUP_B.into())));
        let draft = app.member_tag_draft.as_ref().unwrap();
        assert_eq!(draft.text, "Goalkeeper");
        assert!(
            draft
                .error
                .as_deref()
                .is_some_and(|e| e.contains("Connect"))
        );

        // Retrying and succeeding closes the dialog, clears the draft, and toasts.
        app.apply(
            Action::SetMemberTag {
                chat: GROUP_B.into(),
                tag: Some("Goalkeeper".into()),
            },
            &ctx,
        );
        assert!(app.backend.take_demo_commands().iter().any(|cmd| matches!(
            cmd,
            Command::SetMemberTag { chat, tag: Some(tag) } if chat == GROUP_B && tag == "Goalkeeper"
        )));
        events
            .send(Event::MemberTagSaved {
                chat: GROUP_B.into(),
                tag: Some("Goalkeeper".into()),
                result: Ok(()),
            })
            .unwrap();
        app.handle_events();
        assert_eq!(app.dialog, None);
        assert_eq!(app.member_tag_draft, None);
        assert!(
            app.toasts
                .iter()
                .any(|toast| toast.message == "Member tag saved")
        );

        // Invalid input is rejected before reaching the backend.
        app.apply(Action::ShowDialog(Dialog::MemberTag(GROUP_A.into())), &ctx);
        app.apply(
            Action::SetMemberTag {
                chat: GROUP_A.into(),
                tag: Some("https://example.com".into()),
            },
            &ctx,
        );
        assert!(
            !app.backend
                .take_demo_commands()
                .iter()
                .any(|cmd| matches!(cmd, Command::SetMemberTag { .. }))
        );
        assert!(!app.member_tag_saving.contains(GROUP_A));
        assert!(app.member_tag_draft.as_ref().unwrap().error.is_some());
    }

    #[test]
    fn member_tag_dialog_closes_when_group_becomes_ineligible() {
        let (_dir, mut app, events) = test_app();
        let ctx = egui::Context::default();

        // Disabled group cannot open the dialog at all.
        app.chats[1]
            .group_settings
            .as_mut()
            .unwrap()
            .member_tags_enabled = false;
        app.apply(Action::ShowDialog(Dialog::MemberTag(GROUP_B.into())), &ctx);
        assert_eq!(app.dialog, None);

        // Open for GROUP_A, then receive an update disabling member tags -> closes dialog.
        app.apply(Action::ShowDialog(Dialog::MemberTag(GROUP_A.into())), &ctx);
        assert_eq!(app.dialog, Some(Dialog::MemberTag(GROUP_A.into())));
        let disabled = group(GROUP_A, "Club", false, None);
        events.send(Event::ChatUpdated(Box::new(disabled))).unwrap();
        app.handle_events();
        assert_eq!(app.dialog, None);
        assert_eq!(app.member_tag_draft, None);

        // Re-enable, open again, then log out -> closes dialog and clears pending state.
        app.chats[0]
            .group_settings
            .as_mut()
            .unwrap()
            .member_tags_enabled = true;
        app.apply(Action::ShowDialog(Dialog::MemberTag(GROUP_A.into())), &ctx);
        app.member_tag_saving.insert(GROUP_A.into());
        app.handle_link(LinkStatus::LoggedOut, true);
        assert_eq!(app.dialog, None);
        assert_eq!(app.member_tag_draft, None);
        assert!(app.member_tag_saving.is_empty());
    }
}
