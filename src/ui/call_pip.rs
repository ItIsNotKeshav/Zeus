//! Picture in picture for a call: a small window that floats above every
//! other one with the call in it, so the reader can work elsewhere and still
//! see the call and steer it. The app opens and closes it (`App::call_pip`);
//! this module only draws it and pushes [`Action`]s.
//!
//! The window is the card: the peer's picture covering it, or their face and
//! the call's length on a voice call, a small grid on a group call, and our
//! own camera in the corner. Controls come up while the pointer is over it
//! (and for a moment after it leaves): a Mac window's red, yellow and green
//! buttons at the top left on every system (red asks to hang up, yellow
//! minimises the call to the main window's strip, green returns to the call
//! screen in the main window) with the name and length
//! beside them, mute, the camera and hang up along the bottom. The app opens
//! it on its own; nothing here does. A drag anywhere else moves the window,
//! and its edges resize it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use egui::{
    Align, Color32, CornerRadius, Layout, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2,
};

use super::{call, widgets};
use crate::app::{App, CallPerson};
use crate::calls::CallUpdate;
use crate::i18n::{Locale, gettext};
use crate::model::Action;
use crate::theme::{self, Icon, Palette};

/// The window's first size: 16:9, as most pictures are.
const SIZE: Vec2 = vec2(360.0, 202.0);
/// The least it shrinks to.
const MIN_SIZE: Vec2 = vec2(240.0, 135.0);
/// Between the window and the screen's side edge where it first opens.
const MARGIN: f32 = 24.0;
/// Between the window and the screen's bottom edge where it first opens: more
/// than at the side, so it clears a Dock or taskbar along the bottom.
const MARGIN_BOTTOM: f32 = 72.0;
/// The card's corners.
const RADIUS: u8 = 12;
/// The corners of a tile or of our own camera inside it.
const INNER_RADIUS: u8 = 8;
/// The round controls along the bottom.
const BUTTON: f32 = 36.0;
/// Between two of them.
const BUTTON_GAP: f32 = 12.0;
/// Between the card's edges and what sits along them.
const EDGE: f32 = 8.0;
/// The band along the top the name and the top buttons sit in, which the
/// tests check the controls against.
#[cfg(test)]
const BAR: f32 = 40.0;
/// How long the controls stay after the pointer leaves, in seconds.
const LINGER: f64 = 1.5;
/// How much of the card's width our own camera may take.
const INSET_SHARE: f32 = 0.26;
/// Between the tiles of a group call.
const GAP: f32 = 4.0;
/// The most tiles a group call shows here; the last counts the rest.
const MAX_TILES: usize = 4;
/// How far in from the card's edges a press resizes the window.
const GRIP: f32 = 6.0;
/// The corners' resize handles.
const GRIP_CORNER: f32 = 14.0;
/// A picture covers the card while its shape is within this factor of the
/// card's; past it (a phone's upright picture in a wide window) it is shown
/// whole, on black, so nobody's face is cut away.
const COVER_LIMIT: f32 = 1.4;
/// The muted sign in the top corner.
const BADGE: f32 = 22.0;
/// Height of the hover pill showing that the other side muted their mic.
const PEER_MUTED_PILL_HEIGHT: f32 = 22.0;

fn viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("zeus-call-pip")
}

fn state_id() -> egui::Id {
    egui::Id::new("call-pip")
}

fn spawn_id() -> egui::Id {
    state_id().with("spawn")
}

fn hovered_at_id() -> egui::Id {
    state_id().with("hovered-at")
}

fn confirm_hangup_id() -> egui::Id {
    state_id().with("confirm-hangup")
}

/// Where the window was first put, worked out once each time it opens. It
/// never changes while the window is up: the window's description keeps it,
/// and a change there would move the window from where the reader put it.
#[derive(Clone, Copy, Debug)]
struct Spawn(Option<Pos2>);

/// What the window shows of the call, taken from the app before the window
/// borrows it.
struct Shown {
    locale: Locale,
    palette: Palette,
    peer: String,
    picture: Option<PathBuf>,
    people: Vec<CallPerson>,
    me: Option<CallPerson>,
}

/// Draws the picture in picture window while the app has one open for a
/// call, and lets it go otherwise. Called with the main window's frame, so it
/// redraws with it. Nothing shows while the app lock is on.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(call) = app.call.clone().filter(|_| app.call_pip.is_some()) else {
        ctx.data_mut(|data| {
            data.remove::<Spawn>(spawn_id());
            data.remove::<f64>(hovered_at_id());
            data.remove::<bool>(confirm_hangup_id());
        });
        return;
    };
    if app.app_lock.is_locked() {
        ctx.data_mut(|data| data.remove::<bool>(confirm_hangup_id()));
        return;
    }
    let spawn = match ctx.data(|data| data.get_temp::<Spawn>(spawn_id())) {
        Some(spawn) => spawn,
        None => {
            // The bottom right of the screen the main window is on.
            let monitor = ctx.input(|input| input.viewport().monitor_size);
            let spawn = Spawn(monitor.map(|monitor| spawn_position(monitor, SIZE)));
            // The controls show for a moment as it opens, so it reads as
            // something to steer rather than a picture.
            let now = ctx.input(|input| input.time);
            ctx.data_mut(|data| {
                data.insert_temp(spawn_id(), spawn);
                data.insert_temp(hovered_at_id(), now);
            });
            spawn
        }
    };
    let shown = Shown {
        locale: app.locale,
        palette: app.palette,
        peer: app.call_name(),
        picture: app.call_avatar(),
        people: app.call_people(),
        me: app.call_self(),
    };
    // See-through only where the main window is: its GL config then has an
    // alpha channel, and the card's corners can be round.
    let see_through = crate::backdrop::window_is_transparent();
    let title = gettext(shown.locale, "Zeus picture in picture");
    let mut builder = egui::ViewportBuilder::default()
        .with_title(title.as_ref())
        .with_inner_size(SIZE)
        .with_min_inner_size(MIN_SIZE)
        .with_decorations(false)
        .with_transparent(see_through)
        .with_resizable(true)
        .with_taskbar(false)
        .with_has_shadow(true)
        .with_active(false)
        .with_always_on_top();
    if let Some(at) = spawn.0 {
        builder = builder.with_position(at);
    }
    // Unlike the bubbles, not kept to one desktop: macOS lets a borderless
    // window on top follow the reader to whichever Space they switch to and
    // over an app in full screen, which is where a floating call belongs.
    ctx.show_viewport_immediate(viewport_id(), builder, |ui, class| {
        if class == egui::ViewportClass::Immediate
            && ui.ctx().input(|input| input.viewport().close_requested())
        {
            // Closing the window only stops floating the call.
            app.actions.push(Action::CloseCallPip);
            return;
        }
        let card = contents(app, ui, &call, &shown, see_through);
        // macOS clips the window itself, so its corners are round even when
        // the main window, and so this one, is opaque.
        crate::backdrop::float_without_activating(title.as_ref());
        crate::backdrop::round_window(title.as_ref(), f32::from(RADIUS));
        if see_through {
            // Windows frames even a borderless window with a hairline and
            // square corners: the window is cut down to the card.
            crate::backdrop::strip_window_frame(title.as_ref());
            crate::backdrop::shape_window(
                title.as_ref(),
                &[(card, f32::from(RADIUS))],
                ui.ctx().pixels_per_point(),
            );
        }
    });
    // The call's length ticks while nothing else moves.
    ctx.request_repaint_after(Duration::from_millis(500));
}

