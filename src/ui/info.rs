//! The info panel over the open chat: a contact's, group's or channel's
//! picture, name and actions, its members, and the pictures, videos,
//! documents and links shared in it. It is a rounded card anchored to the
//! right of the conversation, with the same gutter, corners, outline and
//! header line as the chat. It slides in from that edge and fades with the
//! theme's motion, over the chat, and does not resize the window or narrow
//! the conversation. In the narrow window mode it is a page of its own over
//! the chat, with Back.

use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Rect, Sense, Stroke, Vec2,
};
use egui::{pos2, vec2};

use super::widgets::FrostedPopup;
use crate::app::{App, InfoFocus};
use crate::model::{Action, ChatMedia, Content, Dialog, InfoView, MediaTab, Message};
use crate::theme::{self, Icon, Palette};

use super::focus::{Stop, TabStop};
use super::pane;
use super::widgets;

/// The panel's side margin.
const MARGIN: f32 = 22.0;
/// Space between the cells of the picture grid and strip.
const GAP: f32 = 4.0;
/// Space between the overview's sections, which no rule divides.
const SECTION_GAP: f32 = 28.0;
/// A document or link row.
const ROW_HEIGHT: f32 = 72.0;
/// A member's row.
const MEMBER_HEIGHT: f32 = 56.0;
/// An action tile under the name.
const TILE_HEIGHT: f32 = 62.0;
/// The card's width.
/// The members shown without a search field above them.
const SEARCH_FROM: usize = 8;
/// The members listed before "Show all".
const MEMBERS_SHOWN: usize = 10;
/// The panel's Tab stops after its close button, in reading order: the
/// group photo, the rename pencil, the name editor's check, the action
/// buttons, the media row, the group's permissions row, Add members, the
/// invite link's buttons, the media view's tabs (or the permission
/// switches), Leave, and Try again; a person's groups in common come last, one
/// stop per row.
const PHOTO_STOP: u8 = 0;
const PENCIL_STOP: u8 = 1;
const NAME_CHECK_STOP: u8 = 2;
const ACTION_STOP: u8 = 3;
pub const MEDIA_ROW_STOP: u8 = 10;
const PERMISSIONS_STOP: u8 = 11;
const ADD_MEMBERS_STOP: u8 = 12;
const COPY_LINK_STOP: u8 = 13;
const RESET_LINK_STOP: u8 = 14;
const MEMBER_TAG_STOP: u8 = 15;
const TAB_STOP: u8 = 20;
const LEAVE_STOP: u8 = 30;
const RETRY_STOP: u8 = 31;
const MEMBERS_STOP: u8 = 32;
const BLOCK_STOP: u8 = 33;
const TIMER_STOP: u8 = 34;
const GROUPS_STOP: u8 = 40;

/// The media view's title, and the overview row that opens it.
fn media_title(app: &App) -> String {
    crate::i18n::gettext(app.locale, "Media, links and docs").into_owned()
}

/// The texture name a listed picture's preview is drawn under: the panel's
/// own, so freeing it when the panel closes leaves the bubbles' alone.
pub(crate) fn thumbnail_uri(chat: &str, id: &str) -> String {
    format!(
        "bytes://info-{}-{}",
        chat.chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>(),
        id
    )
}

/// Marks that the panel has shown large portraits since it last closed.
fn portrait_id() -> egui::Id {
    egui::Id::new("info-portrait-shown")
}

/// Frees the pictures the panel no longer lists. Called on every frame,
/// the lock and login screens included, so a closed panel's pictures do
/// not wait for the chats to be drawn again.
pub fn release_thumbnails(app: &mut App, ctx: &egui::Context) {
    for uri in std::mem::take(&mut app.info_released) {
        app.info_textures.remove(&uri);
        crate::image_cache::forget(ctx, &uri);
    }
}

/// Draws the panel as a card over the right of the chat when the window is
/// wide, and returns the rect of the chat it covers as a page of its own,
/// for [`show_overlay`], when the window is narrow. The card is an overlay:
/// it does not take a column, so the conversation under it keeps its width.
pub fn show(app: &mut App, ui: &mut egui::Ui) -> Option<Rect> {
    let region = ui.available_rect_before_wrap();
    show_in(app, ui, region)
}

/// [`show`] at a `region` captured before the conversation is laid out, so
/// the card can be drawn after that conversation and still sit on its right.
pub(super) fn show_in(app: &mut App, ui: &mut egui::Ui, region: Rect) -> Option<Rect> {
    let ctx = ui.ctx().clone();
    let visible = app.info_visible();
    // A narrow window shows the panel as a page over the chat. A wider one
    // keeps the card over the conversation, whether or not a column would
    // have fitted beside it.
    let narrow = super::narrow(&ctx);
    // Rests at 0 while the card is away, so opening springs in from the
    // right instead of appearing already there. `spring_to` starts at its
    // target the first frame an id is seen.
    let seconds = if visible && !narrow {
        theme::MOTION_PANEL
    } else {
        theme::MOTION_PANEL * theme::CLOSE
    };
    let open = theme::animate(&ctx, slide_id(), visible && !narrow, seconds);
    if !visible {
        ctx.data_mut(|data| {
            data.remove::<bool>(docked_id());
            data.remove::<Navigation>(navigation_id());
            data.remove::<f32>(tab_slide_id());
            data.remove::<(String, String)>(member_filter_id());
            data.remove::<String>(members_open_id());
        });
        // The thumbnails go with the panel, not with the resident window.
        for uri in std::mem::take(&mut app.info_textures) {
            crate::image_cache::forget(&ctx, &uri);
        }
        // So do the large portraits, once, as the panel closes.
        if ctx.data_mut(|data| data.remove_temp::<bool>(portrait_id()).is_some()) {
            for path in app.avatars_full.values().flatten() {
                crate::avatars::forget(&ctx, path);
            }
        }
        return None;
    }
    ctx.data_mut(|data| data.insert_temp(portrait_id(), true));
    if narrow {
        // A page replaces the card, so the card does not linger under it.
        super::closing::forget(&ctx, card_layer());
        return Some(region);
    }
    // A card replaces the page, so the page does not linger.
    super::closing::forget(
        &ctx,
        egui::LayerId::new(egui::Order::Foreground, egui::Id::new(OVERLAY)),
    );
    side_card(app, ui, region, open);
    ctx.data_mut(|data| data.insert_temp(docked_id(), true));
    None
}

/// The panel as a page over the whole conversation in a narrow window.
pub fn show_overlay(app: &mut App, ctx: &egui::Context, region: Rect) {
    let width = region.width();
    pane::overlay(app, ctx, OVERLAY, width, region, |app, ui| {
        contents(app, ui, true, false)
    });
    ctx.data_mut(|data| data.insert_temp(docked_id(), false));
}

const OVERLAY: &str = "chat-info-overlay";

/// Whether the panel was a card over the chat (`true`) or a page over it
/// (`false`) this frame, for interaction tests.
pub fn docked_id() -> egui::Id {
    egui::Id::new("chat-info-docked")
}

/// How far the card has slid in from the right, 0 off to the side and 1 at rest.
fn slide_id() -> egui::Id {
    egui::Id::new("chat-info-slide")
}

/// The layer the card draws on, above the conversation it covers, so it can
/// leave the way it came.
fn card_layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Foreground, egui::Id::new("chat-info-card"))
}

/// The layers the panel draws on: the card, and the page of a narrow window.
pub(super) fn layers() -> [egui::LayerId; 2] {
    [
        card_layer(),
        egui::LayerId::new(egui::Order::Foreground, egui::Id::new(OVERLAY)),
    ]
}

/// The chat whose whole member list is open.
fn members_open_id() -> egui::Id {
    egui::Id::new("chat-info-members-open")
}

/// What is typed in the member search, for the chat shown.
pub(crate) fn member_filter_id() -> egui::Id {
    egui::Id::new("chat-info-member-filter")
}

/// The card over the right of `region`, `open` of the way in from that edge
/// (0 off to the right, 1 at rest): [`pane::side_card`], which the search
/// opens in too.
fn side_card(app: &mut App, ui: &mut egui::Ui, region: Rect, open: f32) {
    let ctx = ui.ctx().clone();
    pane::side_card(app, &ctx, card_layer(), region, open, |app, ui| {
        contents(app, ui, false, true)
    });
}

/// What a tile, a field or a tab sits on: the faint tint of the text the
/// chat list's search field and filters use, a little stronger under the
/// pointer.
fn tile_fill(palette: &Palette, hover: f32) -> Color32 {
    palette.tint(theme::TINT_FIELD + theme::TINT_HOVER * hover)
}

/// The panel's contents. Over the conversation (`overlay`) an item that goes
/// to a message closes the panel, so the message can be seen. As a `card`
/// the header ends in a close button, as the chat's own header does.
fn contents(app: &mut App, ui: &mut egui::Ui, overlay: bool, card: bool) {
    let (chat, view) = match &app.info {
        Some(info) => (info.chat.clone(), info.view),
        None => return,
    };
    let ctx = ui.ctx().clone();
    if !matches!(view, InfoView::Media(_)) {
        ctx.data_mut(|data| data.remove::<f32>(tab_slide_id()));
    }
    let nav = navigate(&ctx, &chat, view);
    let full = ui.available_rect_before_wrap();
    let clip = ui.clip_rect();
    if let Some((from, remaining, pop)) = nav {
        // The page being left stays where it was and cannot be pressed: what
        // it asks for is dropped, and it does not take the keyboard focus.
        let (outgoing, incoming) = if pop {
            (PAGE_SHIFT, -PAGE_BACK_SHIFT)
        } else {
            (-PAGE_BACK_SHIFT, PAGE_SHIFT)
        };
        let t = 1.0 - remaining;
        let actions = app.actions.len();
        let focus = app.info_focus;
        let mut old = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("info-page-out")
                .max_rect(full.translate(vec2(outgoing * t, 0.0)))
                .layout(*ui.layout()),
        );
        old.set_clip_rect(clip);
        old.multiply_opacity(1.0 - t);
        page(app, &mut old, &chat, from, overlay, card);
        app.actions.truncate(actions);
        app.info_focus = focus;
        let shift = incoming * remaining;
        let mut new = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("info-page")
                .max_rect(full.translate(vec2(shift, 0.0)))
                .layout(*ui.layout()),
        );
        new.set_clip_rect(clip);
        new.multiply_opacity(t);
        page(app, &mut new, &chat, view, overlay, card);
        ui.allocate_rect(new.min_rect().translate(vec2(-shift, 0.0)), Sense::hover());
        return;
    }
    let mut new = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("info-page")
            .max_rect(full)
            .layout(*ui.layout()),
    );
    page(app, &mut new, &chat, view, overlay, card);
    ui.allocate_rect(new.min_rect(), Sense::hover());
}

/// How far, in points, a page pushed in comes from the right and a page
/// popped away leaves to it, and how far the page beneath slides back.
const PAGE_SHIFT: f32 = 32.0;
const PAGE_BACK_SHIFT: f32 = 16.0;
/// The spring a page is pushed or popped on: critically damped, so it never
/// passes its place, and a reversal mid-way carries on from where it is.
const PAGE_SPRING: crate::motion::Spring = crate::motion::Spring::new(0.35, 0.0);

/// The navigation between pages, kept while the panel shows.
#[derive(Clone, Debug)]
struct Navigation {
    chat: String,
    shown: InfoView,
    /// The page being left, while it still shows.
    from: Option<InfoView>,
    /// How much of the way is left, 1 at the start and 0 at the end.
    remaining: f32,
    velocity: f32,
}

fn navigation_id() -> egui::Id {
    egui::Id::new("chat-info-navigation")
}

/// The share of the media page's tabs the content has slid to, in tab order.
fn tab_slide_id() -> egui::Id {
    egui::Id::new("chat-info-tab-slide")
}

fn same_page(a: InfoView, b: InfoView) -> bool {
    std::mem::discriminant(&a) == std::mem::discriminant(&b)
}

/// Advances the push or pop to `view`. Returns the page being left, how
/// much of the way is left and whether it is a pop (back toward the
/// overview), or `None` when one page shows alone: always so while a
/// screen reader is attached. Going back mid-way turns the motion around
/// from where it is.
fn navigate(ctx: &egui::Context, chat: &str, view: InfoView) -> Option<(InfoView, f32, bool)> {
    let id = navigation_id();
    let mut nav = ctx
        .data(|data| data.get_temp::<Navigation>(id))
        .filter(|nav| nav.chat == chat)
        .unwrap_or_else(|| Navigation {
            chat: chat.to_owned(),
            shown: view,
            from: None,
            remaining: 0.0,
            velocity: 0.0,
        });
    if crate::motion::reduced(ctx) {
        nav.from = None;
    } else if !same_page(nav.shown, view) {
        match nav.from {
            Some(from) if same_page(from, view) => {
                nav.from = Some(nav.shown);
                nav.remaining = 1.0 - nav.remaining;
                nav.velocity = -nav.velocity;
            }
            _ => {
                nav.from = Some(nav.shown);
                nav.remaining = 1.0;
                nav.velocity = 0.0;
            }
        }
    }
    nav.shown = view;
    let mut out = None;
    if let Some(from) = nav.from {
        let dt = f64::from(ctx.input(|input| input.stable_dt).min(0.05));
        (nav.remaining, nav.velocity) = PAGE_SPRING.advance(nav.remaining, nav.velocity, dt);
        if nav.remaining.abs() < 0.002 && nav.velocity.abs() < 0.02 {
            nav.from = None;
        } else {
            out = Some((
                from,
                nav.remaining.clamp(0.0, 1.0),
                matches!(view, InfoView::Overview),
            ));
            crate::motion::request_frame(ctx);
        }
    }
    ctx.data_mut(|data| data.insert_temp(id, nav));
    out
}

/// One page of the panel.
fn page(app: &mut App, ui: &mut egui::Ui, chat: &str, view: InfoView, overlay: bool, card: bool) {
    match view {
        InfoView::Overview => overview(app, ui, chat, overlay, card),
        // A locked chat's media is never drawn: the overview shows instead.
        InfoView::Media(_) if !app.info_media_allowed() => {
            app.actions.push(Action::ShowInfo(InfoView::Overview));
            overview(app, ui, chat, overlay, card);
        }
        InfoView::Media(tab) => media_view(app, ui, chat, tab, overlay, card),
        // Only the group's admins see its permissions.
        InfoView::Permissions
            if !app
                .chat(chat)
                .is_some_and(crate::model::Chat::can_manage_group) =>
        {
            app.actions.push(Action::ShowInfo(InfoView::Overview));
            overview(app, ui, chat, overlay, card);
        }
        InfoView::Permissions => permissions_view(app, ui, chat, card),
    }
}

/// A button in the header, on round glass on a vibrant window, as the chat
/// header's buttons are.
fn header_button(ui: &mut egui::Ui, palette: &Palette, icon: Icon, label: &str) -> egui::Response {
    let glass = ui.painter().add(egui::Shape::Noop);
    let button = theme::icon_button(ui, icon, 18.0, palette.secondary, palette.text, label);
    if palette.vibrant() {
        ui.painter().set(
            glass,
            super::conversation::glass_button(palette, button.rect),
        );
    }
    button
}

