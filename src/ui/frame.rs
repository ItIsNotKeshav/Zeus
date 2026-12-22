//! The window frame Zeus draws itself on GNOME under Wayland.
//!
//! GNOME gives a Wayland window no frame of its own (it offers no
//! server-side decorations), so without this winit draws a stand-in: a grey
//! bar with square corners that matches neither GNOME nor Zeus. Here the
//! window is made without decorations and transparent instead
//! (`main::native_options`), and Zeus draws what the frame would:
//!
//! - GNOME's round minimize, maximize and close buttons, in the desktop's
//!   button layout (read by `fastframe_titlebar::init`). With every button
//!   on the left they sit on the chat list's title line, the way the macOS
//!   traffic lights share the headers, and the headers that reach that
//!   corner leave them room (`left_inset`). With any on the right they go
//!   in a slim strip across the top (`strip_height`), so no header has to
//!   make room at its right end.
//! - Rounded corners: a last OpenGL pass clears the four corners outside a
//!   [`RADIUS`] arc to transparent, with a smooth edge, and a hairline border
//!   goes round the window. Both are left out while the window is
//!   maximized or full screen. Wayland gives an app no shadow it does not
//!   draw itself, and winit cannot keep a shadow margin outside the window,
//!   so there is none.
//! - The window's edges resize it (`fastframe_titlebar::resize`), and the
//!   headers' tops drag it.
//!
//! Settings > General > Experimental > Frameless window hides the buttons
//! until the pointer reaches the window's top edge. They come down from
//! above over the window, which never moves for them: in a strip of their
//! own that drags the window ([`FramelessWindow::Slide`]), or alone
//! ([`FramelessWindow::Overlay`]). The headers' tops drag the window
//! meanwhile.
//!
//! On Windows the window is made without the system's title bar, and the
//! buttons look as Windows draws them: square, flush with the window's top
//! right corner, close turning red. They sit in a strip in the window's own
//! colour above the chat card, while the list beside it runs to the window's
//! top ([`strip_beside_list`]); a window without that list has the strip all
//! the way across. DWM still rounds the corners and draws the shadow
//! (`round_corners`). The strip stays usable over a dialog or a viewer, as a
//! system title bar would: screens that fill the window lay themselves out
//! under it ([`under_caption`]).
//!
//! Frameless window works the same on all three. On macOS the traffic lights are
//! AppKit's own: Frameless window hides them (`traffic_lights_hidden`,
//! applied by `macos::traffic_lights`) until the pointer reaches the top,
//! and Slide down brings the same strip with them centred in it
//! (`traffic_lights_bar`).
//!
//! Document windows (`ui::documents`) have the same frame on Windows and GNOME
//! (`begin_document`, `finish_document`). Their row of tabs is their header:
//! it drags the window and makes room for the buttons ([`tab_row_room`]).
//! Hidden, the buttons come out only from the top edge, as the row has a
//! button of its own in that corner. On macOS they keep the system's title bar.
//!
//! `ZEUS_SYSTEM_FRAME=1` keeps the system's own frame on every platform,
//! should this one misbehave on a machine.

use std::sync::{Arc, Mutex, Weak};

use eframe::egui_glow;
use eframe::glow::{self, HasContext};
use egui::{Color32, Id, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use fastframe_titlebar::Button;

use crate::app::App;
use crate::settings::FramelessWindow;
use crate::theme::{self, Icon};

/// A round button's diameter, as GNOME's.
const BUTTON: f32 = 28.0;
/// The space between two buttons: Windows' touch.
const SPACING: f32 = if cfg!(windows) { 0.0 } else { 8.0 };
/// From the window's side edge to the nearest button.
const EDGE: f32 = 14.0;
/// Between the last button on the left and a header's title.
const AFTER: f32 = 12.0;
/// The strip across the top that holds buttons: always there for buttons on
/// the right, sliding down over the window for hidden ones. Tall enough that
/// a button as far from the side as from the top stays inside the window's
/// rounded corner (see the test below).
const STRIP: f32 = if cfg!(windows) { 36.0 } else { 42.0 };
/// A button in that strip: GNOME's own size, a little smaller than on the
/// title line; on Windows as wide as its caption buttons and as tall as the
/// strip.
const STRIP_BUTTON: egui::Vec2 = if cfg!(windows) {
    vec2(46.0, STRIP)
} else {
    vec2(24.0, 24.0)
};
/// The close button under the pointer, as Windows colours it.
const CLOSE_HOVER: Color32 = Color32::from_rgb(0xc4, 0x2b, 0x1c);
/// How far round the buttons the pointer still counts as near them, for the
/// frameless window's reveal.
const NEAR: f32 = 16.0;
/// How round the window's corners are: as round as the chat card inside the
/// window, so the two curves match.
pub const RADIUS: f32 = super::chats::CARD_RADIUS as f32;

fn env_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
}

/// Whether `ZEUS_SYSTEM_FRAME` asks for the system's own frame.
fn system_frame_forced() -> bool {
    env_set("ZEUS_SYSTEM_FRAME")
}

/// Whether this process should draw its own frame: on GNOME under Wayland
/// and on Windows always, unless `ZEUS_SYSTEM_FRAME` asks for the system's.
/// Decided before the first window is made.
pub fn wanted() -> bool {
    if system_frame_forced() {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        let wayland = env_set("WAYLAND_DISPLAY") || env_set("WAYLAND_SOCKET");
        wayland && fastframe_desktop::is_gnome()
    }
    #[cfg(not(target_os = "linux"))]
    {
        cfg!(windows)
    }
}