/// Where the window first opens on a screen of `monitor` size: its bottom
/// right corner, clear of the edges, or the top left when it does not fit.
fn spawn_position(monitor: Vec2, size: Vec2) -> Pos2 {
    pos2(
        (monitor.x - size.x - MARGIN).max(0.0),
        (monitor.y - size.y - MARGIN_BOTTOM).max(0.0),
    )
}

/// Whether the controls are up: while the pointer is over the card, and for
/// [`LINGER`] seconds after it was last there.
fn controls_shown(pointer_in: bool, hovered_at: Option<f64>, now: f64) -> bool {
    pointer_in || linger_left(hovered_at, now).is_some()
}

/// How long the controls stay up after the pointer left, if they still do.
fn linger_left(hovered_at: Option<f64>, now: f64) -> Option<f64> {
    let left = hovered_at? + LINGER - now;
    (left > 0.0).then_some(left)
}

/// Whether a picture of `image` size covers a card of `card` size, cut down
/// on its long side, rather than being shown whole.
fn covers(image: Vec2, card: Vec2) -> bool {
    if image.x <= 0.0 || image.y <= 0.0 || card.x <= 0.0 || card.y <= 0.0 {
        return true;
    }
    let (picture, frame) = (image.x / image.y, card.x / card.y);
    picture.max(frame) / picture.min(frame) <= COVER_LIMIT
}

/// The window's resize handles along `card`'s edges and corners: the edges
/// first, then the corners, which are registered over them.
fn grips(card: Rect) -> [(Rect, egui::ResizeDirection, egui::CursorIcon); 8] {
    use egui::CursorIcon as C;
    use egui::ResizeDirection as D;
    let (l, r, t, b) = (card.left(), card.right(), card.top(), card.bottom());
    let c = GRIP_CORNER;
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
    [
        (rect(l + c, t, r - c, t + GRIP), D::North, C::ResizeNorth),
        (rect(l + c, b - GRIP, r - c, b), D::South, C::ResizeSouth),
        (rect(l, t + c, l + GRIP, b - c), D::West, C::ResizeWest),
        (rect(r - GRIP, t + c, r, b - c), D::East, C::ResizeEast),
        (rect(l, t, l + c, t + c), D::NorthWest, C::ResizeNorthWest),
        (rect(r - c, t, r, t + c), D::NorthEast, C::ResizeNorthEast),
        (rect(l, b - c, l + c, b), D::SouthWest, C::ResizeSouthWest),
        (rect(r - c, b - c, r, b), D::SouthEast, C::ResizeSouthEast),
    ]
}

/// Draws the card and its controls over the whole window, and returns the
/// card, which is what the window is cut down to.
fn contents(
    app: &mut App,
    ui: &mut egui::Ui,
    call: &CallUpdate,
    shown: &Shown,
    see_through: bool,
) -> Rect {
    let ctx = ui.ctx().clone();
    let palette = shown.palette;
    let card = ui.max_rect();
    let corners = CornerRadius::same(if see_through { RADIUS } else { 0 });
    let group = call.group.is_some() && shown.people.iter().any(|person| person.joined);
    let remote = (!group && call.video && call.remote_video)
        .then(|| app.call_remote_frame.clone())
        .flatten();
    // Words and buttons over pictures are white on a dark scrim, whichever
    // the theme, because the pictures are not themed.
    let over_picture = remote.is_some() || group;
    // A peer's picture sits on black, as any video does.
    let ground = if remote.is_some() {
        Color32::BLACK
    } else {
        palette.window.to_opaque()
    };
    ui.painter().rect_filled(card, corners, ground);

    let confirming = if call.phase.is_live() {
        ctx.data(|data| data.get_temp::<bool>(confirm_hangup_id()).unwrap_or(false))
    } else {
        ctx.data_mut(|data| data.remove::<bool>(confirm_hangup_id()));
        false
    };

    // The card itself is the window's handle: registered first, so every
    // button drawn over it wins its clicks.
    let background = ui.interact(card, state_id().with("card"), Sense::click_and_drag());
    if !confirming && background.drag_started() {
        // The platform moves the window with the pointer from here.
        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if !confirming && background.dragged() {
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if !confirming && background.hovered() {
        ctx.set_cursor_icon(egui::CursorIcon::Grab);
    }
    for (index, (rect, direction, cursor)) in grips(card).into_iter().enumerate() {
        if confirming {
            break;
        }
        let grip = ui.interact(rect, state_id().with(("grip", index)), Sense::drag());
        if grip.hovered() || grip.dragged() {
            ctx.set_cursor_icon(cursor);
        }
        if grip.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));
        }
    }

    // Whether the controls are up, eased in and out.
    let now = ctx.input(|input| input.time);
    let pointer_in = ctx
        .input(|input| input.pointer.hover_pos())
        .is_some_and(|pointer| card.contains(pointer));
    if pointer_in {
        ctx.data_mut(|data| data.insert_temp(hovered_at_id(), now));
    }
    let hovered_at = ctx.data(|data| data.get_temp::<f64>(hovered_at_id()));
    let wanted = controls_shown(pointer_in, hovered_at, now) || background.dragged();
    if !pointer_in && let Some(left) = linger_left(hovered_at, now) {
        ctx.request_repaint_after(Duration::from_secs_f64(left));
    }
    let reveal = theme::animate(&ctx, state_id().with("reveal"), wanted, theme::MOTION_QUICK);

    if group {
        group_tiles(app, ui, call, shown, card);
    } else if let Some(image) = &remote {
        let size = call::image_size(image);
        let texture = call::call_texture(
            ui,
            &mut app.call_remote_texture,
            "zapfast-call-remote",
            image,
        );
        if covers(size, card.size()) {
            egui::Image::new((texture, card.size()))
                .uv(call::cover_uv(size, card.size()))
                .corner_radius(corners)
                .paint_at(ui, card);
        } else {
            let at = call::fit_inside(card, size);
            egui::Image::new((texture, at.size()))
                .corner_radius(corners)
                .paint_at(ui, at);
        }
    } else {
        voice(ui, call, shown, card, reveal);
    }
    if !group {
        // Lifted clear of the controls while they are up.
        own_inset(app, ui, call, &palette, card, reveal * (BUTTON + EDGE));
    }
    if call.muted {
        // Always in sight: a muted microphone is easy to forget. Top right,
        // clear of the window buttons on the left.
        let at = badge_rect(card);
        ui.painter()
            .circle_filled(at.center(), BADGE / 2.0, palette.danger);
        theme::paint_icon(ui, Icon::MicOff, at, 12.0, Color32::WHITE);
    }
    if confirming {
        hangup_prompt(app, ui, shown, card, corners);
    } else if reveal > 0.01 {
        let mut layer = ui.new_child(egui::UiBuilder::new().max_rect(card));
        layer.set_opacity(reveal);
        controls(app, &mut layer, call, shown, card, over_picture, corners);
    }
    card
}