/// The header, on the chat header's line: an optional `back` button at the
/// left, the title, and on a card a close button at the right, where the
/// chat header has its own. `focus` says whether the keyboard moves to the
/// first button this frame.
fn header(
    app: &mut App,
    ui: &mut egui::Ui,
    back: Option<(Icon, &str, Action)>,
    title: &str,
    focus: bool,
    card: bool,
) {
    let palette = app.palette;
    // As the chat header: dropped to the chat list's title line beside it,
    // with the same room around its buttons.
    let margin = if card {
        pane::card_header_margin(if back.is_some() { 14 } else { MARGIN as i8 })
    } else {
        pane::header_margin(ui.ctx())
    };
    let mut first = true;
    Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(if card {
                super::conversation::HEADER_ROW
            } else {
                32.0
            });
            if let Some((icon, label, action)) = back {
                let button = header_button(ui, &palette, icon, label).tab_stop(Stop::InfoClose);
                first = false;
                if focus {
                    button.request_focus();
                }
                if button.clicked() {
                    app.actions.push(action);
                }
                ui.add_space(if palette.vibrant() && card { 10.0 } else { 6.0 });
            }
            theme::text(
                ui,
                title,
                theme::semibold(if card { 17.0 } else { 16.0 }),
                palette.text,
            );
            if card {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if palette.vibrant() {
                        ui.add_space(super::conversation::BUTTON_GAP / 2.0);
                    }
                    let close = crate::i18n::gettext(app.locale, "Close");
                    let mut button = header_button(ui, &palette, Icon::X, &close);
                    if first {
                        button = button.tab_stop(Stop::InfoClose);
                        if focus {
                            button.request_focus();
                        }
                    }
                    if button.clicked() {
                        app.actions.push(Action::CloseInfo);
                    }
                });
            }
        });
    });
}

/// A section's title over the overview: the chat list's weight, with a
/// count after it when there is one.
fn section_title(ui: &mut egui::Ui, palette: &Palette, title: &str, count: Option<String>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        theme::text(ui, title, theme::semibold(theme::TEXT_BODY), palette.text);
        if let Some(count) = count {
            theme::text(ui, count, theme::regular(theme::TEXT_CONTROL), palette.dim);
        }
    });
    ui.add_space(8.0);
}

/// What the overview shows of the chat, read once per frame from the chat
/// list without copying its member list.
struct Shown {
    id: String,
    /// The name the chat list shows.
    name: String,
    /// The group's subject as the phone named it, for the rename editor.
    subject: String,
    subject_known: bool,
    has_chat: bool,
    group: bool,
    channel: bool,
    phone: Option<String>,
    /// Whether the chat's header would offer to call it.
    callable: bool,
    members: usize,
    can_leave: bool,
    can_edit_info: bool,
    can_add: bool,
    can_share_link: bool,
    can_manage: bool,
    can_edit_member_tag: bool,
    own_member_tag: Option<String>,
    muted_until: Option<i64>,
    muted: bool,
    /// A group's description, when it has one.
    description: Option<String>,
    /// The disappearing-message timer line, when the timer is known.
    timer: Option<String>,
    timer_seconds: Option<u32>,
    /// The reader left this chat.
    left: bool,
}

impl Shown {
    fn of(app: &App, id: &str) -> Self {
        // Group members may not have an existing chat.
        let fallback;
        let (chat, has_chat) = match app.chat(id) {
            Some(chat) => (chat, true),
            None => {
                fallback = crate::model::Chat::new(id.to_owned(), app.display_name(id));
                (&fallback, false)
            }
        };
        let ours = app.our_ids();
        Self {
            id: chat.id.clone(),
            name: app.chat_title(chat),
            subject: chat.name.clone(),
            subject_known: chat.group_subject_known,
            has_chat,
            group: chat.is_group(),
            channel: chat.is_channel(),
            phone: chat.phone().map(str::to_owned),
            callable: super::conversation::callable(chat, app.me.as_deref()),
            members: chat.participants.len(),
            can_leave: chat.can_leave(&ours),
            can_edit_info: chat.can_edit_info(),
            can_add: chat.can_add_members(),
            can_share_link: chat.can_share_invite_link(),
            can_manage: chat.can_manage_group(),
            can_edit_member_tag: chat.can_edit_member_tag(&ours),
            own_member_tag: chat.own_member_tag(&ours).map(str::to_owned),
            muted_until: chat.muted_until,
            muted: chat.muted(crate::util::now()),
            description: chat
                .group_description
                .clone()
                .filter(|text| chat.is_group() && !text.trim().is_empty()),
            timer: crate::util::disappearing_line(app.locale, chat.ephemeral_expiration),
            timer_seconds: chat.ephemeral_expiration,
            left: chat.left,
        }
    }
}

/// The chat's picture, name, details, actions and members.
fn overview(app: &mut App, ui: &mut egui::Ui, id: &str, overlay: bool, card: bool) {
    let shown = Shown::of(app, id);
    let title = if shown.group {
        crate::i18n::gettext(app.locale, "Group info")
    } else if shown.channel {
        crate::i18n::gettext(app.locale, "Channel info")
    } else {
        crate::i18n::gettext(app.locale, "Contact info")
    };
    // As a page of its own, the panel goes back to the chat it covers; a
    // card closes from the right of its header instead.
    let back = crate::i18n::gettext(app.locale, "Back");
    let leading = (!card).then(|| (Icon::ChevronLeft, back.as_ref(), Action::CloseInfo));
    header(app, ui, leading, &title, false, card);
    egui::ScrollArea::vertical()
        .id_salt(("chat-info", id))
        .auto_shrink([false, false])
        .max_height(ui.available_height())
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin {
                    left: MARGIN as i8,
                    right: MARGIN as i8,
                    top: 8,
                    bottom: 20,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    identity(app, ui, &shown, overlay);
                });
        });
}

/// The picture, name, details, actions and members, top to bottom.
fn identity(app: &mut App, ui: &mut egui::Ui, shown: &Shown, overlay: bool) {
    let palette = app.palette;
    let id = shown.id.as_str();
    let name = shown.name.as_str();
    // A portrait over the name, as on the phone, small enough that the
    // actions and the first section show under it.
    let photo = (ui.available_width() * 0.36).clamp(96.0, 120.0);
    let picture = app.avatar_full(id).or_else(|| app.avatar(id));
    let mine = app.me.as_deref() == Some(id);
    let editable = shown.phone.is_some() && !mine;
    // Saving or cancelling leaves the editor buffer checked out.
    let mut editing = app.contact_edit.take().filter(|_| editable);
    let mut saved = None;
    let mut leave = false;
    // A group's name and photo, when WhatsApp lets us change them. Nothing is
    // offered while a change is on its way.
    let saving = app.group_saving.contains(id);
    let group_editable = shown.can_edit_info && !saving;
    let mut renaming = app.group_name_edit.take().filter(|_| group_editable);
    let mut group_action = None;
    ui.vertical_centered(|ui| {
        if group_editable {
            group_action = group_photo(app, ui, name, id, photo, picture.as_deref());
        } else {
            widgets::avatar(ui, &palette, name, id, photo, picture.as_deref());
        }
        ui.add_space(8.0);
        if let Some(draft) = renaming.as_mut() {
            match group_name_field(app, ui, draft) {
                Some(true) => {
                    let typed = draft.trim();
                    // An empty or unchanged name closes the editor and sends nothing.
                    group_action = Some(if typed.is_empty() || typed == shown.subject {
                        Action::CloseGroupName
                    } else {
                        Action::SetGroupName {
                            chat: id.to_owned(),
                            name: typed.to_owned(),
                        }
                    });
                }
                Some(false) => group_action = Some(Action::CloseGroupName),
                None => {}
            }
        } else if group_editable {
            let edit = crate::i18n::gettext(app.locale, "Edit group name");
            // Center the name and its pencil together.
            let button = 15.0 + 12.0;
            let spacing = ui.spacing().item_spacing.x;
            let available = ui.available_width();
            let text_width = widgets::line(
                ui,
                name,
                theme::bold(theme::TEXT_TITLE),
                palette.text,
                (available - button - spacing).max(40.0),
                1,
            )
            .size()
            .x;
            ui.horizontal(|ui| {
                ui.add_space(((available - text_width - spacing - button) / 2.0).max(0.0));
                ui.allocate_ui(vec2(text_width + 1.0, 30.0), |ui| {
                    widgets::selectable_rich_text(
                        ui,
                        name,
                        theme::bold(theme::TEXT_TITLE),
                        palette.text,
                    );
                });
                let pencil = theme::icon_button(
                    ui,
                    Icon::Pencil,
                    15.0,
                    palette.secondary,
                    palette.text,
                    &edit,
                )
                .tab_stop(Stop::InfoControl(PENCIL_STOP));
                ui.ctx()
                    .data_mut(|data| data.insert_temp(group_name_button_id(), pencil.rect));
                if pencil.clicked() {
                    // The field appears next frame; egui keeps a focus
                    // request that long.
                    ui.memory_mut(|memory| memory.request_focus(group_name_field_id()));
                    // An unnamed group starts empty rather than from its
                    // members' summary, the title `chat_title` falls back to.
                    let unnamed = shown.subject.trim().is_empty()
                        || (shown.subject == "Group" && !shown.subject_known);
                    group_action = Some(Action::EditGroupName(if unnamed {
                        String::new()
                    } else {
                        shown.subject.clone()
                    }));
                }
            });
        } else if let Some((first, last)) = editing.as_mut() {
            let mut submit = false;
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - 288.0).max(0.0) / 2.0);
                let name_field = |ui: &mut egui::Ui, buffer: &mut String, salt: &str, hint| {
                    let format = egui::TextFormat::simple(
                        theme::semibold(theme::TEXT_SECTION),
                        palette.text,
                    );
                    let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap: f32| {
                        crate::bidi::layout_field(ui, text.as_str(), &format, wrap)
                    };
                    let align = if crate::bidi::base_rtl(buffer) {
                        Align::RIGHT
                    } else {
                        Align::LEFT
                    };
                    let field = Frame::new()
                        .fill(palette.surface)
                        .corner_radius(CornerRadius::same(theme::RADIUS))
                        .inner_margin(Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(buffer)
                                    .id(egui::Id::new(salt))
                                    .hint_text(
                                        egui::RichText::new(hint)
                                            .color(palette.dim)
                                            .font(theme::semibold(theme::TEXT_SECTION)),
                                    )
                                    .font(theme::semibold(theme::TEXT_SECTION))
                                    .text_color(palette.text)
                                    .frame(Frame::NONE)
                                    .desired_width(108.0)
                                    .horizontal_align(align)
                                    .layouter(&mut layouter),
                            )
                        });
                    theme::focus_outline(
                        ui,
                        field.inner.id,
                        field.response.rect,
                        f32::from(theme::RADIUS),
                    );
                    field.inner
                };
                let first_field = name_field(ui, first, "contact-first", "First name");
                let last_field = name_field(ui, last, "contact-last", "Surname");
                if ui.memory(|memory| memory.focused().is_none()) {
                    first_field.request_focus();
                }
                submit = (first_field.lost_focus() || last_field.lost_focus())
                    && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if theme::icon_button(
                    ui,
                    Icon::Check,
                    18.0,
                    palette.secondary,
                    palette.accent,
                    "Save name (Enter)",
                )
                .tab_stop(Stop::InfoControl(NAME_CHECK_STOP))
                .clicked()
                {
                    submit = true;
                }
            });
            if submit && !(first.trim().is_empty() && last.trim().is_empty()) {
                saved = Some((first.trim().to_owned(), last.trim().to_owned()));
            }
        } else {
            widgets::selectable_rich_text(ui, name, theme::bold(theme::TEXT_TITLE), palette.text);
        }
        // The number copies whole on a double-click rather than selecting a
        // word of it.
        if let Some(phone) = &shown.phone {
            let number = ui
                .add(
                    egui::Label::new(
                        egui::RichText::new(crate::util::phone(phone))
                            .font(theme::regular(theme::TEXT_BODY))
                            .color(palette.secondary),
                    )
                    .selectable(false)
                    .sense(Sense::click()),
                )
                .on_hover_text(crate::i18n::gettext(app.locale, "Double-click to copy"));
            if number.double_clicked() {
                app.actions.push(Action::CopyText(format!("+{phone}")));
            }
        }
        if saving {
            theme::text(
                ui,
                crate::i18n::gettext(app.locale, "Saving…"),
                theme::regular(theme::TEXT_CAPTION),
                palette.dim,
            );
        }
        if shown.group && shown.members > 0 {
            theme::text(
                ui,
                crate::i18n::ngettext(app.locale, "{} member", "{} members", shown.members as u32)
                    .replace("{}", &shown.members.to_string()),
                theme::regular(theme::TEXT_BODY),
                palette.secondary,
            );
        }
        if let Some(presence) = app.presence.get(id) {
            let status = if presence.online {
                "online".to_owned()
            } else if let Some(seen) = presence.last_seen {
                crate::util::last_seen(app.locale, seen)
            } else {
                String::new()
            };
            if !status.is_empty() {
                theme::text(ui, status, theme::regular(theme::TEXT_CAPTION), palette.dim);
            }
        }
        if let Some(until) = shown.muted_until {
            theme::text(
                ui,
                if until == 0 {
                    "Muted".to_owned()
                } else {
                    format!("Muted until {}", crate::util::chat_stamp(app.locale, until))
                },
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
            );
        }
        // The chat's disappearing-message timer. A timer WhatsApp turned off
        // reads as "Off", which is a fact; a chat whose timer nobody has
        // mentioned draws nothing unless it can be changed, rather than
        // guessing. A known timer stays visible when the group's permissions
        // make it read-only. Recorded every frame so a hidden row cannot
        // leave the previous chat's value behind.
        let eligible = shown.has_chat && !shown.channel && !shown.left;
        let changeable = eligible && (!shown.group || shown.can_edit_info);
        let showable = eligible && (changeable || shown.timer.is_some());
        let label = shown.timer.clone().unwrap_or_else(|| {
            crate::i18n::gettext(app.locale, "Disappearing messages").into_owned()
        });
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                super::dialogs::disappearing_timer_id(),
                showable.then(|| super::dialogs::TimerRow {
                    text: label.clone(),
                    rect: Rect::NOTHING,
                }),
            )
        });
        if showable {
            let text = label.as_str();
            // A hover highlight painted under the row: the placeholder is
            // added first and filled in once the row's rect is known.
            let painter = ui.painter().clone();
            let highlight = painter.add(egui::Shape::Noop);
            let drawn = super::dialogs::disappearing_timer_row(ui, &palette, text);
            ui.ctx().data_mut(|data| {
                data.insert_temp(super::dialogs::disappearing_timer_id(), Some(drawn.clone()))
            });
            let saving = app.timer_saving.contains(id);
            let can_change = changeable && !saving;
            let area = drawn.rect.expand2(vec2(8.0, 4.0));
            let response = ui.interact(
                area,
                egui::Id::new(("disappearing-timer-control", id)),
                if can_change {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let response = if can_change {
                response.tab_stop(Stop::InfoControl(TIMER_STOP))
            } else {
                response
            };
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, can_change, text)
            });
            theme::reveal_focus(&response);
            theme::focus_outline(ui, response.id, area, f32::from(theme::RADIUS_SMALL));
            // A clickable row reads as one: the pointer changes over it and a
            // soft fill appears behind its icon and text.
            if can_change && response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                painter.set(
                    highlight,
                    egui::Shape::rect_filled(area, theme::RADIUS_SMALL, palette.surface_hover),
                );
            }
            let choices = [
                (0, crate::i18n::gettext(app.locale, "Off")),
                (86_400, crate::i18n::gettext(app.locale, "24 hours")),
                (604_800, crate::i18n::gettext(app.locale, "7 days")),
                (7_776_000, crate::i18n::gettext(app.locale, "90 days")),
            ];
            let mut selected = None;
            egui::Popup::menu(&response)
                // The click opens it, as any menu button's does.
                .open_memory(if can_change {
                    response.clicked().then_some(egui::SetOpenCommand::Toggle)
                } else {
                    Some(egui::SetOpenCommand::Bool(false))
                })
                .align(egui::RectAlign::BOTTOM)
                .width(widgets::menu_width(
                    ui,
                    &choices
                        .iter()
                        .map(|(_, label)| label.as_ref())
                        .collect::<Vec<_>>(),
                    true,
                ))
                .frame(widgets::menu_frame(&palette))
                .show_frosted(&response.ctx, |ui| {
                    for (seconds, label) in &choices {
                        if widgets::menu_check_enabled(
                            ui,
                            &palette,
                            shown.timer_seconds == Some(*seconds),
                            label,
                            can_change,
                        ) {
                            selected = Some(*seconds);
                            ui.close();
                        }
                    }
                });
            if let Some(seconds) = selected {
                app.actions.push(Action::SetDisappearingTimer {
                    chat: id.to_owned(),
                    seconds,
                });
            }
            // Both direct and group changes disable the row while waiting.
            if saving {
                theme::text(
                    ui,
                    crate::i18n::gettext(app.locale, "Saving…"),
                    theme::regular(12.5),
                    palette.dim,
                );
            }
        }
    });
    if let Some((first, last)) = saved {
        editing = None;
        app.actions.push(Action::SaveContact {
            id: id.to_owned(),
            first,
            last,
        });
    }
    app.contact_edit = editing;
    app.group_name_edit = renaming;
    if let Some(action) = group_action {
        app.actions.push(action);
    }
    ui.add_space(16.0);
    actions(app, ui, shown);
    auto_bubble_row(app, ui, shown);
    let describing = app.group_description_edit.take().filter(|_| group_editable);
    if let Some(mut draft) = describing {
        ui.add_space(SECTION_GAP);
        match group_description_field(app, ui, &mut draft) {
            Some(true) => app.actions.push(Action::SetGroupDescription {
                chat: id.to_owned(),
                description: draft,
            }),
            Some(false) => app.actions.push(Action::CloseGroupDescription),
            None => app.group_description_edit = Some(draft),
        }
    } else if group_editable && shown.description.is_none() && shown.group {
        ui.add_space(SECTION_GAP);
        let add = crate::i18n::gettext(app.locale, "Add group description");
        if widgets::menu_item(ui, &palette, Some(Icon::Pencil), add.as_ref()) {
            app.actions
                .push(Action::EditGroupDescription(String::new()));
        }
    } else if let Some(description) = shown.description.as_deref() {
        ui.add_space(SECTION_GAP);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            theme::text(
                ui,
                crate::i18n::gettext(app.locale, "Description"),
                theme::semibold(14.5),
                palette.text,
            );
            if group_editable
                && theme::icon_button(
                    ui,
                    Icon::Pencil,
                    15.0,
                    palette.secondary,
                    palette.text,
                    &crate::i18n::gettext(app.locale, "Edit group description"),
                )
                .clicked()
            {
                app.actions
                    .push(Action::EditGroupDescription(description.to_owned()));
            }
        });
        ui.add_space(10.0);
        // A long description scrolls in place, so the media and the members
        // stay close under it.
        egui::ScrollArea::vertical()
            .id_salt("group-description")
            .max_height(120.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if let Some(url) = linked_text(
                    ui,
                    &palette,
                    description,
                    theme::TEXT_BODY,
                    palette.secondary,
                ) {
                    app.actions.push(Action::OpenUrl(url));
                }
            });
    }
    // A locked chat's media stays in the locked folder: the section is not
    // there, rather than empty.
    if app.info_media_allowed() {
        ui.add_space(SECTION_GAP);
        media_row(app, ui, id, overlay);
    }
    // Our own details, under either of our ids, share no groups with us.
    if !shown.group && !shown.channel && !app.our_ids().contains(&id) {
        let groups = groups_in_common(app, id);
        if !groups.is_empty() {
            ui.add_space(SECTION_GAP);
            common_groups(app, ui, id, &groups);
        }
    }
    if shown.can_manage {
        ui.add_space(crate::theme::SPACE_XS);
        let label = crate::i18n::gettext(app.locale, "Group permissions");
        let response = nav_row(app, ui, Icon::Shield, &label, PERMISSIONS_STOP);
        ui.ctx()
            .data_mut(|data| data.insert_temp(permissions_row_id(), response.rect));
        if response.clicked() {
            app.actions.push(Action::ShowInfo(InfoView::Permissions));
        }
    }
    if shown.group && shown.members > 0 {
        ui.add_space(SECTION_GAP);
        members(app, ui, shown);
    }
    if shown.can_leave {
        ui.add_space(SECTION_GAP);
        let leave_label = if shown.channel {
            crate::i18n::gettext(app.locale, "Leave channel")
        } else {
            crate::i18n::gettext(app.locale, "Leave group")
        };
        if leave_row(ui, &palette, &leave_label)
            .tab_stop(Stop::InfoControl(LEAVE_STOP))
            .clicked()
        {
            leave = true;
        }
    }
    if !shown.group && !shown.channel {
        ui.add_space(SECTION_GAP);
        super::blocking::button(app, ui, id, Stop::InfoControl(BLOCK_STOP));
    }
    if leave {
        app.actions
            .push(Action::ShowDialog(Dialog::ConfirmLeaveGroup(id.to_owned())));
    }
}