/// Whether Settings offers Frameless window here: where Zeus draws the frame
/// on Linux, on Windows and on macOS, unless `ZEUS_SYSTEM_FRAME` is set.
pub fn offered() -> bool {
    if cfg!(target_os = "linux") {
        fastframe_titlebar::enabled()
    } else {
        cfg!(any(windows, target_os = "macos")) && !system_frame_forced()
    }
}

/// Whether the window must be made transparent for the frame, so Zeus can
/// round its corners: on GNOME. DWM rounds them on Windows.
pub fn needs_transparency() -> bool {
    cfg!(target_os = "linux") && fastframe_titlebar::enabled()
}

/// Whether Zeus draws this window's frame now: chosen, on Linux or Windows,
/// and not in full screen.
pub fn drawn(ctx: &egui::Context) -> bool {
    cfg!(any(target_os = "linux", windows)) && fastframe_titlebar::visible(ctx)
}

/// Whether the macOS traffic lights should be hidden this frame: Frameless
/// window is on and the pointer is away from the top of the window, or a
/// screen covers the window, as the buttons Zeus draws elsewhere hide.
pub fn traffic_lights_hidden(ctx: &egui::Context) -> bool {
    let state = state(ctx);
    cfg!(target_os = "macos")
        && state.mode != FramelessWindow::Off
        && (state.shown < 0.5 || state.covered)
}

/// The height, in egui points, of the bar the macOS traffic lights centre
/// in while Slide down's strip is out, or `None` for their usual bar.
pub fn traffic_lights_bar(ctx: &egui::Context) -> Option<f32> {
    let state = state(ctx);
    (cfg!(target_os = "macos") && state.mode == FramelessWindow::Slide && state.shown > 0.0)
        .then_some(STRIP)
}

/// Whether the buttons stay on the headers' title line at the top left: all
/// of them on the left, and always in view. Hidden buttons come down from
/// the window's top edge instead.
pub fn in_headers(ctx: &egui::Context) -> bool {
    drawn(ctx)
        && is_main(ctx)
        && fastframe_titlebar::layout().right.is_empty()
        && state(ctx).mode == FramelessWindow::Off
}

/// Whether the headers' tops drag the window: wherever the buttons are on
/// the title line, whenever they hide, so the window can be moved without
/// bringing them out, and on Windows, where the list runs to the window's top.
pub fn drags_headers(ctx: &egui::Context) -> bool {
    drawn(ctx)
        && (cfg!(windows)
            || fastframe_titlebar::layout().right.is_empty()
            || state(ctx).mode != FramelessWindow::Off)
}

/// What this frame shows of the frame, set in [`begin`].
#[derive(Clone, Copy, Debug, PartialEq)]
struct State {
    mode: FramelessWindow,
    /// How far the buttons have appeared, 0 to 1.
    shown: f32,
    /// A screen over the whole window (a viewer, a call, a dialog) hides the
    /// buttons; it has its own controls where they would be.
    covered: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            mode: FramelessWindow::Off,
            shown: 1.0,
            covered: false,
        }
    }
}

/// Each window keeps its own: the main one, and each document window. Asks
/// the context which window this is, so never call it inside `ctx.data`: that
/// would take the lock twice and hang.
fn state_id(ctx: &egui::Context) -> Id {
    Id::new("window-frame").with(ctx.viewport_id())
}

/// Whether this is Zeus's main window, whose headers make room for the
/// buttons; a document window's row of tabs does instead ([`tab_row_room`]).
fn is_main(ctx: &egui::Context) -> bool {
    ctx.viewport_id() == egui::ViewportId::ROOT
}

fn state(ctx: &egui::Context) -> State {
    let (own, main) = (
        state_id(ctx),
        Id::new("window-frame").with(egui::ViewportId::ROOT),
    );
    // A window with the system's own frame goes by the main window's.
    ctx.data(|data| {
        data.get_temp::<State>(own)
            .or_else(|| data.get_temp::<State>(main))
    })
    .unwrap_or_default()
}

/// How far the buttons have appeared for the pointer: all the way unless
/// they hide.
fn reveal(ctx: &egui::Context, mode: FramelessWindow) -> f32 {
    if mode == FramelessWindow::Off {
        return 1.0;
    }
    // Measured before reading the pointer: asking the context for the
    // window's size inside `ctx.input` would take its lock twice and
    // hang the window.
    let zones = reveal_zones(ctx, mode, state(ctx).shown > 0.0);
    let near = ctx
        .input(|input| input.pointer.hover_pos())
        .is_some_and(|pointer| zones.iter().any(|zone| zone.contains(pointer)));
    theme::animate(ctx, state_id(ctx).with("reveal"), near, theme::MOTION_QUICK)
}