/// A voice call, or a video call while the peer's camera is off: their face,
/// name and the call's length, in the middle, as large as the window allows.
/// `reveal` lifts them a little as the controls come up beneath.
fn voice(ui: &egui::Ui, call: &CallUpdate, shown: &Shown, card: Rect, reveal: f32) {
    let palette = shown.palette;
    let scale = (card.height() / SIZE.y).clamp(0.75, 2.2);
    let text_scale = scale.min(1.6);
    let face = (64.0 * scale).min(card.width() * 0.4);
    let width = (card.width() - 32.0).max(40.0);
    let name = widgets::line(
        ui,
        &shown.peer,
        theme::semibold(15.0 * text_scale),
        palette.text,
        width,
        1,
    );
    let status = widgets::line(
        ui,
        &call::status(shown.locale, call),
        theme::medium(12.0 * text_scale),
        palette.secondary,
        width,
        1,
    );
    let block = face + 10.0 + name.size().y + 2.0 + status.size().y;
    let top = card.center().y - block / 2.0 - reveal * 12.0;
    let face_rect =
        Rect::from_center_size(pos2(card.center().x, top + face / 2.0), Vec2::splat(face));
    if call.group.as_ref().is_some_and(|group| group.link) {
        // A call link has no chat and no face: its own sign instead.
        call::paint_link_avatar(ui, &palette, face_rect);
    } else {
        widgets::paint_avatar(
            ui,
            &palette,
            face_rect,
            &shown.peer,
            &call.chat,
            shown.picture.as_deref(),
        );
    }
    let name_at = pos2(
        card.center().x - name.size().x / 2.0,
        face_rect.bottom() + 10.0,
    );
    name.paint(ui, name_at, palette.text);
    status.paint(
        ui,
        pos2(
            card.center().x - status.size().x / 2.0,
            name_at.y + name.size().y + 2.0,
        ),
        palette.secondary,
    );
}

/// Our own camera, small in the bottom corner at its own shape, `lift`
/// points up from where it rests.
fn own_inset(
    app: &mut App,
    ui: &egui::Ui,
    call: &CallUpdate,
    palette: &Palette,
    card: Rect,
    lift: f32,
) {
    if !(call.video && call.camera_on) {
        return;
    }
    let Some(image) = app.call_local_frame.clone() else {
        return;
    };
    let bounds = Rect::from_min_size(
        card.min,
        vec2(card.width() * INSET_SHARE, card.height() * 0.42),
    );
    let size = call::fit_inside(bounds, call::image_size(&image)).size();
    let at = Rect::from_min_size(
        pos2(
            card.right() - EDGE - size.x,
            card.bottom() - EDGE - lift - size.y,
        ),
        size,
    );
    let texture = call::call_texture(
        ui,
        &mut app.call_local_texture,
        "zapfast-call-local",
        &image,
    );
    let corners = CornerRadius::same(INNER_RADIUS);
    ui.painter()
        .add(palette.float_shadow().as_shape(at, corners));
    // Mirrored: left and right swap, as a mirror shows a face.
    let mirror = Rect::from_min_max(pos2(1.0, 0.0), pos2(0.0, 1.0));
    egui::Image::new((texture, size))
        .uv(mirror)
        .corner_radius(corners)
        .paint_at(ui, at);
    ui.painter().rect_stroke(
        at,
        corners,
        Stroke::new(1.0, Color32::from_white_alpha(60)),
        StrokeKind::Outside,
    );
}