/// Leave, at the foot of the overview: a row on the same tint as the action
/// tiles, in the danger colour, rather than a red slab under the rest.
fn leave_row(ui: &mut egui::Ui, palette: &Palette, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
    theme::reveal_focus(&response);
    theme::focus_outline(ui, response.id, rect, f32::from(theme::RADIUS));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let hover = theme::animate(
        ui.ctx(),
        response.id,
        response.hovered(),
        theme::MOTION_QUICK,
    );
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, theme::RADIUS, tile_fill(palette, hover));
        let galley = ui.painter().layout_no_wrap(
            label.to_owned(),
            theme::medium(theme::TEXT_BODY),
            palette.danger,
        );
        let width = 18.0 + 8.0 + galley.size().x;
        let left = rect.center().x - width / 2.0;
        theme::paint_icon(
            ui,
            Icon::LogOut,
            Rect::from_center_size(pos2(left + 9.0, rect.center().y), Vec2::splat(18.0)),
            18.0,
            palette.danger,
        );
        ui.painter().galley(
            pos2(left + 26.0, rect.center().y - galley.size().y / 2.0),
            galley,
            palette.danger,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The actions the chat offers, as tiles of equal width under the name: an
/// icon over a short label, as on the phone.
/// With chat bubbles on: whether this chat's new messages bring up its
/// bubble while Zeus is in the background. Off for every chat until turned
/// on here, so only the chats chosen float up.
fn auto_bubble_row(app: &mut App, ui: &mut egui::Ui, shown: &Shown) {
    if !app.settings.chat_bubbles || !shown.has_chat || shown.channel || shown.left {
        return;
    }
    let palette = app.palette;
    let label = crate::i18n::gettext(app.locale, "Bubble new messages").into_owned();
    let description = crate::i18n::gettext(
        app.locale,
        "While Zeus is in the background, a new message brings up this chat's bubble.",
    )
    .into_owned();
    let id = shown.id.clone();
    let mut on = app.settings.auto_bubble_chats.contains(&id);
    ui.add_space(crate::theme::SPACE_S);
    ui.horizontal(|ui| {
        let switch_room = 52.0;
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - switch_room).max(80.0));
            ui.spacing_mut().item_spacing.y = 2.0;
            let width = ui.available_width();
            let title = widgets::line(
                ui,
                &label,
                theme::medium(theme::TEXT_BODY),
                palette.text,
                width,
                2,
            );
            let (spot, _) = ui.allocate_exact_size(title.size(), Sense::hover());
            title.paint(ui, spot.min, palette.text);
            let line = widgets::line(
                ui,
                &description,
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
                width,
                usize::MAX,
            );
            let (spot, _) = ui.allocate_exact_size(line.size(), Sense::hover());
            line.paint(ui, spot.min, palette.secondary);
        });
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let response = widgets::switch(ui, &palette, &mut on);
            theme::reveal_focus(&response);
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, &label)
            });
            if response.changed() {
                let chats = &mut app.settings.auto_bubble_chats;
                chats.retain(|chat| *chat != id);
                if on {
                    chats.push(id.clone());
                }
                app.actions.push(Action::SettingsChanged);
            }
        });
    });
}

fn actions(app: &mut App, ui: &mut egui::Ui, shown: &Shown) {
    let palette = app.palette;
    let id = shown.id.as_str();
    let mut buttons: Vec<(Icon, &str, Vec<Action>)> = Vec::new();
    // A person's card opened from somewhere other than their own chat, a
    // group's member list most often, goes to that chat, as WhatsApp's
    // contact card does. Their own chat's card needs no way to it, and a
    // locked chat stays in the locked folder.
    let person = crate::model::ChatKind::from_id(id) == crate::model::ChatKind::Direct;
    let elsewhere = app.open_chat.as_deref() != Some(id);
    let locked = app.chat(id).is_some_and(|chat| chat.locked) && !app.locked_folder_open();
    if person && elsewhere && !locked {
        buttons.push((
            Icon::MessageCircle,
            "Message",
            vec![Action::StartChat {
                id: id.to_owned(),
                name: shown.name.clone(),
                dismiss_dialog: false,
            }],
        ));
    }
    if shown.callable {
        buttons.push((Icon::Phone, "Call", vec![Action::StartCall(id.to_owned())]));
        buttons.push((
            Icon::Video,
            "Video call",
            vec![Action::StartVideoCall(id.to_owned())],
        ));
    }
    if shown.has_chat {
        buttons.push(if shown.muted {
            (
                Icon::Bell,
                "Unmute",
                vec![Action::SetMuted(id.to_owned(), None)],
            )
        } else {
            (
                Icon::BellOff,
                "Mute",
                vec![Action::SetMuted(id.to_owned(), Some(0))],
            )
        });
    }
    // The search pane takes the panel's place beside the open chat, so only
    // the open chat's own panel offers it, not a group member's.
    if shown.has_chat && app.open_chat.as_deref() == Some(id) {
        buttons.push((Icon::Search, "Search", vec![Action::OpenChatSearch]));
    }
    if buttons.is_empty() {
        return;
    }
    // Four to a row at most; five or six split into two even rows.
    let per_row = if buttons.len() <= 4 {
        buttons.len()
    } else {
        buttons.len().div_ceil(2)
    };
    let gap = 8.0;
    let width = ((ui.available_width() - gap * (per_row - 1) as f32) / per_row as f32).floor();
    let mut fired: Option<Vec<Action>> = None;
    for (row, chunk) in buttons.chunks(per_row).enumerate() {
        if row > 0 {
            ui.add_space(gap - ui.spacing().item_spacing.y);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (index, (icon, label, actions)) in chunk.iter().enumerate() {
                let label = crate::i18n::gettext(app.locale, label);
                if action_tile(ui, &palette, *icon, &label, width)
                    .tab_stop(Stop::InfoControl(
                        ACTION_STOP + (row * per_row + index) as u8,
                    ))
                    .clicked()
                {
                    fired = Some(actions.clone());
                }
            }
        });
    }
    if let Some(actions) = fired {
        app.actions.extend(actions);
    }
}