/// Settles what the frame shows this frame: the frameless choice, and how
/// far the buttons have appeared for the pointer. Call it before laying out
/// any header.
pub fn begin(app: &App, ctx: &egui::Context) {
    let fullscreen = ctx.input(|input| input.viewport().fullscreen.unwrap_or(false));
    let macos = cfg!(target_os = "macos") && !fullscreen && !system_frame_forced();
    if !drawn(ctx) && !macos {
        // Full screen on macOS: AppKit brings the traffic lights down with
        // the menu bar, so nothing of ours may keep them hidden.
        let id = state_id(ctx);
        ctx.data_mut(|data| data.insert_temp(id, State::default()));
        return;
    }
    let mode = app.settings.frameless_window;
    let shown = reveal(ctx, mode);
    // Windows' buttons in view stay over everything, each screen laid out
    // under them (`under_caption`).
    let covered = !(cfg!(windows) && mode == FramelessWindow::Off)
        && (app.dialog.is_some()
            || app.image_preview.is_some()
            || app.pdf_viewer.is_some()
            || app.picture_edit.is_some()
            || app.sticker_view.is_some()
            // The call screen has no close or minimize of its own, and on
            // macOS it leaves the traffic lights their corner.
            || (!cfg!(target_os = "macos") && app.call.is_some() && !app.call_surface_hidden));
    let id = state_id(ctx);
    ctx.data_mut(|data| {
        data.insert_temp(
            id,
            State {
                mode,
                shown,
                covered,
            },
        );
    });
}

fn row_width(count: usize, size: f32) -> f32 {
    if count == 0 {
        0.0
    } else {
        count as f32 * size + (count - 1) as f32 * SPACING
    }
}

/// The width from the window's left edge that the buttons on the headers'
/// title line take, with the gap after them: what a header starting at the
/// window's left edge leaves free before its title. Zero where they are not
/// on that line.
pub fn left_inset(ctx: &egui::Context) -> f32 {
    if !in_headers(ctx) {
        return 0.0;
    }
    let count = fastframe_titlebar::layout().left.len();
    if count == 0 {
        return 0.0;
    }
    EDGE + row_width(count, BUTTON) + AFTER
}

/// How far down the buttons on the title line reach, with a gap under them:
/// what the navigation rail leaves free at its top. Zero where they are not
/// on that line.
pub fn left_clearance(ctx: &egui::Context) -> f32 {
    if left_inset(ctx) <= 0.0 {
        return 0.0;
    }
    line_centre() + BUTTON / 2.0 + 6.0
}

/// Leaves the room [`left_inset`] asks for at the start of a header row,
/// counting what already lies between the window's left edge and the row.
pub fn clear_buttons(ui: &mut egui::Ui) {
    let inset = left_inset(ui.ctx());
    if inset <= 0.0 {
        return;
    }
    let from_edge = ui.cursor().min.x - ui.ctx().content_rect().left();
    let room = inset - from_edge;
    if room > 0.0 {
        ui.add_space(room);
    }
}

/// The height the strip across the top takes from the layout: only the one
/// always there for buttons on the right. Hidden buttons come down over the
/// window ([`FramelessWindow::Slide`] in a strip of their own) and move
/// nothing. Zero where there is none.
pub fn strip_height(ctx: &egui::Context) -> f32 {
    let layout_strip = drawn(ctx)
        && state(ctx).mode == FramelessWindow::Off
        && !fastframe_titlebar::layout().right.is_empty();
    if layout_strip { STRIP } else { 0.0 }
}

/// `screen` without the strip Windows' caption buttons stay in, for a screen
/// that fills the window: its own controls go below them. All of it where
/// the buttons hide for such a screen instead.
pub fn under_caption(ctx: &egui::Context, screen: Rect) -> Rect {
    if cfg!(windows) {
        screen.with_min_y(screen.top() + strip_height(ctx))
    } else {
        screen
    }
}

/// A button's size where the buttons are now: GNOME's title-line size, or
/// the strip's.
fn button_size(ctx: &egui::Context) -> egui::Vec2 {
    if in_headers(ctx) {
        vec2(BUTTON, BUTTON)
    } else {
        STRIP_BUTTON
    }
}

/// Where the headers' title line runs, from the window's top: the chat
/// list's title, and the chat header beside it, which drops to match.
fn line_centre() -> f32 {
    super::chats::HEADER_DROP + 8.0 + super::conversation::HEADER_ROW / 2.0
}