/// One tile of a group call's grid here.
enum Tile<'a> {
    Person(&'a CallPerson),
    /// Our own camera's picture.
    Me(Arc<egui::ColorImage>),
    /// Ourselves while our camera is off, or on a voice call.
    MyPhoto(&'a CallPerson),
    /// How many more are on the call than the grid holds.
    More(usize),
}

/// A group call: a small grid of those in it and ourselves, the last tile
/// counting the rest past [`MAX_TILES`].
fn group_tiles(app: &mut App, ui: &egui::Ui, call: &CallUpdate, shown: &Shown, card: Rect) {
    let palette = shown.palette;
    let camera = (call.video && call.camera_on)
        .then(|| app.call_local_frame.clone())
        .flatten();
    let mut tiles: Vec<Tile<'_>> = shown
        .people
        .iter()
        .filter(|person| person.joined)
        .map(Tile::Person)
        .collect();
    match (camera, shown.me.as_ref()) {
        (Some(image), _) => tiles.push(Tile::Me(image)),
        (None, Some(me)) => tiles.push(Tile::MyPhoto(me)),
        (None, None) => {}
    }
    if tiles.len() > MAX_TILES {
        let rest = tiles.len() - (MAX_TILES - 1);
        tiles.truncate(MAX_TILES - 1);
        tiles.push(Tile::More(rest));
    }
    let rects = call::tile_grid(tiles.len(), card.shrink(GAP), GAP);
    let you = gettext(shown.locale, "You").into_owned();
    let corners = CornerRadius::same(INNER_RADIUS);
    for (tile, rect) in tiles.into_iter().zip(rects) {
        match tile {
            Tile::Person(person) => match person
                .video
                .then(|| app.call_member_frames.get(&person.id).cloned())
                .flatten()
            {
                Some(image) => {
                    let mut kept = app.call_member_textures.remove(&person.id);
                    let texture = call::call_texture(ui, &mut kept, "zapfast-call-member", &image);
                    if let Some(kept) = kept {
                        app.call_member_textures.insert(person.id.clone(), kept);
                    }
                    picture_tile(
                        ui,
                        &person.name,
                        texture,
                        call::image_size(&image),
                        rect,
                        false,
                        person.sharing_screen,
                    );
                }
                None => face_tile(ui, &palette, person, rect),
            },
            Tile::Me(image) => {
                let texture = call::call_texture(
                    ui,
                    &mut app.call_local_texture,
                    "zapfast-call-local",
                    &image,
                );
                picture_tile(
                    ui,
                    &you,
                    texture,
                    call::image_size(&image),
                    rect,
                    true,
                    false,
                );
            }
            Tile::MyPhoto(me) => face_tile(ui, &palette, me, rect),
            Tile::More(rest) => {
                ui.painter()
                    .rect_filled(rect, corners, call::tile_fill(&palette));
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("+{rest}"),
                    theme::bold(theme::TEXT_SECTION),
                    palette.secondary,
                );
            }
        }
    }
}

/// A tile while its camera is on: the picture covers it, with the name on a
/// small plate in the corner.
fn picture_tile(
    ui: &egui::Ui,
    name: &str,
    texture: egui::TextureId,
    size: Vec2,
    rect: Rect,
    mirrored: bool,
    sharing: bool,
) {
    let (picture, uv) = call::tile_video_bounds(size, rect, mirrored, sharing);
    let radius = CornerRadius::same(INNER_RADIUS);
    if sharing {
        ui.painter().rect_filled(rect, radius, Color32::BLACK);
    }
    egui::Image::new((texture, picture.size()))
        .uv(uv)
        .corner_radius(radius)
        .paint_at(ui, picture);
    name_plate(ui, name, rect);
}

/// A tile without a picture: the person's photo in the middle, and their
/// name under it when the tile has room.
fn face_tile(ui: &egui::Ui, palette: &Palette, person: &CallPerson, rect: Rect) {
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(INNER_RADIUS),
        call::tile_fill(palette),
    );
    let face = (rect.height() * 0.45)
        .min(rect.width() * 0.4)
        .clamp(20.0, 96.0);
    let labelled = rect.height() >= 70.0;
    let name = labelled.then(|| {
        widgets::line(
            ui,
            &person.name,
            theme::semibold(theme::TEXT_MICRO),
            palette.text,
            (rect.width() - 12.0).max(20.0),
            1,
        )
    });
    let block = face + name.as_ref().map_or(0.0, |name| 6.0 + name.size().y);
    let top = rect.center().y - block / 2.0;
    let at = Rect::from_center_size(pos2(rect.center().x, top + face / 2.0), Vec2::splat(face));
    widgets::paint_avatar(
        ui,
        palette,
        at,
        &person.name,
        &person.id,
        person.picture.as_deref(),
    );
    if let Some(name) = name {
        name.paint(
            ui,
            pos2(rect.center().x - name.size().x / 2.0, at.bottom() + 6.0),
            palette.text,
        );
    }
}

/// A person's name on a dark plate in a tile's bottom corner.
fn name_plate(ui: &egui::Ui, name: &str, rect: Rect) {
    let label = ui.painter().layout_no_wrap(
        name.to_owned(),
        theme::semibold(theme::TEXT_MICRO),
        Color32::WHITE,
    );
    let width = label.size().x.min(rect.width() - 22.0).max(0.0);
    let plate = Rect::from_min_size(
        pos2(
            rect.left() + 5.0,
            rect.bottom() - 5.0 - label.size().y - 4.0,
        ),
        vec2(width + 10.0, label.size().y + 4.0),
    );
    ui.painter()
        .rect_filled(plate, CornerRadius::same(6), call::VIDEO_SCRIM);
    ui.painter()
        .with_clip_rect(plate.shrink2(vec2(5.0, 0.0)))
        .galley(
            pos2(plate.left() + 5.0, plate.top() + 2.0),
            label,
            Color32::WHITE,
        );
}