/// One action tile: the icon in the accent over its label, on the tint the
/// chat list's search field sits on, easing lighter under the pointer.
fn action_tile(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    label: &str,
    width: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, TILE_HEIGHT), Sense::click());
    theme::reveal_focus(&response);
    theme::focus_outline(ui, response.id, rect, f32::from(theme::RADIUS));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let hover = theme::animate(
        ui.ctx(),
        response.id,
        response.hovered(),
        theme::MOTION_QUICK,
    );
    if ui.is_rect_visible(rect) {
        // Pressed, it gives a little, as the header's buttons do.
        let rect = if response.is_pointer_button_down_on() {
            rect.shrink(1.5)
        } else {
            rect
        };
        ui.painter()
            .rect_filled(rect, theme::RADIUS, tile_fill(palette, hover));
        theme::paint_icon(
            ui,
            icon,
            Rect::from_center_size(pos2(rect.center().x, rect.top() + 22.0), Vec2::splat(20.0)),
            20.0,
            palette.accent,
        );
        let line = widgets::line(
            ui,
            label,
            theme::medium(theme::TEXT_CAPTION),
            palette.text,
            rect.width() - 12.0,
            1,
        );
        line.paint(
            ui,
            pos2(rect.center().x - line.size().x / 2.0, rect.top() + 38.0),
            palette.text,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The group's members, each opening their own panel. They are sorted once
/// per change of the chat list or the contacts, not every frame. Ten are
/// listed with "Show all" under them; a large group gets a search field that
/// looks through everyone. The group's admins manage each member from a menu
/// on their row.
fn members(app: &mut App, ui: &mut egui::Ui, group: &Shown) {
    let palette = app.palette;
    let id = group.id.as_str();
    if app.info_members.as_ref().is_none_or(|(chat, _)| chat != id) {
        let list = app
            .chat(id)
            .map(|chat| app.participant_list(chat))
            .unwrap_or_default();
        app.info_members = Some((id.to_owned(), list));
    }
    // Taken for the frame rather than cloned: the rows only push actions.
    let Some((_, members)) = app.info_members.take() else {
        return;
    };
    let (_, mut query) = ui
        .ctx()
        .data(|data| data.get_temp::<(String, String)>(member_filter_id()))
        .filter(|(chat, _)| chat == id)
        .unwrap_or_default();
    section_title(
        ui,
        &palette,
        &crate::i18n::gettext(app.locale, "Members"),
        Some(members.len().to_string()),
    );
    ui.add_space(crate::theme::SPACE_XS);
    if group.can_add {
        let label = crate::i18n::gettext(app.locale, "Add members");
        let response = nav_row(app, ui, Icon::UserPlus, &label, ADD_MEMBERS_STOP);
        ui.ctx()
            .data_mut(|data| data.insert_temp(add_members_row_id(), response.rect));
        if response.clicked() {
            app.actions
                .push(Action::ShowDialog(Dialog::AddGroupMembers(id.to_owned())));
        }
    }
    if group.can_share_link {
        invite_link(app, ui, id, group.can_manage);
        ui.add_space(crate::theme::SPACE_XS);
    }
    if group.can_edit_member_tag {
        let response = member_tag_row(app, ui, group.own_member_tag.as_deref(), MEMBER_TAG_STOP);
        ui.ctx()
            .data_mut(|data| data.insert_temp(member_tag_row_id(), response.rect));
        if response.clicked() {
            app.actions
                .push(Action::ShowDialog(Dialog::MemberTag(id.to_owned())));
        }
        ui.add_space(crate::theme::SPACE_XS);
    } else {
        ui.ctx()
            .data_mut(|data| data.remove::<Rect>(member_tag_row_id()));
    }
    let roles = app
        .chat(id)
        .map(crate::group_admin::Roles::of)
        .unwrap_or_default();
    let member_tags: std::collections::BTreeMap<String, String> = app
        .chat(id)
        .and_then(|chat| chat.group_settings.as_ref())
        .map(|settings| settings.member_tags.clone())
        .unwrap_or_default();
    let ours: Vec<String> = app.our_ids().into_iter().map(str::to_owned).collect();
    let ours: Vec<&str> = ours.iter().map(String::as_str).collect();
    let locale = app.locale;
    let mut chosen: Option<(String, crate::group_admin::MemberChange)> = None;
    let mut edit_tag = false;
    if members.len() > SEARCH_FROM {
        let width = ui.available_width();
        widgets::search_field(
            ui,
            &palette,
            egui::Id::new(("member-search", id)),
            &mut query,
            &crate::i18n::gettext(app.locale, "Search members"),
            width,
        );
        ui.add_space(8.0);
    }
    ui.ctx()
        .data_mut(|data| data.insert_temp(member_filter_id(), (id.to_owned(), query.clone())));
    let needle = query.trim().to_lowercase();
    let shown: Vec<&(String, String)> = members
        .iter()
        .filter(|(member, name)| {
            needle.is_empty()
                || name.to_lowercase().contains(&needle)
                || member_tags
                    .get(member)
                    .is_some_and(|tag| tag.to_lowercase().contains(&needle))
                || crate::model::phone_of(member).is_some_and(|phone| phone.contains(&needle))
        })
        .collect();
    let all = ui
        .ctx()
        .data(|data| data.get_temp::<String>(members_open_id()))
        .is_some_and(|chat| chat == id);
    let total = shown.len();
    let capped = needle.is_empty() && !all && total > MEMBERS_SHOWN;
    let listed = if capped { MEMBERS_SHOWN } else { total };
    let mut open = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (member, name) in &shown[..listed] {
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), MEMBER_HEIGHT), Sense::click());
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
            let mine = ours.contains(&member.as_str());
            let edit_own_tag = mine && group.can_edit_member_tag;
            let clickable = !mine || edit_own_tag;
            if mine {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(own_member_row_id(), rect));
            }
            let admin = roles.is_admin(member);
            let changes = roles.changes(member, &ours);
            // The menu's button sits at the row's end, over the row.
            let more = (!changes.is_empty()).then(|| {
                let spot = Rect::from_center_size(
                    pos2(rect.right() - 14.0, rect.center().y),
                    Vec2::splat(24.0),
                );
                let more = ui
                    .interact(spot, ui.id().with(("member-menu", member)), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let label =
                    crate::i18n::gettext(locale, "Options for {name}").replace("{name}", name);
                more.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label)
                });
                #[cfg(any(test, feature = "demo"))]
                {
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(member_menu_id(member), spot));
                    if app.open_member_menu.as_deref() == Some(member.as_str()) {
                        egui::Popup::open_id(ui.ctx(), more.id.with("popup"));
                    }
                }
                more
            });
            if ui.is_rect_visible(rect) {
                // The chat list's own hover, reaching a little past the
                // margin the avatars line up on.
                if response.hovered() && clickable {
                    widgets::highlight_card(
                        ui,
                        &palette,
                        rect.expand2(vec2(10.0, -2.0)),
                        palette.surface_hover,
                    );
                }
                let picture = app.avatar(member);
                let avatar = Rect::from_center_size(
                    pos2(rect.left() + 20.0, rect.center().y),
                    Vec2::splat(40.0),
                );
                widgets::paint_avatar(
                    ui,
                    &palette,
                    avatar,
                    name.trim_start_matches('~'),
                    member,
                    picture.as_deref(),
                );
                // The end of the row: the admin tag and the menu button.
                let mut end = rect.right();
                if let Some(more) = &more {
                    let color = if more.hovered() {
                        palette.text
                    } else {
                        palette.secondary
                    };
                    if more.hovered() {
                        ui.painter().circle_filled(
                            more.rect.center(),
                            12.0,
                            palette.surface_active,
                        );
                    }
                    theme::paint_icon(ui, Icon::Ellipsis, more.rect, 16.0, color);
                    end = more.rect.left() - 4.0;
                }
                if admin {
                    let tag = widgets::line(
                        ui,
                        &crate::i18n::gettext(locale, "Group admin"),
                        theme::regular(theme::TEXT_CAPTION),
                        palette.accent,
                        90.0,
                        1,
                    );
                    let pill = Rect::from_min_size(
                        pos2(
                            end - tag.size().x - 12.0,
                            rect.center().y - tag.size().y / 2.0 - 2.0,
                        ),
                        tag.size() + vec2(12.0, 4.0),
                    );
                    ui.painter()
                        .rect_filled(pill, 6.0, palette.accent.gamma_multiply(0.14));
                    tag.paint(ui, pill.min + vec2(6.0, 2.0), palette.accent);
                    end = pill.left() - 6.0;
                }
                let left = rect.left() + 54.0;
                let width = (end - left).max(20.0);
                let member_tag = member_tags
                    .get(member.as_str())
                    .map(|tag| crate::group_admin::sanitize_member_tag_display(tag))
                    .filter(|tag| !tag.is_empty());
                let (subtitle, subtitle_color) = if let Some(tag) = member_tag {
                    (Some(tag), palette.secondary)
                } else if edit_own_tag {
                    (
                        Some(crate::i18n::gettext(locale, "Add member tag").into_owned()),
                        palette.accent,
                    )
                } else {
                    (
                        crate::model::phone_of(member)
                            .filter(|_| !name.starts_with('+'))
                            .map(crate::util::phone),
                        palette.dim,
                    )
                };
                let line = widgets::line(
                    ui,
                    name,
                    theme::medium(theme::TEXT_BODY),
                    palette.text,
                    width,
                    1,
                );
                let top = if subtitle.is_some() {
                    rect.center().y - line.size().y
                } else {
                    rect.center().y - line.size().y / 2.0
                };
                line.paint(ui, pos2(left, top), palette.text);
                if let Some(subtitle) = subtitle {
                    let detail = widgets::line(
                        ui,
                        &subtitle,
                        theme::regular(theme::TEXT_CAPTION),
                        subtitle_color,
                        width,
                        1,
                    );
                    detail.paint(ui, pos2(left, rect.center().y + 2.0), subtitle_color);
                }
            }
            // The menu opens from its button or a right-click on the row.
            if let Some(more) = &more {
                let width = member_menu_width(ui, locale, &changes);
                for popup in [
                    egui::Popup::menu(more),
                    egui::Popup::context_menu(&response),
                ] {
                    popup
                        .width(width)
                        .frame(widgets::menu_frame(&palette))
                        .show(|ui| {
                            if let Some(change) = member_menu(ui, &palette, locale, &changes) {
                                chosen = Some((member.clone(), change));
                                ui.close();
                            }
                        });
                }
            }
            let response = if clickable {
                response.on_hover_cursor(egui::CursorIcon::PointingHand)
            } else {
                response
            };
            if response.clicked() {
                if edit_own_tag {
                    edit_tag = true;
                } else if !mine {
                    open = Some(member.clone());
                }
            }
        }
    });
    if shown.is_empty() {
        ui.add_space(crate::theme::SPACE_S);
        theme::text(
            ui,
            crate::i18n::gettext(app.locale, "No members found"),
            theme::regular(theme::TEXT_CONTROL),
            palette.dim,
        );
    }
    if needle.is_empty() && total > MEMBERS_SHOWN {
        ui.add_space(8.0);
        let label = if capped {
            crate::i18n::gettext(app.locale, "Show all {} members")
                .replace("{}", &total.to_string())
        } else {
            crate::i18n::gettext(app.locale, "Show fewer").into_owned()
        };
        ui.vertical_centered(|ui| {
            if theme::soft_button(ui, &palette, None, &label, false)
                .tab_stop(Stop::InfoControl(MEMBERS_STOP))
                .clicked()
            {
                ui.ctx().data_mut(|data| {
                    if capped {
                        data.insert_temp(members_open_id(), id.to_owned());
                    } else {
                        data.remove::<String>(members_open_id());
                    }
                });
            }
        });
    }
    app.info_members = Some((id.to_owned(), members));
    if let Some((member, change)) = chosen {
        app.actions.push(match change {
            crate::group_admin::MemberChange::Remove => {
                Action::ShowDialog(Dialog::ConfirmRemoveMember {
                    chat: id.to_owned(),
                    member,
                })
            }
            change => Action::ChangeGroupMember {
                chat: id.to_owned(),
                member,
                change,
            },
        });
    }
    if edit_tag {
        app.actions
            .push(Action::ShowDialog(Dialog::MemberTag(id.to_owned())));
    }
    if let Some(member) = open
        && !ours.contains(&member.as_str())
    {
        app.actions.push(Action::OpenInfo(member));
    }
}

/// The groups `person` shares with us, by name, as `(id, name)`: those whose
/// member list includes them and us. Groups we left are not shared any more,
/// and a locked group stays in the locked folder rather than showing here.
fn groups_in_common(app: &App, person: &str) -> Vec<(String, String)> {
    let ours = app.our_ids();
    let mut groups: Vec<(String, String)> = app
        .chats
        .iter()
        .filter(|chat| chat.is_group() && !chat.left && !chat.locked)
        // A member list without us is a group we are out of, however we got
        // out of it.
        .filter(|chat| {
            let has = |id: &str| chat.participants.iter().any(|member| member == id);
            has(person) && ours.iter().copied().any(has)
        })
        .map(|chat| (chat.id.clone(), app.chat_title(chat)))
        .collect();
    groups.sort_by_key(|(_, name)| name.to_lowercase());
    groups
}

/// The groups in common with `person`, each opening its chat.
fn common_groups(app: &mut App, ui: &mut egui::Ui, person: &str, groups: &[(String, String)]) {
    let palette = app.palette;
    section_title(
        ui,
        &palette,
        &crate::i18n::gettext(app.locale, "Groups in common"),
        Some(groups.len().to_string()),
    );
    ui.add_space(4.0);
    let row_height = MEMBER_HEIGHT;
    let mut open = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // Every row is laid out, not only the visible ones, so Tab reaches
        // each group and the list scrolls to the one with the focus.
        let mut focused = false;
        let list = egui::ScrollArea::vertical()
            .id_salt(("groups-in-common", person))
            .max_height(row_height * 5.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (index, (group, name)) in groups.iter().enumerate() {
                    // The id comes from the group alone, not its place in the
                    // list, so focus stays with the group when the list reorders.
                    let size = egui::vec2(ui.available_width(), row_height);
                    let (_, rect) = ui.allocate_space(size);
                    let id = ui.make_persistent_id(group);
                    let response = ui.interact(rect, id, egui::Sense::click());
                    let slot = u8::try_from(index).unwrap_or(u8::MAX);
                    let stop = Stop::InfoControl(GROUPS_STOP.saturating_add(slot));
                    let response = response.tab_stop(stop);
                    focused |= response.gained_focus();
                    theme::reveal_focus(&response);
                    theme::focus_outline(ui, response.id, rect, f32::from(theme::RADIUS));
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name)
                    });
                    if ui.is_rect_visible(rect) {
                        // The members list's own row: the same hover, avatar
                        // and name, so the two lists read as one kind.
                        if response.hovered() {
                            widgets::highlight_card(
                                ui,
                                &palette,
                                rect.expand2(vec2(10.0, -2.0)),
                                palette.surface_hover,
                            );
                        }
                        let picture = app.avatar(group);
                        let avatar = Rect::from_center_size(
                            pos2(rect.left() + 20.0, rect.center().y),
                            Vec2::splat(40.0),
                        );
                        widgets::paint_avatar(
                            ui,
                            &palette,
                            avatar,
                            name,
                            group,
                            picture.as_deref(),
                        );
                        let line = widgets::line(
                            ui,
                            name,
                            theme::medium(14.5),
                            palette.text,
                            (rect.width() - 58.0).max(20.0),
                            1,
                        );
                        line.paint(
                            ui,
                            pos2(rect.left() + 54.0, rect.center().y - line.size().y / 2.0),
                            palette.text,
                        );
                    }
                    if response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        open = Some(group.clone());
                    }
                }
            });
        // The list's own scrolling stops at its edge, so the panel brings the
        // list into view too when Tab lands on a row below its fold.
        if focused {
            ui.scroll_to_rect(list.inner_rect, None);
        }
    });
    if let Some(group) = open {
        app.actions
            .extend([Action::OpenChat(group), Action::CloseInfo]);
    }
}

/// The "Media, links and docs" section: its title row, with the count once
/// the listing is in and a chevron, and the newest pictures under it. The row
/// opens the media view; a picture goes to its message, or is carried to
/// another chat.
fn media_row(app: &mut App, ui: &mut egui::Ui, chat: &str, overlay: bool) {
    let palette = app.palette;
    // Taken for the frame rather than cloned: the cells only push actions.
    let listing = app.info_media.take();
    let uris = std::mem::take(&mut app.info_uris);
    let shown = listing.as_ref().filter(|media| media.chat == chat);
    let count = shown.map(|media| {
        (
            media.media.len() + media.docs.len() + media.links.len(),
            media.truncated(),
        )
    });
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let response = response.tab_stop(Stop::InfoControl(MEDIA_ROW_STOP));
    if app.info_focus == Some(InfoFocus::MediaRow) {
        app.info_focus = None;
        response.request_focus();
    }
    theme::reveal_focus(&response);
    theme::focus_outline(
        ui,
        response.id,
        rect.expand2(vec2(10.0, 2.0)),
        f32::from(theme::RADIUS),
    );
    let title = media_title(app);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &title));
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            // The title sits on the margin, in line with the pictures under
            // it; the hover reaches past, as a member's does.
            widgets::highlight_card(
                ui,
                &palette,
                rect.expand2(vec2(10.0, 4.0)),
                palette.surface_hover,
            );
        }
        ui.painter().text(
            pos2(rect.left(), rect.center().y),
            Align2::LEFT_CENTER,
            &title,
            theme::semibold(theme::TEXT_BODY),
            palette.text,
        );
        let chevron =
            Rect::from_center_size(pos2(rect.right() - 9.0, rect.center().y), Vec2::splat(18.0));
        theme::paint_icon(ui, Icon::ChevronRight, chevron, 18.0, palette.dim);
        if let Some((count, cut)) = count {
            // A "+" says the lists were cut, so the count is a floor.
            let count = if cut {
                crate::i18n::gettext(app.locale, "{}+").replace("{}", &count.to_string())
            } else {
                count.to_string()
            };
            ui.painter().text(
                pos2(chevron.left() - 2.0, rect.center().y),
                Align2::RIGHT_CENTER,
                count,
                theme::regular(theme::TEXT_CONTROL),
                palette.dim,
            );
        }
    }
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        app.actions
            .push(Action::ShowInfo(InfoView::Media(MediaTab::Media)));
    }
    if app.info_media_failed {
        ui.add_space(8.0);
        failure_line(app, ui);
    }
    if let Some(media) = shown
        && !media.media.is_empty()
    {
        ui.add_space(crate::theme::SPACE_S);
        let cell = ((ui.available_width() - 2.0 * GAP) / 3.0).floor();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for (index, message) in media.media.iter().take(3).enumerate() {
                media_cell(
                    app,
                    ui,
                    Vec2::splat(cell),
                    message,
                    uris.get(index).map(String::as_str),
                    overlay,
                    None,
                );
            }
        });
    }
    app.info_uris = uris;
    app.info_media = listing;
}

/// Says the listing could not be made, with a button that asks again.
fn failure_line(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    ui.horizontal_wrapped(|ui| {
        theme::text(
            ui,
            crate::i18n::gettext(app.locale, "Could not list the media."),
            theme::regular(theme::TEXT_CAPTION),
            palette.dim,
        );
        if theme::soft_button(
            ui,
            &palette,
            Some(Icon::Refresh),
            &crate::i18n::gettext(app.locale, "Try again"),
            false,
        )
        .tab_stop(Stop::InfoControl(RETRY_STOP))
        .clicked()
        {
            app.actions.push(Action::RetryInfoMedia);
        }
    });
}