/// The buttons at each end and where they sit, `shown` of the way down
/// from above the window's top edge: on the headers' title line while they
/// stay there, else centred in the strip's height, coming down with it.
fn rows(ctx: &egui::Context, shown: f32) -> [(Rect, &'static [Button]); 2] {
    let window = ctx.content_rect();
    let layout = fastframe_titlebar::layout();
    let size = button_size(ctx);
    // In the strip, as far from the window's side as from its top.
    let edge = if in_headers(ctx) {
        EDGE
    } else {
        (STRIP - size.y) / 2.0
    };
    let centre = window.top()
        + if in_headers(ctx) {
            line_centre()
        } else {
            STRIP * shown - STRIP / 2.0
        };
    let left = Rect::from_min_size(
        pos2(window.left() + edge, centre - size.y / 2.0),
        vec2(row_width(layout.left.len(), size.x), size.y),
    );
    let right_width = row_width(layout.right.len(), size.x);
    let right = Rect::from_min_size(
        pos2(window.right() - edge - right_width, centre - size.y / 2.0),
        vec2(right_width, size.y),
    );
    [(left, &layout.left), (right, &layout.right)]
}

/// Where the pointer brings hidden buttons out: the window's top edge, all
/// the way across, and round where each end's buttons come to rest. Once
/// they are out, a sliding strip stays while the pointer is anywhere on it.
fn reveal_zones(ctx: &egui::Context, mode: FramelessWindow, out: bool) -> Vec<Rect> {
    let window = ctx.content_rect();
    let mut zones = vec![Rect::from_min_size(window.min, vec2(window.width(), 6.0))];
    if cfg!(target_os = "macos") {
        // AppKit's traffic lights, in their bar at the top left.
        zones.push(Rect::from_min_size(
            window.min,
            vec2(
                fastframe_titlebar::TRAFFIC_LIGHTS_WIDTH / ctx.zoom_factor() + NEAR,
                super::chats::LIGHTS_BAR / ctx.zoom_factor() + NEAR,
            ),
        ));
    }
    if out && mode == FramelessWindow::Slide {
        zones.push(Rect::from_min_size(
            window.min,
            vec2(window.width(), STRIP + NEAR),
        ));
    }
    // AppKit places the traffic lights; `rows` knows only the drawn buttons.
    // A document window has buttons of its own in its corners, which reaching
    // for must not cover: there only the top edge brings these out.
    if cfg!(target_os = "macos") || (!is_main(ctx) && !out) {
        return zones;
    }
    zones.extend(
        rows(ctx, 1.0)
            .into_iter()
            .filter(|(_, buttons)| !buttons.is_empty())
            .map(|(rect, _)| {
                Rect::from_min_max(
                    pos2(rect.left() - EDGE, window.top()),
                    pos2(rect.right() + NEAR, rect.bottom() + NEAR),
                )
            }),
    );
    zones
}

/// The strip across the top that holds buttons on the right, or, on the
/// screens with no header (linking, the lock), a band that drags the window
/// under the buttons on the left. Call it before the screen's own widgets.
/// Returns whether it did anything.
pub fn top(app: &App, ui: &mut egui::Ui) -> bool {
    let strip = strip_height(ui.ctx());
    let linked = app.is_linked() && !app.app_lock.is_locked();
    if strip > 0.0 {
        if cfg!(windows) {
            set_caption(ui);
            if linked && !super::narrow(ui.ctx()) {
                // Beside the list instead, once that is laid out.
                return false;
            }
        }
        let fill = if linked {
            app.palette.column()
        } else {
            app.palette.window
        };
        egui::Panel::top("window-frame-strip")
            .exact_size(strip)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(fill))
            .show(ui, |ui| super::titlebar_drag(ui, ui.max_rect()));
        return true;
    }
    if drags_headers(ui.ctx()) && !linked {
        let window = ui.ctx().content_rect();
        let band = Rect::from_min_size(
            window.min,
            vec2(window.width(), line_centre() + BUTTON / 2.0 + 8.0),
        );
        super::titlebar_drag(ui, band);
        return true;
    }
    false
}

/// On Windows, the strip for the caption buttons above what is left of the
/// window once the list column is laid out. The chat card's own gap makes up
/// the rest of the strip's height, so the card begins where the buttons end.
pub fn strip_beside_list(app: &App, ui: &mut egui::Ui) {
    let strip = strip_height(ui.ctx());
    if !cfg!(windows) || strip <= 0.0 {
        return;
    }
    set_caption(ui);
    egui::Panel::top("window-caption")
        .exact_size(strip - super::chats::CARD_GAP)
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(app.palette.column()))
        .show(ui, |_| {});
}

/// Records where Windows' caption strip runs: across the top of what `ui`
/// has left.
fn set_caption(ui: &egui::Ui) {
    let rest = ui.available_rect_before_wrap();
    let caption = rest.with_max_y(rest.top() + STRIP);
    let id = state_id(ui.ctx()).with("caption");
    ui.ctx().data_mut(|data| data.insert_temp(id, caption));
}

/// Windows' caption strip: it drags the window and holds the buttons, above
/// every dialog and viewer, so the window can always be moved, minimized and
/// closed.
fn caption(app: &App, ctx: &egui::Context) {
    let id = state_id(ctx).with("caption");
    let Some(strip) = ctx.data(|data| data.get_temp::<Rect>(id)) else {
        return;
    };
    let labels = Labels::new(app);
    egui::Area::new(state_id(ctx).with("caption-area"))
        .fixed_pos(strip.min)
        // Above a modal's layer, which stops clicks on everything under it.
        .order(egui::Order::Tooltip)
        .constrain(false)
        .show(ctx, |ui| {
            ui.allocate_rect(strip, Sense::hover());
            super::titlebar_drag(ui, strip);
            for (rect, buttons) in rows(ctx, 1.0) {
                draw_row(app, ui, rect, buttons, &labels);
            }
        });
}

/// Draws the buttons, lets the edges resize the window and rounds its
/// corners. Call it last in the frame, after everything else is drawn.
pub fn finish(app: &App, ui: &mut egui::Ui) {
    let state = state(ui.ctx());
    // On macOS AppKit draws the buttons and the window; Slide down's strip
    // is all there is to draw, the traffic lights showing in it.
    if cfg!(target_os = "macos") {
        if state.mode == FramelessWindow::Slide && !state.covered && state.shown > 0.01 {
            sliding_strip(app, ui.ctx(), state.shown, false);
        }
        return;
    }
    if !drawn(ui.ctx()) {
        return;
    }
    if !state.covered && state.shown > 0.01 {
        if state.mode == FramelessWindow::Slide {
            sliding_strip(app, ui.ctx(), state.shown, true);
        } else if cfg!(windows) && state.mode == FramelessWindow::Off {
            caption(app, ui.ctx());
        } else {
            buttons(app, ui.ctx(), state.shown);
        }
    }
    fastframe_titlebar::resize(ui);
    corners(app, ui.ctx());
}