/// A shade along the top or the bottom of the card, `height` deep, fading
/// toward the middle, so white words and buttons read over any picture.
fn scrim(ui: &egui::Ui, card: Rect, height: f32, top: bool, corners: CornerRadius) {
    let dark = Color32::from_black_alpha(150);
    let painter = ui.painter();
    // The part inside the card's round corners is solid, cut to them; the
    // rest is a gradient.
    let round = f32::from(corners.nw.max(corners.sw));
    let (solid, fade) = if top {
        (
            Rect::from_min_max(card.min, pos2(card.right(), card.top() + round)),
            Rect::from_min_max(
                pos2(card.left(), card.top() + round),
                pos2(card.right(), card.top() + height),
            ),
        )
    } else {
        (
            Rect::from_min_max(pos2(card.left(), card.bottom() - round), card.max),
            Rect::from_min_max(
                pos2(card.left(), card.bottom() - height),
                pos2(card.right(), card.bottom() - round),
            ),
        )
    };
    if round > 0.0 {
        let cut = if top {
            CornerRadius {
                nw: corners.nw,
                ne: corners.ne,
                sw: 0,
                se: 0,
            }
        } else {
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: corners.sw,
                se: corners.se,
            }
        };
        painter.rect_filled(solid, cut, dark);
    }
    if fade.height() <= 0.0 {
        return;
    }
    let (upper, lower) = if top {
        (dark, Color32::TRANSPARENT)
    } else {
        (Color32::TRANSPARENT, dark)
    };
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(fade.left_top(), upper);
    mesh.colored_vertex(fade.right_top(), upper);
    mesh.colored_vertex(fade.left_bottom(), lower);
    mesh.colored_vertex(fade.right_bottom(), lower);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    painter.add(egui::Shape::mesh(mesh));
}

/// The controls over the card while the pointer is on it: the window's own
/// buttons at the top left with who and how long beside them, mute, the
/// camera and hang up along the bottom.
fn controls(
    app: &mut App,
    ui: &mut egui::Ui,
    call: &CallUpdate,
    shown: &Shown,
    card: Rect,
    over_picture: bool,
    corners: CornerRadius,
) {
    let locale = shown.locale;
    let palette = shown.palette;
    if over_picture {
        scrim(ui, card, BUTTON + 2.0 * EDGE + 20.0, false, corners);
    }
    // Top left: the window's own buttons, as a Mac window's.
    window_buttons(app, ui, call.phase.is_live(), locale, card);
    // Beside them, over a picture: the name and the call's length, words
    // only. A voice call already shows them in the middle.
    if over_picture {
        let left = title_left(card);
        let right = if call.muted {
            badge_rect(card).left() - 6.0
        } else {
            card.right() - EDGE
        };
        let room = (right - left).max(0.0);
        let status = widgets::line(
            ui,
            &call::status(locale, call),
            theme::medium(theme::TEXT_CONTROL),
            Color32::from_white_alpha(220),
            room,
            1,
        );
        let name_room = (room - status.size().x - 6.0).max(0.0);
        if name_room >= 24.0 {
            let name = widgets::line(
                ui,
                &shown.peer,
                theme::semibold(theme::TEXT_SECTION),
                Color32::WHITE,
                name_room,
                1,
            );
            let middle = lights(card)[0].center().y;
            let shadow = Color32::from_black_alpha(140);
            let name_pos = pos2(left, middle - name.size().y / 2.0);
            let status_pos = pos2(left + name.size().x + 6.0, middle - status.size().y / 2.0);
            ui.painter().galley_with_override_text_color(
                name_pos + vec2(0.0, 1.0),
                name.galley.clone(),
                shadow,
            );
            name.paint(ui, name_pos, Color32::WHITE);
            ui.painter().galley_with_override_text_color(
                status_pos + vec2(0.0, 1.0),
                status.galley.clone(),
                shadow,
            );
            status.paint(ui, status_pos, Color32::from_white_alpha(220));
        }
    }

    // On video calls, show when the other side muted their microphone.
    if let Some(notice) = peer_muted_notice(call, shown) {
        paint_peer_muted_pill(ui, call, shown, &notice, card, over_picture);
    }

    // Along the bottom, in the middle: mute, the camera, hang up.
    let share = call.can_share_screen();
    let count = 2.0 + f32::from(u8::from(call.video) + u8::from(share));
    let width = count * BUTTON + (count - 1.0) * BUTTON_GAP;
    let row = Rect::from_min_size(
        pos2(card.center().x - width / 2.0, card.bottom() - EDGE - BUTTON),
        vec2(width, BUTTON),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(row)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = BUTTON_GAP;
            let connected = call.phase.is_connected();
            let (icon, tip) = if call.muted {
                (Icon::MicOff, gettext(locale, "Unmute"))
            } else {
                (Icon::Mic, gettext(locale, "Mute"))
            };
            if round_button(
                ui,
                icon,
                call.muted,
                over_picture,
                &palette,
                &tip,
                connected,
            )
            .clicked()
            {
                app.actions.push(Action::SetCallMuted(!call.muted));
            }
            if call.video {
                let (icon, tip) = if call.camera_on {
                    (Icon::Video, gettext(locale, "Turn the camera off"))
                } else {
                    (Icon::VideoOff, gettext(locale, "Turn the camera on"))
                };
                if round_button(
                    ui,
                    icon,
                    !call.camera_on,
                    over_picture,
                    &palette,
                    &tip,
                    connected && call.screen_share != crate::calls::ScreenShare::Sharing,
                )
                .clicked()
                {
                    app.actions.push(Action::SetCallCamera(!call.camera_on));
                }
            }
            if share {
                let (tip, on) = call::screen_share_control(locale, call.screen_share);
                if round_button(ui, Icon::Monitor, !on, over_picture, &palette, &tip, true)
                    .clicked()
                {
                    app.actions.push(Action::SetCallScreenShare {
                        generation: call.generation,
                        on,
                    });
                }
            }
            let tip = gettext(locale, "Hang up");
            let live = call.phase.is_live();
            let hang_up = ui
                .add_enabled_ui(live, |ui| {
                    theme::circle_button(
                        ui,
                        Icon::PhoneOff,
                        BUTTON,
                        palette.danger,
                        theme::blend(palette.danger, Color32::WHITE, 0.12),
                        Color32::WHITE,
                        &tip,
                    )
                })
                .inner;
            if hang_up.clicked() {
                app.actions.push(Action::HangupCall);
            }
        },
    );
}

/// Label shown on hover in a video call PiP when the other party muted their
/// microphone. Returns `None` for voice calls or when nobody else is muted.
fn peer_muted_notice(call: &CallUpdate, shown: &Shown) -> Option<String> {
    if !call.video {
        return None;
    }
    let locale = shown.locale;
    if call.group.is_some() {
        let muted: Vec<&str> = shown
            .people
            .iter()
            .filter(|person| person.joined && person.muted)
            .map(|person| person.name.as_str())
            .collect();
        return match muted.as_slice() {
            [] => None,
            [one] => Some(gettext(locale, "{name} is muted").replace("{name}", one)),
            [first, rest @ ..] => Some(
                gettext(locale, "{name} +{count} muted")
                    .replace("{name}", first)
                    .replace("{count}", &rest.len().to_string()),
            ),
        };
    }
    if !call.peer_muted {
        return None;
    }
    if shown.peer.is_empty() {
        Some(gettext(locale, "Muted").into_owned())
    } else {
        Some(gettext(locale, "{name} is muted").replace("{name}", &shown.peer))
    }
}