/// The media view: a back header, the three tabs, and the tab's list.
fn media_view(
    app: &mut App,
    ui: &mut egui::Ui,
    chat: &str,
    tab: MediaTab,
    overlay: bool,
    card: bool,
) {
    let palette = app.palette;
    let back = crate::i18n::gettext(app.locale, "Back");
    let title = media_title(app);
    let focus_back = app.info_focus == Some(InfoFocus::Back);
    if focus_back {
        app.info_focus = None;
    }
    header(
        app,
        ui,
        Some((
            Icon::ChevronLeft,
            back.as_ref(),
            Action::ShowInfo(InfoView::Overview),
        )),
        &title,
        focus_back,
        card,
    );
    // Taken for the frame rather than cloned: the rows only push actions.
    let listing = app.info_media.take();
    let uris = std::mem::take(&mut app.info_uris);
    let shown = listing.as_ref().filter(|media| media.chat == chat);
    Frame::new()
        .inner_margin(Margin {
            left: MARGIN as i8,
            right: MARGIN as i8,
            top: 4,
            bottom: 10,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (index, choice) in [MediaTab::Media, MediaTab::Docs, MediaTab::Links]
                    .into_iter()
                    .enumerate()
                {
                    let count = shown.map_or(0, |media| match choice {
                        MediaTab::Media => media.media.len(),
                        MediaTab::Docs => media.docs.len(),
                        MediaTab::Links => media.links.len(),
                    });
                    let label = tab_label(app, choice);
                    if widgets::filter_chip(ui, &palette, &label, count, choice == tab)
                        .tab_stop(Stop::InfoControl(TAB_STOP + index as u8))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        app.actions.push(Action::ShowInfo(InfoView::Media(choice)));
                    }
                }
            });
        });
    let ctx = ui.ctx().clone();
    let order = [MediaTab::Media, MediaTab::Docs, MediaTab::Links];
    let target = order.iter().position(|choice| *choice == tab).unwrap_or(0) as f32;
    let id = tab_slide_id();
    let mut slide = ctx.data(|data| data.get_temp::<f32>(id)).unwrap_or(target);
    if crate::motion::reduced(&ctx) {
        slide = target;
    } else if slide != target {
        let step = ctx.input(|input| input.stable_dt).min(0.05) / TAB_SLIDE_SECONDS;
        slide += (target - slide).clamp(-step, step);
        if (target - slide).abs() < 1e-3 {
            slide = target;
        } else {
            crate::motion::request_frame(&ctx);
        }
    }
    ctx.data_mut(|data| data.insert_temp(id, slide));
    // The tab's content slides a little the way the tab did while the old
    // one fades out, each on its own layout, so none is laid out afresh.
    let low = slide.floor();
    let high = slide.ceil();
    let full = ui.available_rect_before_wrap();
    let clip = ui.clip_rect();
    for index in [low, high] {
        let Some(choice) = order.get(index as usize).copied() else {
            continue;
        };
        let fraction = theme::ease_out(slide - low);
        let (shift, opacity) = if low == high {
            (0.0, 1.0)
        } else if index == low {
            (-TAB_SHIFT * fraction, 1.0 - fraction)
        } else {
            (TAB_SHIFT * (1.0 - fraction), fraction)
        };
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("info-tab", index as u8))
                .max_rect(full.translate(vec2(shift, 0.0)))
                .layout(*ui.layout()),
        );
        child.set_clip_rect(clip);
        child.multiply_opacity(opacity);
        media_body(app, &mut child, shown, &uris, choice, overlay);
        ui.allocate_rect(
            child.min_rect().translate(vec2(-shift, 0.0)),
            Sense::hover(),
        );
        if low == high {
            break;
        }
    }
    if let Some(media) = shown {
        pick_bar(app, ui, media, tab, full.intersect(clip));
    }
    app.info_uris = uris;
    app.info_media = listing;
}

/// The items picked in a tab of the Media, links and docs panel, by message
/// id, in the order they were picked. A right-click picks or drops one; while
/// any are picked a click does too, and a bar at the panel's foot forwards,
/// saves or copies them.
fn picked_id(chat: &str, tab: MediaTab) -> egui::Id {
    egui::Id::new(("info-picked", chat, tab as u8))
}

fn picked(ctx: &egui::Context, chat: &str, tab: MediaTab) -> Vec<String> {
    ctx.data(|data| data.get_temp::<Vec<String>>(picked_id(chat, tab)))
        .unwrap_or_default()
}

fn set_picked(ctx: &egui::Context, chat: &str, tab: MediaTab, ids: Vec<String>) {
    ctx.data_mut(|data| {
        if ids.is_empty() {
            data.remove::<Vec<String>>(picked_id(chat, tab));
        } else {
            data.insert_temp(picked_id(chat, tab), ids);
        }
    });
}

/// Picks or drops `message` on a click while anything is picked (Select in
/// its right-click menu picks the first). Returns whether the click went to
/// picking.
fn pick_click(
    ctx: &egui::Context,
    response: &egui::Response,
    chat: &str,
    tab: MediaTab,
    message: &str,
) -> bool {
    let mut ids = picked(ctx, chat, tab);
    if ids.is_empty() || !response.clicked() {
        return false;
    }
    match ids.iter().position(|id| id == message) {
        Some(index) => {
            ids.remove(index);
        }
        None => ids.push(message.to_owned()),
    }
    set_picked(ctx, chat, tab, ids);
    true
}

/// What a right-click menu in the panel is for.
#[derive(Clone, Copy)]
enum Listed<'a> {
    Message(&'a Message),
    Link(&'a crate::model::ChatLink),
}

/// The right-click menu of a listed item: Select (or Deselect), Copy,
/// Forward and Save, or for a link Open, Copy link, Select and Forward. With
/// items picked, Forward takes all of them when this is one.
fn item_menu(
    app: &mut App,
    response: &egui::Response,
    chat: &str,
    tab: MediaTab,
    item: Listed<'_>,
) {
    let palette = app.palette;
    let locale = app.locale;
    let ctx = response.ctx.clone();
    let id = match item {
        Listed::Message(message) => message.id.clone(),
        Listed::Link(link) => link.message.clone(),
    };
    let tr = |text: &'static str| crate::i18n::gettext(locale, text).into_owned();
    egui::Popup::context_menu(response)
        .width(200.0)
        .frame(widgets::menu_frame(&palette))
        .show(|ui| {
            let ids = picked(&ctx, chat, tab);
            let chosen = ids.contains(&id);
            let together = if chosen {
                ids.clone()
            } else {
                vec![id.clone()]
            };
            if let Listed::Link(link) = item {
                if widgets::menu_item(ui, &palette, Some(Icon::ExternalLink), &tr("Open link")) {
                    app.actions.push(Action::OpenUrl(link.url.clone()));
                    ui.close();
                }
                if widgets::menu_item(ui, &palette, Some(Icon::FileText), &tr("Open in Reader")) {
                    app.actions.push(Action::OpenInReader(link.url.clone()));
                    ui.close();
                }
                if widgets::menu_item(ui, &palette, Some(Icon::Copy), &tr("Copy link")) {
                    app.actions.push(Action::CopyText(link.url.clone()));
                    ui.close();
                }
            }
            let select = if chosen { tr("Deselect") } else { tr("Select") };
            if widgets::menu_item(ui, &palette, Some(Icon::CircleCheck), &select) {
                let mut ids = ids.clone();
                match ids.iter().position(|picked| *picked == id) {
                    Some(index) => {
                        ids.remove(index);
                    }
                    None => ids.push(id.clone()),
                }
                set_picked(&ctx, chat, tab, ids);
                ui.close();
            }
            if let Listed::Message(message) = item
                && let Content::Image { .. } = &message.content
                && let Some(path) = super::carry::downloaded(message).filter(|path| path.is_file())
                && widgets::menu_item(ui, &palette, Some(Icon::Copy), &tr("Copy"))
            {
                app.actions.push(Action::CopyImage(path));
                ui.close();
            }
            if app.chat(chat).is_some()
                && widgets::menu_item(ui, &palette, Some(Icon::Forward), &tr("Forward"))
            {
                app.actions.push(Action::ShowDialog(Dialog::Forward {
                    chat: chat.to_owned(),
                    messages: together.clone(),
                }));
                ui.close();
            }
            if let Listed::Message(message) = item
                && widgets::menu_item(ui, &palette, Some(Icon::Download), &tr("Save as…"))
            {
                match super::carry::downloaded(message).filter(|path| path.is_file()) {
                    Some(path) => {
                        let name = super::conversation::attachment_name(&message.content, &path);
                        app.actions.push(Action::SaveAttachmentAs { path, name });
                    }
                    // Not here yet: fetched now, to be saved once it is.
                    None => app.actions.push(Action::Download {
                        manual: true,
                        card: None,
                        chat: chat.to_owned(),
                        message: message.id.clone(),
                    }),
                }
                ui.close();
            }
        });
}

/// A picked item's mark: the accent round it and a check in a circle, both
/// easing in and out. `row` marks a document or link row (the check on its
/// tile's corner) rather than a square of the grid (on its own corner).
fn pick_mark(
    ui: &egui::Ui,
    palette: &Palette,
    response: &egui::Response,
    chat: &str,
    message: &str,
    rect: Rect,
    row: bool,
) {
    let tab = if row { MediaTab::Docs } else { MediaTab::Media };
    let on = [tab, MediaTab::Links]
        .into_iter()
        .any(|tab| picked(ui.ctx(), chat, tab).iter().any(|id| id == message));
    let shown = theme::animate(
        ui.ctx(),
        response.id.with("picked"),
        on,
        theme::MOTION_QUICK,
    );
    if shown <= 0.0 || !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let (frame, radius, corner) = if row {
        let frame = rect.shrink2(vec2(MARGIN - 10.0, 3.0));
        let tile = Rect::from_center_size(
            pos2(rect.left() + MARGIN + 24.0, rect.center().y),
            Vec2::splat(48.0),
        );
        (
            frame,
            theme::RADIUS_CONTROL,
            tile.right_bottom() - vec2(4.0, 4.0),
        )
    } else {
        (
            rect,
            theme::RADIUS_CONTROL,
            rect.right_top() + vec2(-14.0, 14.0),
        )
    };
    painter.rect(
        frame,
        radius,
        palette.accent.gamma_multiply(0.14 * shown),
        Stroke::new(2.0, palette.accent.gamma_multiply(shown)),
        egui::StrokeKind::Inside,
    );
    // The check pops in a little larger than it settles.
    let size = 10.0 * egui::lerp(0.6..=1.0, theme::ease_out(shown));
    painter.circle(
        corner,
        size,
        palette.accent.gamma_multiply(shown),
        Stroke::new(2.0, palette.window.to_opaque().gamma_multiply(shown)),
    );
    theme::paint_icon(
        ui,
        Icon::Check,
        Rect::from_center_size(corner, Vec2::splat(size * 1.3)),
        size * 1.3,
        palette.on_accent.gamma_multiply(shown),
    );
}

/// The bar at the panel's foot while items are picked: how many, and
/// Forward, Save (pictures, videos, documents) or Copy (links), and a button
/// that drops them all. It rises in and sinks away with the panel's motion.
fn pick_bar(app: &mut App, ui: &mut egui::Ui, listing: &ChatMedia, tab: MediaTab, area: Rect) {
    let ctx = ui.ctx().clone();
    let chat = listing.chat.as_str();
    let ids = picked(&ctx, chat, tab);
    // The ids still listed, oldest first, as the chat has them.
    let listed: Vec<String> = match tab {
        MediaTab::Media => listing.media.iter().rev().map(|m| m.id.clone()).collect(),
        MediaTab::Docs => listing.docs.iter().rev().map(|m| m.id.clone()).collect(),
        MediaTab::Links => listing
            .links
            .iter()
            .rev()
            .map(|l| l.message.clone())
            .collect(),
    };
    let ids: Vec<String> =
        listed
            .into_iter()
            .filter(|id| ids.contains(id))
            .fold(Vec::new(), |mut kept, id| {
                if !kept.contains(&id) {
                    kept.push(id);
                }
                kept
            });
    if ids.is_empty() {
        set_picked(&ctx, chat, tab, Vec::new());
    }
    let bar_id = egui::Id::new(("info-pick-bar", chat));
    let count_id = bar_id.with("count");
    if !ids.is_empty() {
        ctx.data_mut(|data| data.insert_temp(count_id, (ids.len(), tab as u8)));
    }
    let rise = theme::animate(
        &ctx,
        bar_id,
        !ids.is_empty(),
        if ids.is_empty() {
            theme::MOTION_PANEL * theme::CLOSE
        } else {
            theme::MOTION_PANEL
        },
    );
    if rise <= 0.0 {
        return;
    }
    if !ids.is_empty()
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        set_picked(&ctx, chat, tab, Vec::new());
    }
    let (count, _) = ctx
        .data(|data| data.get_temp::<(usize, u8)>(count_id))
        .unwrap_or((ids.len(), tab as u8));
    let palette = app.palette;
    let locale = app.locale;
    let height = 52.0;
    let eased = theme::ease_out(rise);
    let bar = Rect::from_min_size(
        pos2(
            area.left() + 12.0,
            area.bottom() - 12.0 - height + (1.0 - eased) * (height + 12.0),
        ),
        vec2((area.width() - 24.0).max(0.0), height),
    );
    let layer = egui::LayerId::new(egui::Order::Foreground, bar_id);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .layer_id(layer)
            .max_rect(bar)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.set_clip_rect(area);
    child.set_opacity(rise);
    if ids.is_empty() {
        child.disable();
    }
    let painter = child.painter().clone();
    painter.add(palette.float_shadow().as_shape(bar, height / 2.0));
    painter.rect(
        bar,
        height / 2.0,
        palette.overlay.to_opaque(),
        Stroke::new(1.0, palette.outline),
        egui::StrokeKind::Inside,
    );
    child.add_space(8.0);
    child.spacing_mut().item_spacing.x = 2.0;
    let tr = |text: &'static str| crate::i18n::gettext(locale, text).into_owned();
    if theme::icon_button(
        &mut child,
        Icon::X,
        18.0,
        palette.secondary,
        palette.text,
        &tr("Clear selection"),
    )
    .clicked()
    {
        set_picked(&ctx, chat, tab, Vec::new());
    }
    child.add_space(4.0);
    let label = crate::i18n::ngettext(locale, "{} selected", "{} selected", count as u32)
        .replace("{}", &count.to_string());
    child.label(
        egui::RichText::new(label)
            .font(theme::semibold(theme::TEXT_CONTROL))
            .color(palette.text),
    );
    let mut done = false;
    child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.x = 2.0;
        let can_forward = app.chat(chat).is_some();
        if can_forward
            && theme::icon_button(
                ui,
                Icon::Forward,
                19.0,
                palette.secondary,
                palette.text,
                &tr("Forward"),
            )
            .clicked()
        {
            app.actions.push(Action::ShowDialog(Dialog::Forward {
                chat: chat.to_owned(),
                messages: ids.clone(),
            }));
            done = true;
        }
        if tab == MediaTab::Links {
            if theme::icon_button(
                ui,
                Icon::Copy,
                19.0,
                palette.secondary,
                palette.text,
                &tr("Copy links"),
            )
            .clicked()
            {
                let urls: Vec<&str> = listing
                    .links
                    .iter()
                    .rev()
                    .filter(|link| ids.contains(&link.message))
                    .map(|link| link.url.as_str())
                    .collect();
                app.actions.push(Action::CopyText(urls.join("\n")));
                done = true;
            }
        } else if theme::icon_button(
            ui,
            Icon::Download,
            19.0,
            palette.secondary,
            palette.text,
            &tr("Save"),
        )
        .clicked()
        {
            let messages = if tab == MediaTab::Media {
                &listing.media
            } else {
                &listing.docs
            };
            let chosen: Vec<&Message> = messages
                .iter()
                .rev()
                .filter(|message| ids.contains(&message.id))
                .collect();
            let mut files = Vec::new();
            for message in chosen {
                match super::carry::downloaded(message).filter(|path| path.is_file()) {
                    Some(path) => {
                        let name = super::conversation::attachment_name(&message.content, &path);
                        files.push((path, name));
                    }
                    // Not here yet: fetched now, to be saved once it is.
                    None => app.actions.push(Action::Download {
                        manual: true,
                        card: None,
                        chat: chat.to_owned(),
                        message: message.id.clone(),
                    }),
                }
            }
            let all = files.len() == ids.len();
            match files.len() {
                0 => {}
                1 => {
                    let (path, name) = files.remove(0);
                    app.actions.push(Action::SaveAttachmentAs { path, name });
                }
                _ => app.actions.push(Action::SaveAttachments { files }),
            }
            done = all;
        }
    });
    if done {
        set_picked(&ctx, chat, tab, Vec::new());
    }
}