/// What the buttons and their sliding strip stand on: the window's own
/// colour, solid in a document window, which has no material behind it.
fn ground(app: &App, ctx: &egui::Context) -> Color32 {
    if !is_main(ctx) {
        app.palette.column().to_opaque()
    } else if app.is_linked() && !app.app_lock.is_locked() {
        app.palette.column()
    } else {
        app.palette.window
    }
}

/// The buttons at each end, each in an area of its own over the window.
fn buttons(app: &App, ctx: &egui::Context, shown: f32) {
    let labels = Labels::new(app);
    for (side, (rect, buttons)) in rows(ctx, shown).into_iter().enumerate() {
        if buttons.is_empty() {
            continue;
        }
        egui::Area::new(state_id(ctx).with(("buttons", side)))
            .fixed_pos(rect.min)
            .order(egui::Order::Foreground)
            .constrain(false)
            .interactable(shown > 0.5)
            .show(ctx, |ui| {
                ui.set_opacity(shown);
                ui.allocate_rect(rect, Sense::hover());
                if cfg!(windows) {
                    // Square buttons have no ground of their own to stand on.
                    ui.painter().rect_filled(rect, 0.0, ground(app, ui.ctx()));
                }
                draw_row(app, ui, rect, buttons, &labels);
            });
    }
}

/// [`FramelessWindow::Slide`]: a strip that slides down from the window's
/// top edge over everything in it, with a soft shadow under it, holding the
/// buttons (`with_buttons`; on macOS the traffic lights show in it). Nothing
/// below moves. It drags the window, and a double click on it maximizes.
fn sliding_strip(app: &App, ctx: &egui::Context, shown: f32, with_buttons: bool) {
    let palette = app.palette;
    let window = ctx.content_rect();
    let height = STRIP;
    let strip = Rect::from_min_size(
        pos2(window.left(), window.top() + height * shown - height),
        vec2(window.width(), height),
    );
    let fill = ground(app, ctx);
    let labels = Labels::new(app);
    egui::Area::new(state_id(ctx).with("strip"))
        .fixed_pos(strip.min)
        .order(egui::Order::Foreground)
        .constrain(false)
        .interactable(shown > 0.5)
        .show(ctx, |ui| {
            ui.set_opacity(shown);
            ui.allocate_rect(strip, Sense::hover());
            let painter = ui.painter();
            painter.add(palette.float_shadow().as_shape(strip, 0.0));
            painter.rect_filled(strip, 0.0, fill);
            painter.hline(
                strip.x_range(),
                strip.bottom() - 0.5,
                Stroke::new(1.0, palette.text.gamma_multiply(0.08)),
            );
            // Under the buttons, so they keep their clicks.
            super::titlebar_drag(ui, strip);
            for (rect, buttons) in rows(ctx, shown) {
                if with_buttons && !buttons.is_empty() {
                    draw_row(app, ui, rect, buttons, &labels);
                }
            }
        });
}

// -- document windows --------------------------------------------------------

/// Makes a document window (`ui::documents`) as the main one is: without the
/// system's title bar where Zeus draws its own, or with it.
pub fn document_window(builder: egui::ViewportBuilder) -> egui::ViewportBuilder {
    builder
        .with_decorations(!fastframe_titlebar::enabled())
        .with_transparent(needs_transparency())
}

/// Settles what a document window's frame shows this frame, as [`begin`] does
/// for the main one, and lets `row`, its top row of tabs, drag it. Call it in
/// the window before drawing its contents, so tabs keep their clicks. macOS
/// keeps the system's title bar on these windows.
pub fn begin_document(app: &App, ui: &mut egui::Ui, row: Rect) {
    let ctx = ui.ctx().clone();
    if !drawn(&ctx) {
        return;
    }
    let mode = app.settings.frameless_window;
    let shown = reveal(&ctx, mode);
    let id = state_id(&ctx);
    ctx.data_mut(|data| {
        data.insert_temp(
            id,
            State {
                mode,
                shown,
                covered: false,
            },
        );
    });
    super::titlebar_drag(ui, row);
}

/// The width a document window's top row of tabs leaves free at each end for
/// the buttons; none while they hide, as they then come down over it.
pub fn tab_row_room(ctx: &egui::Context) -> [f32; 2] {
    if !drawn(ctx) || state(ctx).mode != FramelessWindow::Off {
        return [0.0; 2];
    }
    let window = ctx.content_rect();
    let [(left, on_left), (right, on_right)] = rows(ctx, 1.0);
    [
        if on_left.is_empty() {
            0.0
        } else {
            left.right() - window.left()
        },
        if on_right.is_empty() {
            0.0
        } else {
            window.right() - right.left()
        },
    ]
}