/// Horizontal bounds inside `card` available for the peer-muted hover pill.
fn peer_muted_bounds(
    card: Rect,
    over_picture: bool,
    own_inset_shown: bool,
    own_muted: bool,
) -> (f32, f32) {
    if over_picture {
        let left = card.left() + EDGE;
        let right = if own_inset_shown {
            card.right() - EDGE - card.width() * INSET_SHARE - 6.0
        } else {
            card.right() - EDGE
        };
        (left, right.max(left))
    } else {
        let left = title_left(card);
        let right = if own_muted {
            badge_rect(card).left() - 6.0
        } else {
            card.right() - EDGE
        };
        (left, right.max(left))
    }
}

/// Placement of the peer-muted hover pill of `pill_width` inside `card`.
fn peer_muted_pill_rect(
    card: Rect,
    pill_width: f32,
    over_picture: bool,
    own_inset_shown: bool,
    own_muted: bool,
) -> Rect {
    let (left_bound, right_bound) =
        peer_muted_bounds(card, over_picture, own_inset_shown, own_muted);
    let width = pill_width.min((right_bound - left_bound).max(0.0));
    if over_picture {
        let row_top = card.bottom() - EDGE - BUTTON;
        let top = row_top - 8.0 - PEER_MUTED_PILL_HEIGHT;
        let left = (card.center().x - width / 2.0)
            .min(right_bound - width)
            .max(left_bound);
        Rect::from_min_size(pos2(left, top), vec2(width, PEER_MUTED_PILL_HEIGHT))
    } else {
        let middle = lights(card)[0].center().y;
        let left = (right_bound - width).max(left_bound);
        Rect::from_min_size(
            pos2(left, middle - PEER_MUTED_PILL_HEIGHT / 2.0),
            vec2(width, PEER_MUTED_PILL_HEIGHT),
        )
    }
}

/// Draws the hover pill indicating that the other party muted their mic.
fn paint_peer_muted_pill(
    ui: &egui::Ui,
    call: &CallUpdate,
    shown: &Shown,
    notice: &str,
    card: Rect,
    over_picture: bool,
) {
    const PAD_X: f32 = 8.0;
    const ICON: f32 = 12.0;
    const ICON_GAP: f32 = 5.0;
    let own_inset_shown = call.group.is_none() && call.camera_on;
    let (left_bound, right_bound) =
        peer_muted_bounds(card, over_picture, own_inset_shown, call.muted);
    let max_text = (right_bound - left_bound - PAD_X * 2.0 - ICON - ICON_GAP).max(0.0);
    if max_text < 12.0 {
        return;
    }
    let palette = shown.palette;
    let (fill, stroke, tint) = if over_picture {
        (
            Color32::from_black_alpha(170),
            Stroke::new(0.5, Color32::from_white_alpha(35)),
            Color32::WHITE,
        )
    } else {
        (
            palette.surface_active,
            Stroke::new(0.5, palette.outline),
            palette.text,
        )
    };
    let font = theme::medium(theme::TEXT_CAPTION);
    let full = ui
        .painter()
        .layout_no_wrap(notice.to_owned(), font.clone(), tint);
    let shown_text = if full.size().x <= max_text {
        notice.to_owned()
    } else {
        gettext(shown.locale, "Mic muted").into_owned()
    };
    let line = widgets::line(ui, &shown_text, font, tint, max_text, 1);
    let pill_width = PAD_X * 2.0 + ICON + ICON_GAP + line.size().x;
    let pill = peer_muted_pill_rect(card, pill_width, over_picture, own_inset_shown, call.muted);
    let corners = CornerRadius::same((PEER_MUTED_PILL_HEIGHT / 2.0) as u8);
    ui.painter().rect_filled(pill, corners, fill);
    ui.painter()
        .rect_stroke(pill, corners, stroke, StrokeKind::Inside);
    let icon_rect = Rect::from_min_size(
        pos2(pill.left() + PAD_X, pill.center().y - ICON / 2.0),
        Vec2::splat(ICON),
    );
    theme::paint_icon(ui, Icon::MicOff, icon_rect, ICON, tint);
    line.paint(
        ui,
        pos2(
            icon_rect.right() + ICON_GAP,
            pill.center().y - line.size().y / 2.0,
        ),
        tint,
    );
}

/// The window buttons' dots, Mac sized.
const LIGHT: f32 = 12.0;
/// Between two of them.
const LIGHT_GAP: f32 = 8.0;
/// Between the card's top left corner and the first dot's edge.
const LIGHT_INSET: f32 = 12.0;
/// The red dot: asks to hang up the call inside the PiP window.
const LIGHT_RED: Color32 = Color32::from_rgb(0xFF, 0x5F, 0x57);
/// The yellow dot: minimise, leaving the call in the main window's strip.
const LIGHT_YELLOW: Color32 = Color32::from_rgb(0xFE, 0xBC, 0x2E);
/// The green dot: return to the call screen inside the main window (not OS
/// full screen).
const LIGHT_GREEN: Color32 = Color32::from_rgb(0x28, 0xC8, 0x40);

/// The red, yellow and green dots, left to right, in the card's top left corner.
fn lights(card: Rect) -> [Rect; 3] {
    let step = LIGHT + LIGHT_GAP;
    let first = Rect::from_min_size(card.min + Vec2::splat(LIGHT_INSET), Vec2::splat(LIGHT));
    [
        first,
        first.translate(vec2(step, 0.0)),
        first.translate(vec2(2.0 * step, 0.0)),
    ]
}

/// Where words along the top may start: right of the window buttons.
fn title_left(card: Rect) -> f32 {
    lights(card)[2].right() + LIGHT_INSET
}