/// How far, in points, a tab's content slides while it changes, and how
/// long the slide takes at its slowest.
const TAB_SHIFT: f32 = 12.0;
const TAB_SLIDE_SECONDS: f32 = 0.2;

/// The list under the tabs for one `tab`.
fn media_body(
    app: &mut App,
    ui: &mut egui::Ui,
    shown: Option<&ChatMedia>,
    uris: &[String],
    tab: MediaTab,
    overlay: bool,
) {
    let palette = app.palette;
    match shown {
        Some(media) => {
            let cut = match tab {
                MediaTab::Media => media.media_truncated,
                MediaTab::Docs => media.docs_truncated,
                MediaTab::Links => media.links_truncated,
            };
            if cut {
                truncated_note(app, ui);
            }
            match tab {
                MediaTab::Media => media_grid(app, ui, media, uris, overlay),
                MediaTab::Docs => docs_list(app, ui, media, overlay),
                MediaTab::Links => links_list(app, ui, media),
            }
        }
        None if app.info_media_failed => {
            ui.add_space(crate::theme::SPACE_XXL);
            ui.horizontal(|ui| {
                ui.add_space(MARGIN);
                failure_line(app, ui);
            });
        }
        None if app.info_media_pending => {
            ui.add_space(crate::theme::SPACE_SECTION);
            ui.vertical_centered(|ui| theme::spinner(ui, 22.0, palette.secondary));
        }
        None => {}
    }
}

/// The chat's pictures and videos, newest first, in square cells as wide as
/// the panel allows. Only the rows on screen are laid out, so only their
/// thumbnails are decoded.
fn media_grid(
    app: &mut App,
    ui: &mut egui::Ui,
    listing: &ChatMedia,
    uris: &[String],
    overlay: bool,
) {
    let palette = app.palette;
    if listing.media.is_empty() {
        widgets::empty_state(
            ui,
            &palette,
            Icon::Image,
            &crate::i18n::gettext(app.locale, "No media"),
            &crate::i18n::gettext(
                app.locale,
                "Photos and videos shared in this chat will show here.",
            ),
        );
        return;
    }
    let width = ui.available_width() - 2.0 * MARGIN;
    let columns = if width >= 4.0 * 84.0 + 3.0 * GAP {
        4
    } else {
        3
    };
    let cell = ((width - (columns - 1) as f32 * GAP) / columns as f32).floor();
    let rows = listing.media.len().div_ceil(columns);
    let picked = picked(ui.ctx(), &listing.chat, MediaTab::Media);
    ui.add_space(8.0);
    // `show_rows` reads the spacing from outside its closure.
    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    egui::ScrollArea::vertical()
        .id_salt(("info-media-grid", listing.chat.as_str()))
        .auto_shrink([false, false])
        .show_rows(ui, cell + GAP, rows, |ui, range| {
            for row in range {
                ui.horizontal(|ui| {
                    ui.add_space(MARGIN);
                    for column in 0..columns {
                        let index = row * columns + column;
                        let Some(message) = listing.media.get(index) else {
                            break;
                        };
                        media_cell(
                            app,
                            ui,
                            Vec2::splat(cell),
                            message,
                            uris.get(index).map(String::as_str),
                            overlay,
                            Some(&picked),
                        );
                    }
                });
            }
        });
}

/// Lays out a listed message's cell or row of `size`, drawn by `paint`, so
/// it can be carried to a chat in the list and forwarded there, as a bubble
/// can: dragged, or held still for a moment. It fades while it is away.
fn carriable(
    ui: &mut egui::Ui,
    palette: &Palette,
    message: &Message,
    size: Vec2,
    picked: &[String],
    paint: impl FnOnce(&mut egui::Ui, Rect, &egui::Response),
) -> egui::Response {
    let layer = ui.layer_id();
    let start = ui.ctx().graphics(|graphics| {
        graphics
            .get(layer)
            .map_or(egui::layers::ShapeIdx(0), |list| list.next_idx())
    });
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    if ui.is_rect_visible(rect) {
        match super::carry::ghost(ui.ctx(), &message.chat, &message.id) {
            Some(opacity) => {
                ui.scope(|ui| {
                    ui.multiply_opacity(opacity);
                    paint(ui, rect, &response);
                });
            }
            None => paint(ui, rect, &response),
        }
    }
    if super::carry::carriable(message) {
        super::carry::watch_listed(ui, message, picked, start, rect, palette.surface);
        if response.drag_started() {
            super::carry::lift_on_drag(ui.ctx(), &message.chat, &message.id);
        }
    }
    response
}

/// One square picture or video: its preview cropped to the square, with a
/// play mark and the length on a video. Clicking it goes to the message;
/// dragging it carries it to another chat.
#[allow(clippy::too_many_arguments)]
fn media_cell(
    app: &mut App,
    ui: &mut egui::Ui,
    size: Vec2,
    message: &Message,
    uri: Option<&str>,
    overlay: bool,
    picked: Option<&[String]>,
) {
    let palette = app.palette;
    let video = matches!(message.content, Content::Video { .. });
    let seconds = match &message.content {
        Content::Video { seconds, .. } => *seconds,
        _ => None,
    };
    let response = carriable(
        ui,
        &palette,
        message,
        size,
        picked.unwrap_or_default(),
        |ui, rect, response| {
            if !thumbnail(ui, &palette, rect, message, uri) {
                ui.painter()
                    .rect_filled(rect, theme::RADIUS_CONTROL, palette.surface);
                let icon = if video { Icon::Video } else { Icon::Image };
                theme::paint_icon(ui, icon, rect, 22.0, palette.dim);
            }
            if video {
                let disc = Rect::from_center_size(rect.center(), Vec2::splat(30.0));
                ui.painter()
                    .circle_filled(disc.center(), 15.0, Color32::from_black_alpha(140));
                theme::paint_icon(ui, Icon::Play, disc, 14.0, Color32::WHITE);
                if let Some(seconds) = seconds {
                    let galley = ui.painter().layout_no_wrap(
                        crate::util::duration(seconds),
                        theme::medium(theme::TEXT_MICRO),
                        Color32::WHITE,
                    );
                    let pad = vec2(5.0, 2.0);
                    let label = Rect::from_min_max(
                        rect.max - galley.size() - pad * 2.0 - Vec2::splat(6.0),
                        rect.max - Vec2::splat(6.0),
                    );
                    ui.painter().rect_filled(
                        label,
                        label.height() / 2.0,
                        Color32::from_black_alpha(140),
                    );
                    ui.painter().galley(label.min + pad, galley, Color32::WHITE);
                }
            }
            let hover = theme::animate(
                ui.ctx(),
                response.id,
                response.hovered(),
                theme::MOTION_QUICK,
            );
            if hover > 0.0 {
                ui.painter().rect_filled(
                    rect,
                    theme::RADIUS_CONTROL,
                    Color32::from_white_alpha((24.0 * hover) as u8),
                );
            }
        },
    );
    if picked.is_some() {
        pick_mark(
            ui,
            &palette,
            &response,
            &message.chat,
            &message.id,
            response.rect,
            false,
        );
    }
    let stamp = crate::util::chat_stamp(app.locale, message.timestamp);
    response.widget_info(|| {
        let what = if video {
            crate::i18n::gettext(app.locale, "Video")
        } else {
            crate::i18n::gettext(app.locale, "Photo")
        };
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{what}, {stamp}"))
    });
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if picked.is_some() {
        item_menu(
            app,
            &response,
            &message.chat,
            MediaTab::Media,
            Listed::Message(message),
        );
    }
    let picking = picked.is_some()
        && pick_click(
            ui.ctx(),
            &response,
            &message.chat,
            MediaTab::Media,
            &message.id,
        );
    if !picking && response.clicked() {
        go_to(app, message, overlay);
    }
}

/// Goes to a listed message. Over a narrow chat the panel would hide it,
/// so the panel closes, as the search pane folds.
fn go_to(app: &mut App, message: &Message, overlay: bool) {
    app.actions.push(Action::OpenMessage {
        chat: message.chat.clone(),
        message: message.id.clone(),
    });
    if overlay {
        app.actions.push(Action::CloseInfo);
    }
}

/// Paints the message's preview cropped to fill `rect`, and reports whether
/// there was one. The archived JPEG preview needs no download; a downloaded
/// picture without one goes through egui's file loader, as in the bubble. A
/// video without one keeps its placeholder: its file is not a picture.
fn thumbnail(
    ui: &egui::Ui,
    palette: &Palette,
    rect: Rect,
    message: &Message,
    uri: Option<&str>,
) -> bool {
    let image = match (&message.thumbnail, uri, &message.content) {
        (Some(bytes), Some(uri), _) => {
            crate::image_cache::include(ui.ctx(), uri, bytes);
            egui::Image::new(uri.to_owned())
        }
        (_, _, Content::Image { media, .. }) if media.path.is_some() => {
            let path = media.path.as_deref().expect("checked");
            widgets::fitted_image(ui, path, rect.size())
        }
        _ => return false,
    };
    cover(ui, palette, rect, image);
    true
}

/// Paints `image` cropped to fill `rect`.
fn cover(ui: &egui::Ui, palette: &Palette, rect: Rect, image: egui::Image<'_>) {
    // The texture's shape is known once it is decoded; until then the cell
    // is a plain surface rather than a stretched placeholder.
    let Ok(egui::load::TexturePoll::Ready { texture }) = image.load_for_size(ui.ctx(), rect.size())
    else {
        ui.painter()
            .rect_filled(rect, theme::RADIUS_CONTROL, palette.surface);
        return;
    };
    // Cover the square: the longer side is cropped at both ends.
    let (width, height) = (texture.size.x.max(1.0), texture.size.y.max(1.0));
    let uv = if width > height {
        let cut = (1.0 - height / width) / 2.0;
        Rect::from_min_max(pos2(cut, 0.0), pos2(1.0 - cut, 1.0))
    } else {
        let cut = (1.0 - width / height) / 2.0;
        Rect::from_min_max(pos2(0.0, cut), pos2(1.0, 1.0 - cut))
    };
    image
        .uv(uv)
        .corner_radius(theme::RADIUS_CONTROL)
        .paint_at(ui, rect);
}

/// The chat's documents, newest first: a file icon, the name, and its
/// pages, size and day. A row goes to its message, or is carried to another
/// chat.
fn docs_list(app: &mut App, ui: &mut egui::Ui, listing: &ChatMedia, overlay: bool) {
    let palette = app.palette;
    if listing.docs.is_empty() {
        widgets::empty_state(
            ui,
            &palette,
            Icon::FileText,
            &crate::i18n::gettext(app.locale, "No documents"),
            &crate::i18n::gettext(app.locale, "Files shared in this chat will show here."),
        );
        return;
    }
    let picked = picked(ui.ctx(), &listing.chat, MediaTab::Docs);
    // `show_rows` reads the spacing from outside its closure.
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical()
        .id_salt(("info-docs", listing.chat.as_str()))
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, listing.docs.len(), |ui, range| {
            for message in &listing.docs[range] {
                let Content::Document {
                    media,
                    file_name,
                    pages,
                    ..
                } = &message.content
                else {
                    continue;
                };
                let mut detail = Vec::new();
                if let Some(pages) = pages {
                    detail.push(
                        crate::i18n::ngettext(app.locale, "{} page", "{} pages", *pages)
                            .replace("{}", &pages.to_string()),
                    );
                }
                detail.push(crate::util::bytes(media.size));
                detail.push(crate::util::chat_stamp(app.locale, message.timestamp));
                let detail = detail.join(" · ");
                let row = Row {
                    icon: Icon::FileText,
                    title: file_name,
                    description: None,
                    detail: &detail,
                    picture: None,
                };
                let size = vec2(ui.available_width(), ROW_HEIGHT);
                let response = carriable(
                    ui,
                    &palette,
                    message,
                    size,
                    &picked,
                    |ui, rect, response| {
                        paint_row(ui, &palette, rect, response, &row);
                    },
                );
                pick_mark(
                    ui,
                    &palette,
                    &response,
                    &message.chat,
                    &message.id,
                    response.rect,
                    true,
                );
                let response = row_response(response, &row);
                item_menu(
                    app,
                    &response,
                    &message.chat,
                    MediaTab::Docs,
                    Listed::Message(message),
                );
                if !pick_click(
                    ui.ctx(),
                    &response,
                    &message.chat,
                    MediaTab::Docs,
                    &message.id,
                ) && response.clicked()
                {
                    go_to(app, message, overlay);
                }
            }
        });
}

/// The web links written in the chat, newest first: the preview's picture,
/// title and summary, or the address, and the site. A row opens the address
/// in the browser.
fn links_list(app: &mut App, ui: &mut egui::Ui, listing: &ChatMedia) {
    let palette = app.palette;
    if listing.links.is_empty() {
        widgets::empty_state(
            ui,
            &palette,
            Icon::ExternalLink,
            &crate::i18n::gettext(app.locale, "No links"),
            &crate::i18n::gettext(app.locale, "Links shared in this chat will show here."),
        );
        return;
    }
    let picked = picked(ui.ctx(), &listing.chat, MediaTab::Links);
    // `show_rows` reads the spacing from outside its closure.
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical()
        .id_salt(("info-links", listing.chat.as_str()))
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, listing.links.len(), |ui, range| {
            for link in &listing.links[range] {
                let title = link.title.as_deref().unwrap_or(&link.url);
                let detail = format!(
                    "{} · {}",
                    domain(&link.url),
                    crate::util::chat_stamp(app.locale, link.timestamp)
                );
                let uri = link_uri(&listing.chat, link);
                let picture = link.thumbnail.as_deref().zip(uri.as_deref());
                let row = Row {
                    icon: Icon::ExternalLink,
                    title,
                    description: link.description.as_deref(),
                    detail: &detail,
                    picture,
                };
                let start = ui.ctx().graphics(|graphics| {
                    graphics
                        .get(ui.layer_id())
                        .map_or(egui::layers::ShapeIdx(0), |list| list.next_idx())
                });
                let (rect, response) = ui.allocate_exact_size(
                    vec2(ui.available_width(), ROW_HEIGHT),
                    Sense::click_and_drag(),
                );
                if ui.is_rect_visible(rect) {
                    match super::carry::ghost(ui.ctx(), &listing.chat, &link.message) {
                        Some(opacity) => {
                            ui.scope(|ui| {
                                ui.multiply_opacity(opacity);
                                paint_row(ui, &palette, rect, &response, &row);
                            });
                        }
                        None => paint_row(ui, &palette, rect, &response, &row),
                    }
                }
                // Carried, it forwards the message the link was written in.
                super::carry::watch_listed_link(
                    ui,
                    &listing.chat,
                    &link.message,
                    &picked,
                    start,
                    rect,
                    palette.surface,
                );
                if response.drag_started() {
                    super::carry::lift_on_drag(ui.ctx(), &listing.chat, &link.message);
                }
                pick_mark(
                    ui,
                    &palette,
                    &response,
                    &listing.chat,
                    &link.message,
                    rect,
                    true,
                );
                let response = row_response(response, &row);
                item_menu(
                    app,
                    &response,
                    &listing.chat,
                    MediaTab::Links,
                    Listed::Link(link),
                );
                if !pick_click(
                    ui.ctx(),
                    &response,
                    &listing.chat,
                    MediaTab::Links,
                    &link.message,
                ) && response.clicked()
                {
                    app.actions.push(Action::ReadLink(link.url.clone()));
                }
            }
        });
}