/// Draws a document window's buttons, lets its edges resize it and rounds its
/// corners. `title` is the window's, by which Windows finds it. Call it after
/// the window's contents.
pub fn finish_document(app: &App, ui: &mut egui::Ui, title: &str) {
    let ctx = ui.ctx().clone();
    if !drawn(&ctx) {
        return;
    }
    let state = state(&ctx);
    if state.shown > 0.01 {
        if state.mode == FramelessWindow::Slide {
            sliding_strip(app, &ctx, state.shown, true);
        } else {
            buttons(app, &ctx, state.shown);
        }
    }
    fastframe_titlebar::resize(ui);
    corners(app, &ctx);
    #[cfg(windows)]
    {
        // Asked once for each window, on its first frame.
        let id = state_id(&ctx).with("rounded");
        if !ctx.data(|data| data.get_temp::<bool>(id).unwrap_or(false)) && round_titled(title) {
            ctx.data_mut(|data| data.insert_temp(id, true));
        }
    }
    #[cfg(not(windows))]
    let _ = title;
}

/// The buttons' names, in the app's language.
struct Labels {
    minimize: std::borrow::Cow<'static, str>,
    maximize: std::borrow::Cow<'static, str>,
    restore: std::borrow::Cow<'static, str>,
    close: std::borrow::Cow<'static, str>,
}

impl Labels {
    fn new(app: &App) -> Self {
        // Literal calls, so xgettext finds each label.
        Self {
            minimize: crate::i18n::gettext(app.locale, "Minimize"),
            maximize: crate::i18n::gettext(app.locale, "Maximize"),
            restore: crate::i18n::gettext(app.locale, "Restore"),
            close: crate::i18n::gettext(app.locale, "Close"),
        }
    }
}

/// One end's buttons in `rect`, left to right, acting on their clicks.
fn draw_row(app: &App, ui: &mut egui::Ui, rect: Rect, buttons: &[Button], labels: &Labels) {
    let palette = app.palette;
    let size = button_size(ui.ctx());
    // Over a caller's picture, which is letterboxed in black in every theme.
    let ink = if cfg!(windows)
        && is_main(ui.ctx())
        && app.call_remote_frame.is_some()
        && !app.call_surface_hidden
    {
        Color32::WHITE
    } else {
        palette.text
    };
    let maximized = ui
        .ctx()
        .input(|input| input.viewport().maximized.unwrap_or(false));
    for (index, &button) in buttons.iter().enumerate() {
        let at = Rect::from_min_size(
            rect.min + vec2(index as f32 * (size.x + SPACING), 0.0),
            size,
        );
        let (icon, label, command) = match button {
            Button::Minimize => (
                Icon::Minus,
                &labels.minimize,
                egui::ViewportCommand::Minimized(true),
            ),
            Button::Maximize if maximized => (
                Icon::Copy,
                &labels.restore,
                egui::ViewportCommand::Maximized(false),
            ),
            Button::Maximize => (
                Icon::Square,
                &labels.maximize,
                egui::ViewportCommand::Maximized(true),
            ),
            Button::Close => (Icon::X, &labels.close, egui::ViewportCommand::Close),
        };
        let response = ui.interact(at, ui.id().with(("button", index)), Sense::click());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &**label));
        if cfg!(windows) {
            let pressed = response.is_pointer_button_down_on();
            let lit = pressed || response.hovered();
            let close = button == Button::Close;
            if lit {
                let fill = match (close, pressed) {
                    (true, true) => CLOSE_HOVER.gamma_multiply(0.9),
                    (true, false) => CLOSE_HOVER,
                    (false, true) => ink.gamma_multiply(0.05),
                    (false, false) => ink.gamma_multiply(0.09),
                };
                ui.painter().rect_filled(at, 0.0, fill);
            }
            let ink = if lit && close { Color32::WHITE } else { ink };
            caption_glyph(ui.painter(), button, maximized, at.center(), ink);
            if response.on_hover_text(&**label).clicked() {
                ui.ctx().send_viewport_cmd(command);
            }
            continue;
        }
        // GNOME's buttons: a quiet disc that deepens under the pointer and
        // again while pressed.
        let fill = if response.is_pointer_button_down_on() {
            palette.text.gamma_multiply(0.22)
        } else if response.hovered() {
            palette.text.gamma_multiply(0.15)
        } else {
            palette.text.gamma_multiply(0.08)
        };
        ui.painter().circle_filled(at.center(), size.y / 2.0, fill);
        theme::paint_icon(ui, icon, at, size.y / 2.0, palette.text);
        if response.on_hover_text(&**label).clicked() {
            ui.ctx().send_viewport_cmd(command);
        }
    }
}

/// A Windows caption button's glyph. The icon set's line, square and cross
/// fill their boxes to different extents, so beside each other the square
/// looked the largest: these share one stroke on whole pixels, and the
/// square and the cross are a little smaller than the line, so all three look
/// alike.
fn caption_glyph(
    painter: &egui::Painter,
    button: Button,
    maximized: bool,
    centre: egui::Pos2,
    ink: Color32,
) {
    const LINE: f32 = 10.0;
    const SHAPE: f32 = 9.0;
    let ppp = painter.pixels_per_point();
    let width = ppp.round().max(1.0) / ppp;
    let stroke = Stroke::new(width, ink);
    // A box of whole pixels round the centre.
    let boxed = |size: f32| {
        let side = (size * ppp).round() / ppp;
        let min = centre - vec2(side, side) / 2.0;
        let snap = |value: f32| (value * ppp).round() / ppp;
        Rect::from_min_size(pos2(snap(min.x), snap(min.y)), vec2(side, side))
    };
    match button {
        Button::Minimize => {
            let line = boxed(LINE);
            let top = ((centre.y - width / 2.0) * ppp).round() / ppp;
            painter.rect_filled(
                Rect::from_min_size(pos2(line.left(), top), vec2(line.width(), width)),
                0.0,
                ink,
            );
        }
        Button::Maximize if maximized => {
            // Two windows, the one behind showing at the top right.
            let all = boxed(LINE);
            let step = (2.0 * ppp).round() / ppp;
            let front = Rect::from_min_max(all.min + vec2(0.0, step), all.max - vec2(step, 0.0));
            painter.rect_stroke(front, 1.5, stroke, StrokeKind::Inside);
            let half = width / 2.0;
            painter.line(
                vec![
                    pos2(all.left() + step + half, all.top() + half),
                    pos2(all.right() - half, all.top() + half),
                    pos2(all.right() - half, all.bottom() - step - half),
                ],
                stroke,
            );
        }
        Button::Maximize => {
            painter.rect_stroke(boxed(SHAPE), 1.5, stroke, StrokeKind::Inside);
        }
        Button::Close => {
            // The diagonals' ends reach past the box by part of the stroke.
            let cross = boxed(SHAPE).shrink(width * 0.35);
            painter.line_segment([cross.left_top(), cross.right_bottom()], stroke);
            painter.line_segment([cross.right_top(), cross.left_bottom()], stroke);
        }
    }
}