/// The muted sign, in the card's top right corner.
fn badge_rect(card: Rect) -> Rect {
    Rect::from_min_size(
        pos2(card.right() - EDGE - BADGE, card.top() + EDGE),
        Vec2::splat(BADGE),
    )
}

/// The window's buttons, drawn the same on every system: red asks to hang up,
/// yellow minimises the call to the main window's strip, and green brings back
/// the call screen in the main window. Their signs show while the pointer is
/// over any of them, as a Mac's do.
fn window_buttons(app: &mut App, ui: &egui::Ui, live: bool, locale: Locale, card: Rect) {
    #[derive(Clone, Copy, Debug, Hash)]
    enum Light {
        Red,
        Yellow,
        Green,
    }

    let [red, yellow, green] = lights(card);
    let group = red.union(green).expand(4.0);
    let signs = ui.rect_contains_pointer(group);
    let ink = Color32::from_black_alpha(150);
    let buttons = [
        (red, LIGHT_RED, gettext(locale, "Hang up"), Light::Red),
        (
            yellow,
            LIGHT_YELLOW,
            gettext(locale, "Minimize"),
            Light::Yellow,
        ),
        (
            green,
            LIGHT_GREEN,
            gettext(locale, "Back to the call screen"),
            Light::Green,
        ),
    ];
    for (rect, fill, tip, kind) in buttons {
        let response = ui.interact(
            rect.expand(3.0),
            state_id().with(("light", kind)),
            Sense::click(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip.as_ref())
        });
        let pressed = response.is_pointer_button_down_on();
        let fill = if pressed {
            theme::blend(fill, Color32::BLACK, 0.18)
        } else {
            fill
        };
        let painter = ui.painter();
        painter.circle_filled(rect.center(), LIGHT / 2.0, fill);
        painter.circle_stroke(
            rect.center(),
            LIGHT / 2.0 - 0.25,
            Stroke::new(0.5, Color32::from_black_alpha(40)),
        );
        if signs {
            let c = rect.center();
            let stroke = Stroke::new(1.2, ink);
            match kind {
                Light::Red => {
                    let r = LIGHT * 0.2;
                    painter.line_segment([c + vec2(-r, -r), c + vec2(r, r)], stroke);
                    painter.line_segment([c + vec2(-r, r), c + vec2(r, -r)], stroke);
                }
                Light::Yellow => {
                    let r = LIGHT * 0.25;
                    painter.line_segment([c + vec2(-r, 0.0), c + vec2(r, 0.0)], stroke);
                }
                Light::Green => {
                    let r = LIGHT * 0.25;
                    painter.line_segment([c + vec2(-r, 0.0), c + vec2(r, 0.0)], stroke);
                    painter.line_segment([c + vec2(0.0, -r), c + vec2(0.0, r)], stroke);
                }
            }
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
        }
        if response.on_hover_text(tip.as_ref()).clicked() {
            match kind {
                Light::Red if live => {
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(confirm_hangup_id(), true));
                }
                Light::Red => {}
                Light::Yellow => app.actions.push(Action::CloseCallPip),
                Light::Green => app.actions.push(Action::ExpandCallPip),
            }
        }
    }
}

/// In-PiP confirmation overlay shown after pressing the red traffic light so a
/// misclick never hangs up the call or opens the main window.
fn hangup_prompt(
    app: &mut App,
    ui: &mut egui::Ui,
    shown: &Shown,
    card: Rect,
    corners: CornerRadius,
) {
    let ctx = ui.ctx().clone();
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        ctx.data_mut(|data| data.remove::<bool>(confirm_hangup_id()));
        return;
    }
    ui.painter()
        .rect_filled(card, corners, Color32::from_black_alpha(195));
    let _ = ui.interact(card, state_id().with("confirm-backdrop"), Sense::click());
    let inner = card.shrink(EDGE * 2.0);
    let locale = shown.locale;
    let prompt = gettext(locale, "Hang up this call?").into_owned();
    let cancel_label = gettext(locale, "Cancel").into_owned();
    let hang_up_label = gettext(locale, "Hang up").into_owned();
    let label = ui.painter().layout(
        prompt,
        theme::semibold(theme::TEXT_CONTROL),
        Color32::WHITE,
        inner.width().max(40.0),
    );
    let gap = 12.0;
    let button_height = 28.0;
    let total = label.size().y + gap + button_height;
    let top = inner.center().y - total / 2.0;
    let label_size = label.size();
    ui.painter().galley(
        pos2(inner.center().x - label_size.x / 2.0, top),
        label,
        Color32::WHITE,
    );
    let spacing = 8.0;
    let pad_x = 28.0;
    let cancel_w = ui
        .painter()
        .layout_no_wrap(
            cancel_label.clone(),
            theme::semibold(theme::TEXT_CAPTION),
            Color32::WHITE,
        )
        .size()
        .x
        + pad_x;
    let hang_up_w = ui
        .painter()
        .layout_no_wrap(
            hang_up_label.clone(),
            theme::semibold(theme::TEXT_CAPTION),
            Color32::WHITE,
        )
        .size()
        .x
        + pad_x;
    let cancel_btn = egui::Button::new(
        egui::RichText::new(cancel_label)
            .font(theme::semibold(theme::TEXT_CAPTION))
            .color(Color32::WHITE),
    )
    .fill(Color32::from_white_alpha(45))
    .corner_radius(CornerRadius::same(14))
    .frame(true);
    let hang_up_btn = egui::Button::new(
        egui::RichText::new(hang_up_label)
            .font(theme::semibold(theme::TEXT_CAPTION))
            .color(Color32::WHITE),
    )
    .fill(shown.palette.danger)
    .corner_radius(CornerRadius::same(14))
    .frame(true);
    let row = Rect::from_min_size(
        pos2(inner.left(), top + label_size.y + gap),
        vec2(inner.width(), button_height),
    );
    let group_w = (cancel_w + spacing + hang_up_w).min(row.width());
    let group = Rect::from_center_size(row.center(), vec2(group_w, button_height));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(group)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            if ui
                .add_sized(vec2(cancel_w, button_height), cancel_btn)
                .clicked()
            {
                ctx.data_mut(|data| data.remove::<bool>(confirm_hangup_id()));
            }
            if ui
                .add_sized(vec2(hang_up_w, button_height), hang_up_btn)
                .clicked()
            {
                ctx.data_mut(|data| data.remove::<bool>(confirm_hangup_id()));
                app.actions.push(Action::HangupCall);
            }
        },
    );
}