/// The texture name a link's preview picture is drawn under, when it has one.
pub(crate) fn link_uri(chat: &str, link: &crate::model::ChatLink) -> Option<String> {
    link.thumbnail
        .as_ref()
        .map(|_| thumbnail_uri(chat, &format!("link-{}", link.message)))
}

/// What a document or link row shows.
struct Row<'a> {
    icon: Icon,
    title: &'a str,
    /// A line between the title and the detail, such as a link's summary.
    description: Option<&'a str>,
    detail: &'a str,
    /// A picture in place of the icon: its bytes and the texture name.
    picture: Option<(&'a [u8], &'a str)>,
}

/// A document or link row as a pointer and accessibility target, like a chat
/// row, not a Tab stop.
fn row_response(response: egui::Response, row: &Row<'_>) -> egui::Response {
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("{}, {}", row.title, row.detail),
        )
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Paints one document or link row: a tile with an icon or a picture, a
/// title, and the lines under it, with the chat list's hover behind it and
/// no rule under it.
fn paint_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    rect: Rect,
    response: &egui::Response,
    row: &Row<'_>,
) {
    if response.hovered() {
        widgets::highlight_card(
            ui,
            palette,
            rect.shrink2(vec2(MARGIN - 10.0, 3.0)),
            palette.surface_hover,
        );
    }
    let tile = Rect::from_center_size(
        pos2(rect.left() + MARGIN + 24.0, rect.center().y),
        Vec2::splat(48.0),
    );
    match row.picture {
        Some((bytes, uri)) => {
            crate::image_cache::include(ui.ctx(), uri, bytes);
            cover(ui, palette, tile, egui::Image::new(uri.to_owned()));
        }
        None => {
            ui.painter()
                .rect_filled(tile, theme::RADIUS_CONTROL, tile_fill(palette, 0.0));
            theme::paint_icon(ui, row.icon, tile, 20.0, palette.accent);
        }
    }
    let left = tile.right() + 14.0;
    let width = rect.right() - MARGIN - left;
    let mut lines = vec![(
        row.title,
        theme::medium(theme::TEXT_BODY),
        palette.text,
        18.0,
    )];
    if let Some(description) = row.description {
        lines.push((
            description,
            theme::regular(theme::TEXT_CAPTION),
            palette.secondary,
            17.0,
        ));
    }
    lines.push((
        row.detail,
        theme::regular(theme::TEXT_CAPTION),
        palette.dim,
        16.0,
    ));
    let gap = 3.0;
    let total: f32 = lines.iter().map(|line| line.3).sum::<f32>() + gap * (lines.len() - 1) as f32;
    let mut top = rect.center().y - total / 2.0;
    for (text, font, color, height) in lines {
        let line = widgets::line(ui, text, font, color, width, 1);
        line.paint(ui, pos2(left, top), color);
        top += height + gap;
    }
}

/// Says the open tab's list was cut, above it, when the archive held more
/// than it carries.
fn truncated_note(app: &App, ui: &mut egui::Ui) {
    let palette = app.palette;
    ui.add_space(crate::theme::SPACE_S);
    ui.horizontal(|ui| {
        ui.add_space(MARGIN);
        let line = widgets::line(
            ui,
            &crate::i18n::gettext(app.locale, "Only the newest items are listed."),
            theme::regular(theme::TEXT_CAPTION),
            palette.dim,
            ui.available_width() - MARGIN,
            2,
        );
        let (rect, _) = ui.allocate_exact_size(line.size(), Sense::hover());
        line.paint(ui, rect.min, palette.dim);
    });
    ui.add_space(crate::theme::SPACE_XS);
}

/// A tab's label. The words are short, so each carries the context that
/// tells a translator where it sits.
pub fn tab_label(app: &App, tab: MediaTab) -> String {
    match tab {
        MediaTab::Media => crate::i18n::pgettext(app.locale, "info tab", "Media"),
        MediaTab::Docs => crate::i18n::pgettext(app.locale, "info tab", "Docs"),
        MediaTab::Links => crate::i18n::pgettext(app.locale, "info tab", "Links"),
    }
    .into_owned()
}

/// The host an address opens, without a leading `www.`. It is parsed, not
/// sliced, so userinfo such as `bank.example@` cannot pose as the site.
pub fn domain(url: &str) -> String {
    let parsed = reqwest::Url::parse(url)
        .or_else(|_| reqwest::Url::parse(&format!("https://{url}")))
        .ok();
    match parsed.as_ref().and_then(reqwest::Url::host_str) {
        Some(host) => host.trim_start_matches("www.").to_owned(),
        None => url.to_owned(),
    }
}

/// The "Add member tag" / "Edit member tag" row at the top of the Members
/// section, showing the current tag when one is set.
fn member_tag_row(
    app: &mut App,
    ui: &mut egui::Ui,
    current: Option<&str>,
    stop: u8,
) -> egui::Response {
    let palette = app.palette;
    let subtitle = current
        .map(crate::group_admin::sanitize_member_tag_display)
        .filter(|tag| !tag.is_empty());
    let label = if subtitle.is_some() {
        crate::i18n::gettext(app.locale, "Edit member tag")
    } else {
        crate::i18n::gettext(app.locale, "Add member tag")
    };
    let height = if subtitle.is_some() { 48.0 } else { 40.0 };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let response = response.tab_stop(Stop::InfoControl(stop));
    theme::reveal_focus(&response);
    theme::focus_outline(ui, response.id, rect, 6.0);
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.as_ref()));
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter()
                .rect_filled(rect.expand2(vec2(6.0, 0.0)), 6.0, palette.surface_hover);
        }
        let tile =
            Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(32.0));
        ui.painter()
            .circle_filled(tile.center(), 16.0, palette.accent.gamma_multiply(0.16));
        theme::paint_icon(ui, Icon::Tag, tile, 17.0, palette.accent);
        let width = (rect.width() - 70.0).max(20.0);
        let line = widgets::line(
            ui,
            label.as_ref(),
            theme::medium(theme::TEXT_BODY),
            palette.text,
            width,
            1,
        );
        if let Some(subtitle) = subtitle {
            let detail = widgets::line(
                ui,
                &subtitle,
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
                width,
                1,
            );
            let total_h = line.size().y + 1.0 + detail.size().y;
            let top = rect.center().y - total_h / 2.0;
            line.paint(ui, pos2(tile.right() + 10.0, top), palette.text);
            detail.paint(
                ui,
                pos2(tile.right() + 10.0, top + line.size().y + 1.0),
                palette.secondary,
            );
        } else {
            line.paint(
                ui,
                pos2(tile.right() + 10.0, rect.center().y - line.size().y / 2.0),
                palette.text,
            );
        }
        let chevron = Rect::from_center_size(
            pos2(rect.right() - 15.0, rect.center().y),
            Vec2::splat(18.0),
        );
        theme::paint_icon(ui, Icon::ChevronRight, chevron, 18.0, palette.dim);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A row that leads somewhere: an icon in a round tile, a label, and a
/// chevron, as the panel's "Group permissions" and "Add members".
fn nav_row(app: &mut App, ui: &mut egui::Ui, icon: Icon, label: &str, stop: u8) -> egui::Response {
    let palette = app.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let response = response.tab_stop(Stop::InfoControl(stop));
    theme::reveal_focus(&response);
    theme::focus_outline(ui, response.id, rect, 6.0);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter()
                .rect_filled(rect.expand2(vec2(6.0, 0.0)), 6.0, palette.surface_hover);
        }
        let tile =
            Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(32.0));
        ui.painter()
            .circle_filled(tile.center(), 16.0, palette.accent.gamma_multiply(0.16));
        theme::paint_icon(ui, icon, tile, 17.0, palette.accent);
        let line = widgets::line(
            ui,
            label,
            theme::medium(theme::TEXT_BODY),
            palette.text,
            rect.width() - 70.0,
            1,
        );
        line.paint(
            ui,
            pos2(tile.right() + 10.0, rect.center().y - line.size().y / 2.0),
            palette.text,
        );
        let chevron = Rect::from_center_size(
            pos2(rect.right() - 15.0, rect.center().y),
            Vec2::splat(18.0),
        );
        theme::paint_icon(ui, Icon::ChevronRight, chevron, 18.0, palette.dim);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The group's invite link: the address, Copy link, and for admins Reset
/// link. It is asked for the first time the row is drawn.
fn invite_link(app: &mut App, ui: &mut egui::Ui, id: &str, can_reset: bool) {
    use crate::group_admin::LinkState;
    let palette = app.palette;
    let locale = app.locale;
    let state = app
        .info_invite
        .as_ref()
        .filter(|(chat, _)| chat == id)
        .map(|(_, state)| state.clone());
    if state.is_none() {
        app.actions.push(Action::FetchInviteLink(id.to_owned()));
    }
    let state = state.unwrap_or(LinkState::Loading);
    let response = ui.horizontal(|ui| {
        let (tile, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        ui.painter()
            .circle_filled(tile.center(), 16.0, palette.accent.gamma_multiply(0.16));
        theme::paint_icon(ui, Icon::Link, tile, 17.0, palette.accent);
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            theme::text(
                ui,
                crate::i18n::gettext(locale, "Invite via link"),
                theme::medium(theme::TEXT_BODY),
                palette.text,
            );
            match &state {
                LinkState::Loading => {
                    ui.horizontal(|ui| {
                        theme::spinner(ui, 12.0, palette.secondary);
                        theme::text(
                            ui,
                            crate::i18n::gettext(locale, "Getting the link…"),
                            theme::regular(theme::TEXT_CAPTION),
                            palette.dim,
                        );
                    });
                }
                LinkState::Known(link) => {
                    theme::selectable_text(
                        ui,
                        link.as_str(),
                        theme::regular(theme::TEXT_CAPTION),
                        palette.secondary,
                    );
                }
                LinkState::Failed(failure) => {
                    theme::paragraph(
                        ui,
                        failure.link_message(locale),
                        theme::regular(theme::TEXT_CAPTION),
                        palette.dim,
                    );
                }
            }
            ui.add_space(crate::theme::SPACE_XS);
            ui.horizontal_wrapped(|ui| {
                match &state {
                    LinkState::Failed(_) => {
                        let retry = crate::i18n::gettext(locale, "Try again");
                        if theme::soft_button(ui, &palette, Some(Icon::Refresh), &retry, false)
                            .tab_stop(Stop::InfoControl(COPY_LINK_STOP))
                            .clicked()
                        {
                            app.actions.push(Action::FetchInviteLink(id.to_owned()));
                        }
                    }
                    _ => {
                        let known = matches!(state, LinkState::Known(_));
                        let copy = crate::i18n::gettext(locale, "Copy link");
                        let copied = ui
                            .add_enabled_ui(known, |ui| {
                                theme::soft_button(ui, &palette, Some(Icon::Copy), &copy, false)
                                    .tab_stop(Stop::InfoControl(COPY_LINK_STOP))
                            })
                            .inner;
                        ui.ctx()
                            .data_mut(|data| data.insert_temp(copy_link_id(), copied.rect));
                        if copied.clicked() {
                            app.actions.push(Action::CopyInviteLink(id.to_owned()));
                        }
                    }
                }
                if can_reset {
                    let reset = crate::i18n::gettext(locale, "Reset link");
                    let loading = matches!(state, LinkState::Loading);
                    let button = ui
                        .add_enabled_ui(!loading, |ui| {
                            theme::soft_button(ui, &palette, Some(Icon::RotateLeft), &reset, false)
                                .tab_stop(Stop::InfoControl(RESET_LINK_STOP))
                        })
                        .inner;
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(reset_link_id(), button.rect));
                    if button.clicked() {
                        app.actions
                            .push(Action::ShowDialog(Dialog::ConfirmResetInviteLink(
                                id.to_owned(),
                            )));
                    }
                }
            });
        });
    });
    ui.ctx()
        .data_mut(|data| data.insert_temp(invite_link_id(), response.response.rect));
}

/// The member menu's items for `changes`, returning the one picked.
fn member_menu(
    ui: &mut egui::Ui,
    palette: &theme::Palette,
    locale: crate::i18n::Locale,
    changes: &[crate::group_admin::MemberChange],
) -> Option<crate::group_admin::MemberChange> {
    let mut picked = None;
    for change in changes {
        let (icon, label) = member_menu_item(locale, *change);
        if widgets::menu_item(ui, palette, Some(icon), &label) {
            picked = Some(*change);
        }
    }
    picked
}

fn member_menu_item(
    locale: crate::i18n::Locale,
    change: crate::group_admin::MemberChange,
) -> (Icon, String) {
    use crate::group_admin::MemberChange;
    match change {
        MemberChange::Promote => (
            Icon::Shield,
            crate::i18n::gettext(locale, "Make group admin").into_owned(),
        ),
        MemberChange::Demote => (
            Icon::ShieldOff,
            crate::i18n::gettext(locale, "Dismiss as admin").into_owned(),
        ),
        MemberChange::ShareHistory => (
            Icon::Forward,
            crate::i18n::gettext(locale, "Share recent messages").into_owned(),
        ),
        MemberChange::Remove => (
            Icon::UserMinus,
            crate::i18n::gettext(locale, "Remove from group").into_owned(),
        ),
    }
}

fn member_menu_width(
    ui: &egui::Ui,
    locale: crate::i18n::Locale,
    changes: &[crate::group_admin::MemberChange],
) -> f32 {
    let labels: Vec<String> = changes
        .iter()
        .map(|change| member_menu_item(locale, *change).1)
        .collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    widgets::menu_width(ui, &labels, true)
}