/// Rounds the window's corners and draws its hairline, unless it fills the
/// screen or its work area.
fn corners(app: &App, ctx: &egui::Context) {
    if cfg!(windows) || !crate::backdrop::window_is_transparent() {
        return;
    }
    let (maximized, fullscreen) = ctx.input(|input| {
        let viewport = input.viewport();
        (
            viewport.maximized.unwrap_or(false),
            viewport.fullscreen.unwrap_or(false),
        )
    });
    if maximized || fullscreen {
        return;
    }
    let window = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Debug,
        state_id(ctx).with("corners"),
    ));
    painter.add(egui::Shape::Callback(egui::PaintCallback {
        rect: window,
        callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
            let radius = RADIUS * info.pixels_per_point;
            with_mask(painter.gl(), |gl, mask| {
                // SAFETY: called on the painting thread with its context current.
                unsafe { mask.paint(gl, &info, radius) };
            });
        })),
    }));
    // A hairline as GNOME draws round a window: light on a dark theme, dark
    // on a light one.
    painter.rect_stroke(
        window,
        egui::CornerRadius::same(RADIUS as u8),
        Stroke::new(1.0, app.palette.text.gamma_multiply(0.12)),
        StrokeKind::Inside,
    );
}

/// The corner pass's program for the current context, keyed by it.
static MASK: Mutex<Option<(Weak<glow::Context>, Option<Mask>)>> = Mutex::new(None);

/// Runs `paint` with the corner pass for `gl`, building it first if the
/// window is new; nothing where the context cannot run it.
fn with_mask(gl: &Arc<glow::Context>, paint: impl FnOnce(&glow::Context, &Mask)) {
    let mut mask = MASK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // A window made anew has a new context, and the old one took its
    // objects with it (see `glass::made_for_this`).
    if mask
        .as_ref()
        .is_none_or(|(made_for, _)| !std::ptr::eq(made_for.as_ptr(), Arc::as_ptr(gl)))
    {
        // SAFETY: called on the painting thread with its context current.
        *mask = Some((Arc::downgrade(gl), unsafe { Mask::new(gl) }));
    }
    if let Some((_, Some(mask))) = mask.as_ref() {
        paint(gl, mask);
    }
}

/// Clears what lies outside a rounded rectangle the window's size: each
/// pixel keeps `1 - outside` of itself, colour and alpha alike, so the
/// premultiplied frame turns transparent there with a smooth edge.
const MASK_FRAGMENT: &str = r"
#ifdef GL_ES
precision highp float;
#endif
uniform vec2 u_size;
uniform float u_radius;
out vec4 o_color;
void main() {
    vec2 p = gl_FragCoord.xy;
    vec2 inner = clamp(p, vec2(u_radius), u_size - vec2(u_radius));
    float outside = clamp(length(p - inner) - u_radius + 0.5, 0.0, 1.0);
    o_color = vec4(outside);
}
";

struct Mask {
    program: glow::Program,
    vao: glow::VertexArray,
    size: Option<glow::UniformLocation>,
    radius: Option<glow::UniformLocation>,
}

impl Mask {
    unsafe fn new(gl: &glow::Context) -> Option<Self> {
        let version = egui_glow::ShaderVersion::get(gl);
        if !version.is_new_shader_interface() {
            log::info!("rounded window corners unavailable: {version:?} shaders");
            return None;
        }
        unsafe {
            let program = super::glass::program(gl, version.version_declaration(), MASK_FRAGMENT)?;
            let vao = gl.create_vertex_array().ok()?;
            Some(Self {
                size: gl.get_uniform_location(program, "u_size"),
                radius: gl.get_uniform_location(program, "u_radius"),
                program,
                vao,
            })
        }
    }