/// One round control along the bottom. `on` marks a control turned to its
/// exceptional state (muted, camera off), drawn filled in the light colour
/// as the call screen draws it.
fn round_button(
    ui: &mut egui::Ui,
    icon: Icon,
    on: bool,
    over_picture: bool,
    palette: &Palette,
    tip: &str,
    enabled: bool,
) -> egui::Response {
    let (fill, tint) = match (on, over_picture) {
        (true, true) => (Color32::WHITE, Color32::BLACK),
        (false, true) => (Color32::from_black_alpha(140), Color32::WHITE),
        (true, false) => (palette.text, palette.window),
        (false, false) => (palette.surface_active, palette.text),
    };
    ui.add_enabled_ui(enabled, |ui| {
        let hover = theme::blend(fill, tint, 0.12);
        let fill = if enabled {
            fill
        } else {
            fill.gamma_multiply(0.6)
        };
        theme::circle_button(ui, icon, BUTTON, fill, hover, tint, tip)
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_in_the_bottom_right_corner_clear_of_the_edges() {
        let at = spawn_position(vec2(1440.0, 900.0), SIZE);
        assert_eq!(
            at,
            pos2(1440.0 - SIZE.x - MARGIN, 900.0 - SIZE.y - MARGIN_BOTTOM)
        );
        // A screen too small for it puts it at the top left, never off it.
        assert_eq!(spawn_position(vec2(200.0, 100.0), SIZE), pos2(0.0, 0.0));
    }

    #[test]
    fn controls_linger_after_the_pointer_leaves() {
        assert!(controls_shown(true, None, 10.0));
        assert!(!controls_shown(false, None, 10.0));
        assert!(controls_shown(false, Some(9.0), 10.0));
        assert!(!controls_shown(false, Some(8.0), 10.0));
        let left = linger_left(Some(9.0), 10.0).expect("still up");
        assert!((left - 0.5).abs() < 1e-9);
    }

    #[test]
    fn an_upright_picture_is_shown_whole_in_a_wide_window() {
        assert!(covers(vec2(1280.0, 720.0), SIZE));
        assert!(covers(vec2(640.0, 480.0), SIZE));
        assert!(!covers(vec2(720.0, 1280.0), SIZE));
    }

    #[test]
    fn window_buttons_sit_top_left_before_the_title() {
        let card = Rect::from_min_size(Pos2::ZERO, SIZE);
        let [red, yellow, green] = lights(card);
        assert!(card.contains_rect(red) && card.contains_rect(yellow) && card.contains_rect(green));
        assert!(
            red.right() < yellow.left() && yellow.right() < green.left(),
            "ordered, apart"
        );
        assert!(red.top() < BAR && green.left() < card.center().x);
        assert!(title_left(card) > green.right());
        // The muted sign keeps to the other corner.
        assert!(badge_rect(card).left() > title_left(card));
        assert!(card.contains_rect(badge_rect(card)));
    }

    #[test]
    fn resize_grips_stay_inside_the_card() {
        let card = Rect::from_min_size(Pos2::ZERO, SIZE);
        for (rect, _, _) in grips(card) {
            assert!(card.contains_rect(rect), "{rect:?}");
            assert!(rect.is_positive(), "{rect:?}");
        }
    }

    #[test]
    fn peer_muted_notice_only_shows_on_video_calls_when_peer_is_muted() {
        let shown = Shown {
            locale: Locale::English,
            palette: Palette::dark(),
            peer: "Maya".to_owned(),
            picture: None,
            people: vec![
                CallPerson {
                    id: "1@s.whatsapp.net".to_owned(),
                    name: "Maya".to_owned(),
                    picture: None,
                    joined: true,
                    video: true,
                    muted: true,
                },
                CallPerson {
                    id: "2@s.whatsapp.net".to_owned(),
                    name: "Omar".to_owned(),
                    picture: None,
                    joined: false,
                    video: false,
                    muted: true,
                },
            ],
            me: None,
        };
        let mut voice = CallUpdate::placing(1, "1@s.whatsapp.net".to_owned(), false);
        voice.peer_muted = true;
        assert_eq!(peer_muted_notice(&voice, &shown), None);

        let mut video = CallUpdate::placing(2, "1@s.whatsapp.net".to_owned(), true);
        assert_eq!(peer_muted_notice(&video, &shown), None);
        video.peer_muted = true;
        assert_eq!(
            peer_muted_notice(&video, &shown).as_deref(),
            Some("Maya is muted")
        );

        let mut group = CallUpdate::placing(3, "g@g.us".to_owned(), true);
        group.group = Some(crate::calls::GroupCall::default());
        assert_eq!(
            peer_muted_notice(&group, &shown).as_deref(),
            Some("Maya is muted")
        );

        let mut multi = shown;
        multi.people[1].joined = true;
        assert_eq!(
            peer_muted_notice(&group, &multi).as_deref(),
            Some("Maya +1 muted")
        );
    }

    #[test]
    fn peer_muted_pill_stays_clear_of_controls_and_inset() {
        for size in [SIZE, MIN_SIZE] {
            let card = Rect::from_min_size(Pos2::ZERO, size);
            let row_top = card.bottom() - EDGE - BUTTON;
            let inset_left = card.right() - EDGE - card.width() * INSET_SHARE;

            let over = peer_muted_pill_rect(card, 110.0, true, true, false);
            assert!(card.contains_rect(over), "{size:?}: {over:?}");
            assert!(over.bottom() < row_top, "above bottom controls");
            assert!(over.right() < inset_left, "clear of own camera inset");

            let off = peer_muted_pill_rect(card, 110.0, false, false, true);
            assert!(card.contains_rect(off), "{size:?}: {off:?}");
            assert!(off.left() >= title_left(card), "right of traffic lights");
            assert!(off.right() < badge_rect(card).left(), "clear of own badge");
        }
    }
}