/// The group's permissions, for its admins: what members may do, as
/// WhatsApp's own "Group permissions" lists it. A switch moves once
/// WhatsApp accepts the change.
fn permissions_view(app: &mut App, ui: &mut egui::Ui, chat: &str, card: bool) {
    use crate::group_admin::Permission;
    let palette = app.palette;
    let locale = app.locale;
    let back = crate::i18n::gettext(locale, "Back");
    let title = crate::i18n::gettext(locale, "Group permissions");
    let focus_back = app.info_focus == Some(InfoFocus::Back);
    if focus_back {
        app.info_focus = None;
    }
    header(
        app,
        ui,
        Some((
            Icon::ChevronLeft,
            back.as_ref(),
            Action::ShowInfo(InfoView::Overview),
        )),
        &title,
        focus_back,
        card,
    );
    let values: Vec<(Permission, Option<bool>)> = app
        .chat(chat)
        .map(|row| {
            Permission::ALL
                .iter()
                .map(|permission| (*permission, permission.value(row)))
                .collect()
        })
        .unwrap_or_default();
    let saving = app.group_saving.contains(chat);
    let mut changed = None;
    egui::ScrollArea::vertical()
        .id_salt(("group-permissions", chat))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(MARGIN as i8, 12))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for (index, (permission, value)) in values.iter().enumerate() {
                        if index == 0 || *permission == Permission::ApproveMembers {
                            if index > 0 {
                                ui.add_space(crate::theme::SPACE_S);
                            }
                            let heading = if *permission == Permission::ApproveMembers {
                                crate::i18n::gettext(locale, "Admins can:")
                            } else {
                                crate::i18n::gettext(locale, "Members can:")
                            };
                            theme::text(
                                ui,
                                heading,
                                theme::medium(theme::TEXT_CAPTION),
                                palette.secondary,
                            );
                        }
                        let stop = TAB_STOP + index as u8;
                        if let Some(members) =
                            permission_row(app, ui, *permission, *value, !saving, stop)
                        {
                            changed = Some((*permission, members));
                        }
                    }
                    if saving {
                        theme::text(
                            ui,
                            crate::i18n::gettext(locale, "Saving…"),
                            theme::regular(theme::TEXT_CAPTION),
                            palette.dim,
                        );
                    }
                });
        });
    if let Some((permission, members)) = changed {
        app.actions.push(Action::SetGroupPermission {
            chat: chat.to_owned(),
            permission,
            members,
        });
    }
}

/// One permission: its label and line, and a switch. Returns the value
/// asked for when the switch is turned.
fn permission_row(
    app: &App,
    ui: &mut egui::Ui,
    permission: crate::group_admin::Permission,
    value: Option<bool>,
    enabled: bool,
    stop: u8,
) -> Option<bool> {
    let palette = app.palette;
    let label = permission.label(app.locale);
    let description = permission.description(app.locale);
    let mut turned = None;
    let row = ui.horizontal(|ui| {
        let switch_room = 52.0;
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - switch_room).max(80.0));
            ui.spacing_mut().item_spacing.y = 2.0;
            let width = ui.available_width();
            let title = widgets::line(
                ui,
                &label,
                theme::medium(theme::TEXT_BODY),
                palette.text,
                width,
                2,
            );
            let (spot, _) = ui.allocate_exact_size(title.size(), Sense::hover());
            title.paint(ui, spot.min, palette.text);
            let line = widgets::line(
                ui,
                &description,
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
                width,
                usize::MAX,
            );
            let (spot, _) = ui.allocate_exact_size(line.size(), Sense::hover());
            line.paint(ui, spot.min, palette.secondary);
        });
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let mut on = value.unwrap_or(false);
            let response = ui
                .add_enabled_ui(enabled && value.is_some(), |ui| {
                    widgets::switch(ui, &palette, &mut on).tab_stop(Stop::InfoControl(stop))
                })
                .inner;
            theme::reveal_focus(&response);
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), on, &label)
            });
            ui.ctx()
                .data_mut(|data| data.insert_temp(permission_switch_id(permission), response.rect));
            if response.changed() {
                turned = Some(on);
            }
        });
    });
    let _ = row;
    ui.add_space(crate::theme::SPACE_XS);
    turned
}

/// Where the "Group permissions" row was drawn, for interaction tests.
pub fn permissions_row_id() -> egui::Id {
    egui::Id::new("group-permissions-row")
}

/// Where the "Add members" row was drawn, for interaction tests.
pub fn add_members_row_id() -> egui::Id {
    egui::Id::new("group-add-members-row")
}

/// Where the "Add member tag" / "Edit member tag" row was drawn, for
/// interaction tests.
pub fn member_tag_row_id() -> egui::Id {
    egui::Id::new("group-member-tag-row")
}

/// Where our own member row was drawn in the group's members list, for
/// interaction tests.
pub fn own_member_row_id() -> egui::Id {
    egui::Id::new("group-own-member-row")
}

/// Where the invite link block was drawn, for interaction tests.
pub fn invite_link_id() -> egui::Id {
    egui::Id::new("group-invite-link")
}

/// Where Copy link was drawn, for interaction tests.
pub fn copy_link_id() -> egui::Id {
    egui::Id::new("group-copy-link")
}

/// Where Reset link was drawn, for interaction tests.
pub fn reset_link_id() -> egui::Id {
    egui::Id::new("group-reset-link")
}

/// Where a permission's switch was drawn, for interaction tests.
pub fn permission_switch_id(permission: crate::group_admin::Permission) -> egui::Id {
    egui::Id::new(("group-permission", permission))
}

/// Where a member's menu button was drawn, for interaction tests.
#[cfg(any(test, feature = "demo"))]
pub fn member_menu_id(member: &str) -> egui::Id {
    egui::Id::new(("group-member-menu", member))
}

/// Where the pencil that renames a group was drawn, for interaction tests.
pub fn group_name_button_id() -> egui::Id {
    egui::Id::new("group-name-edit")
}

/// Where the group photo that opens its menu was drawn, for interaction tests.
pub fn group_photo_id() -> egui::Id {
    egui::Id::new("group-photo")
}

/// The group's big photo, which opens a menu to change or remove it.
fn group_photo(
    app: &App,
    ui: &mut egui::Ui,
    name: &str,
    id: &str,
    size: f32,
    picture: Option<&std::path::Path>,
) -> Option<Action> {
    let palette = app.palette;
    let label = crate::i18n::gettext(app.locale, "Change group photo");
    let response = widgets::clickable_avatar(ui, &palette, name, id, size, picture, &label)
        .tab_stop(Stop::InfoControl(PHOTO_STOP))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label.as_ref());
    ui.ctx()
        .data_mut(|data| data.insert_temp(group_photo_id(), response.rect));
    let change = crate::i18n::gettext(app.locale, "Change photo");
    let remove = crate::i18n::gettext(app.locale, "Remove photo");
    let width = widgets::menu_width(ui, &[change.as_ref(), remove.as_ref()], true);
    let mut chosen = None;
    egui::Popup::menu(&response)
        .width(width)
        .frame(widgets::menu_frame(&palette))
        .show_frosted(ui.ctx(), |ui| {
            if widgets::menu_item(ui, &palette, Some(Icon::Image), &change) {
                chosen = Some(Action::PickGroupPicture(id.to_owned()));
                ui.close();
            }
            // Only a photo that is there can be removed.
            if picture.is_some() && widgets::menu_item(ui, &palette, Some(Icon::Trash), &remove) {
                chosen = Some(Action::RemoveGroupPicture(id.to_owned()));
                ui.close();
            }
        });
    chosen
}

/// The group name being typed. Returns `Some(true)` when Enter or the check
/// submits it, `Some(false)` when the cross cancels it.
/// Selectable text with WhatsApp's markup whose web addresses open when
/// clicked, as they do in a message: the clicked address, if any.
fn linked_text(
    ui: &mut egui::Ui,
    palette: &theme::Palette,
    text: &str,
    size: f32,
    color: Color32,
) -> Option<String> {
    let style = crate::markup::Style {
        size,
        color,
        secondary: palette.secondary,
        link: palette.link,
        mention: palette.accent,
        emoji: crate::markup::emoji_sizes(size),
    };
    let laid = crate::markup::layout(ui, text, &[], &style, ui.available_width());
    let (rect, response) = ui.allocate_exact_size(laid.galley.size(), Sense::click_and_drag());
    // Register the emoji placements so a copy restores the original sequences.
    if let Some(rows) = ui.ctx().data(|data| {
        data.get_temp::<std::sync::Arc<std::sync::Mutex<Vec<crate::transcript::Row>>>>(
            egui::Id::new("copy-rows"),
        )
    }) {
        rows.lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(crate::transcript::Row {
                body: laid.galley.text().to_owned(),
                placements: laid.placements().to_vec(),
                ..Default::default()
            });
    }
    let visible = ui.is_rect_visible(rect);
    crate::markup::paint_selectable(ui, &laid, &response, rect.min, color, visible);
    let pos = response.hover_pos()?;
    // Past a line's end the nearest character would be its last one.
    laid.galley
        .rows
        .iter()
        .any(|row| Rect::from_min_size(rect.min + row.pos.to_vec2(), row.row.size).contains(pos))
        .then_some(())?;
    let cursor = laid.galley.cursor_from_pos(pos - rect.min);
    let url = laid.link_at(cursor.index.0)?;
    if url.starts_with("tel:") {
        return None;
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    response.clicked().then(|| url.to_owned())
}

/// The group description editor: a multi-line field with save and cancel.
/// Gives `Some(true)` to save, `Some(false)` to cancel, `None` while open.
fn group_description_field(app: &App, ui: &mut egui::Ui, draft: &mut String) -> Option<bool> {
    let palette = app.palette;
    let hint = crate::i18n::gettext(app.locale, "Group description");
    let field = Frame::new()
        .fill(palette.surface)
        .corner_radius(CornerRadius::same(theme::RADIUS))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(draft)
                    .id(group_description_field_id())
                    .hint_text(
                        egui::RichText::new(hint.as_ref())
                            .color(palette.dim)
                            .font(theme::regular(13.5)),
                    )
                    .font(theme::regular(13.5))
                    .text_color(palette.text)
                    .frame(Frame::NONE)
                    .char_limit(crate::model::GROUP_DESCRIPTION_LIMIT)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            )
        });
    theme::focus_outline(
        ui,
        field.inner.id,
        field.response.rect,
        f32::from(theme::RADIUS),
    );
    if ui.memory(|memory| memory.focused().is_none()) {
        field.inner.request_focus();
    }
    let mut outcome = None;
    ui.horizontal(|ui| {
        if theme::icon_button(
            ui,
            Icon::Check,
            18.0,
            palette.secondary,
            palette.accent,
            &crate::i18n::gettext(app.locale, "Save description"),
        )
        .clicked()
        {
            outcome = Some(true);
        }
        if theme::icon_button(
            ui,
            Icon::X,
            18.0,
            palette.secondary,
            palette.text,
            &crate::i18n::gettext(app.locale, "Cancel"),
        )
        .clicked()
        {
            outcome = Some(false);
        }
    });
    outcome
}

fn group_description_field_id() -> egui::Id {
    egui::Id::new("group-description-field")
}

fn group_name_field(app: &App, ui: &mut egui::Ui, draft: &mut String) -> Option<bool> {
    let palette = app.palette;
    let mut outcome = None;
    ui.horizontal(|ui| {
        let buttons = 2.0 * (18.0 + 12.0) + 2.0 * ui.spacing().item_spacing.x;
        let width = 240.0_f32.min(ui.available_width() - buttons);
        ui.add_space(((ui.available_width() - width - buttons) / 2.0).max(0.0));
        let format = egui::TextFormat::simple(theme::semibold(theme::TEXT_SECTION), palette.text);
        let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap: f32| {
            crate::bidi::layout_field(ui, text.as_str(), &format, wrap)
        };
        let align = if crate::bidi::base_rtl(draft) {
            Align::RIGHT
        } else {
            Align::LEFT
        };
        let hint = crate::i18n::gettext(app.locale, "Group name");
        let field = Frame::new()
            .fill(palette.surface)
            .corner_radius(CornerRadius::same(theme::RADIUS))
            .inner_margin(Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(draft)
                        .id(group_name_field_id())
                        .hint_text(
                            egui::RichText::new(hint.as_ref())
                                .color(palette.dim)
                                .font(theme::semibold(theme::TEXT_SECTION)),
                        )
                        .font(theme::semibold(theme::TEXT_SECTION))
                        .text_color(palette.text)
                        .frame(Frame::NONE)
                        // WhatsApp refuses longer names.
                        .char_limit(crate::model::GROUP_NAME_LIMIT)
                        .desired_width(width - 20.0)
                        .horizontal_align(align)
                        .layouter(&mut layouter),
                )
            });
        theme::focus_outline(
            ui,
            field.inner.id,
            field.response.rect,
            f32::from(theme::RADIUS),
        );
        // Read before focus is requested again below: egui answers
        // `lost_focus` from the current focus, not from this frame's input.
        if field.inner.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
            outcome = Some(true);
        } else if ui.memory(|memory| memory.focused().is_none()) {
            field.inner.request_focus();
        }
        if theme::icon_button(
            ui,
            Icon::Check,
            18.0,
            palette.secondary,
            palette.accent,
            &crate::i18n::gettext(app.locale, "Save name (Enter)"),
        )
        .clicked()
        {
            outcome = Some(true);
        }
        if theme::icon_button(
            ui,
            Icon::X,
            18.0,
            palette.secondary,
            palette.text,
            &crate::i18n::gettext(app.locale, "Cancel (Escape)"),
        )
        .clicked()
        {
            outcome = Some(false);
        }
    });
    outcome
}

/// The group name editor's text field.
pub fn group_name_field_id() -> egui::Id {
    egui::Id::new("group-name-field")
}

#[cfg(test)]
mod tests {
    use super::domain;

    #[test]
    fn a_links_site_drops_the_scheme_the_www_and_the_path() {
        assert_eq!(domain("https://spotifast.rocks/"), "spotifast.rocks");
        assert_eq!(
            domain("https://www.rust-lang.org/learn?x=1"),
            "rust-lang.org"
        );
        assert_eq!(domain("engine.rocks#top"), "engine.rocks");
    }

    #[test]
    fn a_links_site_is_the_host_the_browser_opens_not_its_userinfo() {
        assert_eq!(
            domain("https://bank.example@attacker.example/path"),
            "attacker.example"
        );
        assert_eq!(
            domain("https://user:pass@www.attacker.example:8080/"),
            "attacker.example"
        );
    }

    #[test]
    fn groups_in_common_are_the_groups_we_still_share_by_name() {
        use crate::model::Chat;
        let directory = tempfile::tempdir().unwrap();
        let (mut app, _events) = crate::app::App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        let me = "15550001111@s.whatsapp.net";
        app.me = Some(me.to_owned());
        let ada = "1@s.whatsapp.net";
        let group = |id: &str, name: &str, members: &[&str]| {
            let mut chat = Chat::new(id.into(), name.into());
            chat.group_subject_known = true;
            chat.participants = members.iter().map(|member| (*member).to_owned()).collect();
            chat
        };
        let mut left = group("3@g.us", "Left", &[ada, me]);
        left.left = true;
        let mut locked = group("4@g.us", "Locked", &[ada, me]);
        locked.locked = true;
        app.chats = vec![
            group("1@g.us", "Zeta", &[ada, "2@s.whatsapp.net", me]),
            group("2@g.us", "alpha", &[ada, me]),
            group("5@g.us", "Without Ada", &["2@s.whatsapp.net", me]),
            // A member list without us: Ada is still in it, we are not.
            group("6@g.us", "Removed", &[ada]),
            left,
            locked,
            Chat::new(ada.into(), "Ada".into()),
        ];
        let names: Vec<String> = super::groups_in_common(&app, ada)
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        assert_eq!(names, ["alpha", "Zeta"]);
        assert!(super::groups_in_common(&app, "9@s.whatsapp.net").is_empty());
    }
}