    /// Clears the four corners outside a `radius`-pixel arc. Each corner is
    /// its own scissored square, so the rest of the window is never touched.
    unsafe fn paint(&self, gl: &glow::Context, info: &egui::PaintCallbackInfo, radius: f32) {
        let [width, height] = info.screen_size_px;
        let (width, height) = (width as i32, height as i32);
        let side = radius.ceil() as i32;
        if side <= 0 || width < side * 2 || height < side * 2 {
            return;
        }
        unsafe {
            gl.viewport(0, 0, width, height);
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.uniform_2_f32(self.size.as_ref(), width as f32, height as f32);
            gl.uniform_1_f32(self.radius.as_ref(), radius);
            gl.enable(glow::BLEND);
            gl.blend_equation(glow::FUNC_ADD);
            gl.blend_func_separate(
                glow::ZERO,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ZERO,
                glow::ONE_MINUS_SRC_ALPHA,
            );
            gl.enable(glow::SCISSOR_TEST);
            for (x, y) in [
                (0, 0),
                (width - side, 0),
                (0, height - side),
                (width - side, height - side),
            ] {
                gl.scissor(x, y, side, side);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            gl.bind_vertex_array(None);
        }
    }
}

/// Has Windows 11 round the corners of the window Zeus draws the title bar
/// of, as it rounds any other; left alone it gives one without a system frame
/// square corners. Windows 10 ignores it. Cheap to call every frame: it asks
/// once for each window.
#[cfg(windows)]
pub fn round_corners(frame: &eframe::Frame) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;

    static APPLIED: Mutex<Option<isize>> = Mutex::new(None);
    if !fastframe_titlebar::enabled() {
        return;
    }
    let Ok(handle) = frame.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let key = handle.hwnd.get();
    let mut applied = APPLIED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if *applied == Some(key) {
        return;
    }
    round(HWND(handle.hwnd.get() as *mut _));
    *applied = Some(key);
}

#[cfg(windows)]
fn round(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::Graphics::Dwm::{
        DWM_WINDOW_CORNER_PREFERENCE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        DwmSetWindowAttribute,
    };
    let preference: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
    // SAFETY: the callers give a live window of this thread, and the
    // attribute's value is the size DWM expects.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const preference).cast(),
            size_of_val(&preference) as u32,
        );
    }
}

/// Rounds this thread's windows titled `title`: egui hands out no handle for
/// a window beside the main one. Two documents of one name are both rounded,
/// which each wants. Returns whether it found any.
#[cfg(windows)]
fn round_titled(title: &str) -> bool {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetWindowTextW};
    use windows::core::BOOL;

    struct Search {
        title: Vec<u16>,
        found: bool,
    }

    unsafe extern "system" fn visit(hwnd: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` is the `Search` below, which outlives the
        // enumeration, and nothing else holds it meanwhile.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut text = [0_u16; 512];
        // SAFETY: the window is live while it is enumerated.
        let length = unsafe { GetWindowTextW(hwnd, &mut text) }.max(0) as usize;
        // A very long name is cut to the buffer.
        let wanted = &search.title[..search.title.len().min(text.len() - 1)];
        if length > 0 && text[..length] == *wanted {
            round(hwnd);
            search.found = true;
        }
        true.into()
    }

    let mut search = Search {
        title: title.encode_utf16().collect(),
        found: false,
    };
    // SAFETY: the callback only runs during the call.
    unsafe {
        let _ = EnumThreadWindows(
            windows_sys::Win32::System::Threading::GetCurrentThreadId(),
            Some(visit),
            LPARAM(&raw mut search as isize),
        );
    }
    search.found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_drawn_or_reserved_without_the_frame() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            assert!(!drawn(ui.ctx()));
            assert_eq!(left_inset(ui.ctx()), 0.0);
            assert_eq!(left_clearance(ui.ctx()), 0.0);
            assert_eq!(strip_height(ui.ctx()), 0.0);
        });
        // The font atlas comes back as a texture change that must be handled.
        output.textures_delta.clear();
    }

    #[test]
    fn nothing_hides_the_traffic_lights_while_the_setting_is_off() {
        let ctx = egui::Context::default();
        assert!(!traffic_lights_hidden(&ctx));
        assert_eq!(traffic_lights_bar(&ctx), None);
    }

    #[test]
    fn rows_of_buttons_are_as_wide_as_their_buttons_and_gaps() {
        assert_eq!(row_width(0, BUTTON), 0.0);
        assert_eq!(row_width(1, BUTTON), BUTTON);
        assert_eq!(
            row_width(3, STRIP_BUTTON.x),
            3.0 * STRIP_BUTTON.x + 2.0 * SPACING
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_always_gets_the_title_bar_zeus_draws() {
        assert!(system_frame_forced() || wanted());
        // Nothing is made see-through for it: DWM rounds the corners.
        assert!(!needs_transparency());
    }

    #[cfg(not(windows))]
    #[test]
    fn a_corner_button_in_the_strip_stays_inside_the_rounded_corner() {
        // The button's centre, as far from the side as from the top, must
        // lie within the corner's arc by more than the button's radius.
        let padding = (STRIP - STRIP_BUTTON.y) / 2.0;
        let centre = padding + STRIP_BUTTON.y / 2.0;
        let from_arc_centre = (RADIUS - centre) * std::f32::consts::SQRT_2;
        assert!(from_arc_centre + STRIP_BUTTON.y / 2.0 < RADIUS - 2.0);
    }

    #[test]
    fn the_buttons_sit_on_the_chat_lists_title_line() {
        // The list's header drops HEADER_DROP, then its 8-point margin, then
        // a row HEADER_ROW tall: the buttons centre on that row.
        assert_eq!(
            line_centre(),
            super::super::chats::HEADER_DROP + 8.0 + super::super::conversation::HEADER_ROW / 2.0
        );
    }
}
