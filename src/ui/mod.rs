//! Window layout: panels, overlays, keyboard shortcuts.

pub mod accounts;
mod arrive;
pub mod benchmark;
mod blocking;
pub mod bubbles;
pub mod call;
pub mod calls;
pub(crate) mod carry;
mod chat_export;
pub mod chats;
pub mod closing;
pub mod controls;
pub mod conversation;
pub mod dialogs;
pub(crate) mod focus;
pub mod frame;
pub mod glass;
pub mod image_editor;
pub mod image_preview;
pub mod info;
pub mod keys;
pub mod labels;
pub(crate) mod leaving;
pub mod locations;
pub mod lock;
pub mod login;
pub mod message_info;
pub mod new_group;
pub(crate) mod overscroll;
pub mod pane;
pub mod pdf;
pub mod photo_crop;
pub mod picker;
pub mod polls;
pub mod rail;
pub mod reaction_list;
mod room;
pub(crate) mod rounded_clip;
pub mod scheduled;
pub(crate) mod scroll_springs;
pub mod settings;
pub mod setup;
pub mod skeleton;
pub mod spelling;
pub mod split;
pub(crate) mod swipe;
pub mod tabbar;
pub mod update;
pub mod widgets;

use egui::{Align2, CornerRadius, Frame, Margin, Stroke, vec2};

use crate::app::App;
use crate::backend::LinkStatus;
use crate::model::{Action, Page, SidebarDisplayMode, ToastKind};
use crate::theme::{self, Icon};

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let ctx = &ctx;
    // The chat's glass this pass shares a sheet of its own.
    glass::new_sheet();
    track_keyboard_focus(ctx);
    // What the window frame Zeus draws on GNOME shows this frame, before any
    // header measures its room.
    frame::begin(app, ctx);
    info::release_thumbnails(app, ctx);
    settings::release_unseen(ctx);
    // Locked, nothing else is drawn: no chat list, no messages, no dialogs,
    // no toasts, and no shortcut reaches them.
    if app.app_lock.is_locked() {
        titlebar_strip(app, ui);
        lock::show(app, ui);
        focus_ring(app, ctx);
        announce(app, ctx);
        frame::finish(app, ui);
        return;
    }
    carry::begin(ctx);
    split::begin(ctx);
    keys::handle(app, ctx);
    history_buttons(app, ctx);
    let main_navigation = app.is_linked()
        && app.chat_view()
        && app.dialog.is_none()
        && !app.show_update
        && app.picker.is_none()
        && app.reaction_target.is_none()
        && app.recording.is_none()
        && app.image_preview.is_none()
        && app.pdf_viewer.is_none()
        && app.picture_edit.is_none()
        && app.photo_crop.is_none()
        && app.sticker_view.is_none()
        && app.emoji_start.is_none()
        && app.mention_start.is_none()
        // Selection keeps egui's order so Tab can reach message checkboxes.
        && app.selection.is_none()
        // The day filter keeps egui's own order among its days.
        && !app.chat_search_calendar
        // The call screen covers the chats.
        && (app.call.is_none() || app.call_surface_hidden)
        // A name typed in the info panel keeps Tab between its fields.
        && !(app.info_visible() && (app.contact_edit.is_some()
                || app.group_name_edit.is_some()
                || app.group_description_edit.is_some()))
        && !egui::Popup::is_any_open(ctx);
    focus::begin(ctx, main_navigation);
    // The open chat's composer records its rect again below, if there is one.
    ctx.data_mut(|data| data.remove::<egui::Rect>(composer_rect_id()));
    // So does the list column's tab bar, where it floats.
    ctx.data_mut(|data| data.remove::<egui::Rect>(tabbar::rect_id()));
    ctx.data_mut(|data| data.remove::<bool>(side_columns_id()));
    titlebar_strip(app, ui);
    if !app.is_linked() {
        login::show(app, ui);
        accounts::corner(app, ctx);
        dialogs::show(app, ctx);
        update::show(app, ctx);
        toasts(app, ctx, ctx.content_rect().bottom(), None);
        focus_ring(app, ctx);
        announce(app, ctx);
        frame::finish(app, ui);
        return;
    }
    let narrow = narrow(ctx);
    let list_only = narrow && list_pane_only(app);
    let view = narrow.then_some(if list_only {
        NarrowView::List
    } else {
        NarrowView::Detail
    });
    let slide = narrow_slide(ctx, view);
    // A call the reader stepped away from keeps a strip along the bottom.
    call::strip(app, ui);
    // The status toast sits just above that strip.
    let floor = ui.available_rect_before_wrap().bottom();
    match slide {
        Some(progress) => slide_in(app, ui, list_only, progress),
        None => main_view(app, ui, list_only),
    }
    slide_shield(ctx, narrow, slide.is_some());
    // The startup placeholders, if the window opened on them, fade out over
    // the chats that replaced them.
    skeleton::fade_out(app, ctx);
    focus::finish(ctx, main_navigation);
    update::show(app, ctx);
    // Over the picture editor, the picker is drawn after it, so on top.
    // A picker opened from a bubble is drawn in the bubbles' window.
    if app.picture_edit.is_none() && app.bubbles.picker.is_none() {
        picker::show(app, ctx);
    }
    dialogs::show(app, ctx);
    // Over a dialog, as the New group and group info dialogs open it.
    photo_crop::show(app, ctx);
    image_preview::show(app, ctx);
    image_preview::show_sticker(app, ctx);
    pdf::show(app, ctx);
    call::show(app, ctx);
    image_editor::show(app, ctx);
    if app.picture_edit.is_some() {
        picker::show(app, ctx);
    }
    drop_target(app, ctx);
    let status = banner(app, ctx, floor);
    toasts(app, ctx, floor, status);
    carry::show(app, ctx);
    split::drag(app, ctx);
    split::pop_out(app, ctx);
    bubbles::show(app, ctx);
    focus_ring(app, ctx);
    announce(app, ctx);
    frame::finish(app, ui);
}

/// Whether a narrow window shows the list pane: the chat list with no chat
/// open, or the Calls tab's history with no call picked from it. Its header's
/// buttons, its rows and the tab bar at its foot lead on to the rest.
fn list_pane_only(app: &App) -> bool {
    match app.page {
        Page::Chats => app.current_chat().is_none(),
        Page::Calls => app.current_chat().is_none() || !app.call_picked(),
        Page::Settings | Page::Wallpaper => false,
    }
}

/// Emits the screen reader announcement nodes; private ones stay silent
/// while the app is locked.
fn announce(app: &mut App, ctx: &egui::Context) {
    app.announcer.show(ctx, !app.app_lock.is_locked());
}

/// The chat list, or the open chat or page with the list beside it unless
/// the window is narrow.
fn main_view(app: &mut App, ui: &mut egui::Ui, list_only: bool) {
    if list_only {
        chats::full_show(app, ui);
        return;
    }
    // A narrow window gives the open chat or page all of its width; the
    // conversation header's Back returns to the list. The list column holds
    // its own way around (the tab bar at its foot, the title's menu), so the
    // rail stands only where the list is hidden, beside the conversation.
    // The info card lies over the conversation and takes no column. A split
    // grows the window for its second pane, and folds the list when the
    // window cannot grow enough. The Calls tab's history needs the full list
    // pane: only the chats collapse into the rail's avatars.
    let full_list = app.sidebar_mode() == SidebarDisplayMode::Expanded || app.page == Page::Calls;
    let list_width = if full_list {
        app.settings.sidebar_width
    } else {
        rail::PANE_WIDTH
    };
    let card = ui.available_width() - list_width - chats::CARD_GAP;
    split::prepare(app, ui.ctx(), card);
    let crowded = app.page == Page::Chats
        && split::wanted(app, ui.ctx())
        && card + split::room_ahead(ui.ctx()) < split::NEED;
    if !narrow(ui.ctx()) && crowded {
        // The list folds into the rail's avatars, as when it is collapsed:
        // the chats stay a click (or a drop) away.
        ui.ctx()
            .data_mut(|data| data.insert_temp(side_columns_id(), false));
        rail::show(app, ui, true);
    } else if !narrow(ui.ctx()) {
        ui.ctx()
            .data_mut(|data| data.insert_temp(side_columns_id(), full_list));
        if !full_list {
            rail::show(app, ui, true);
            chats::unfold_by_drag(app, ui);
        } else if app.page == Page::Settings {
            // Settings puts its categories where the chats were.
            settings::sidebar(app, ui);
        } else {
            chats::show(app, ui);
        }
    }
    let search_overlay = pane::show(app, ui);
    // Captured after the list and a docked search pane, before the
    // conversation takes the rest. The card is drawn once that conversation
    // exists, so it paints over it.
    let info_region = ui.available_rect_before_wrap();
    // Beside the side columns the chat or page floats on the sidebar's colour
    // as one rounded card; a narrow window gives it the whole window.
    let card = !narrow(ui.ctx());
    egui::CentralPanel::default()
        .frame(if card {
            Frame::new()
        } else {
            central_frame(app)
        })
        .show(ui, |ui| {
            if !card {
                central_page(app, ui);
                return;
            }
            let outer = ui.max_rect();
            let rect = outer
                .with_min_y(outer.top() + chats::CARD_GAP)
                .with_max_x(outer.right() - chats::CARD_GAP)
                .with_max_y(outer.bottom() - chats::CARD_GAP);
            let gutter = app.palette.column();
            // The gutter goes around the card, never under it: under a
            // translucent card it would show through.
            let painter = ui.painter();
            for strip in [
                outer.with_max_y(rect.top()),
                outer.with_min_y(rect.bottom()),
                outer.with_min_x(rect.right()),
            ] {
                painter.rect_filled(strip, 0.0, gutter);
            }
            // A split draws a card for each of its panes.
            let split = split::active(app, ui.ctx(), rect);
            if !split {
                card_back(app, ui, rect, gutter);
            }
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                central_page(app, ui);
            });
            if !split {
                card_front(
                    app,
                    ui,
                    rect,
                    gutter,
                    Stroke::new(1.25, app.palette.outline),
                );
            }
        });
    if let Some(region) = search_overlay {
        pane::show_overlay(app, ui.ctx(), region);
    }
    if let Some(region) = info::show_in(app, ui, info_region) {
        info::show_overlay(app, ui.ctx(), region);
    }
}

/// List-facing corner, and any corner where two cards meet, on macOS.
#[cfg(target_os = "macos")]
const MAC_INNER_CORNER: u8 = 22;
/// Corner that sits on the window's right edge on macOS.
#[cfg(target_os = "macos")]
const MAC_EDGE_CORNER: u8 = 4;

/// Whether `rect`'s right edge is the window's. A floating card is inset by
/// [`chats::CARD_GAP`], so that inset still counts as touching.
pub(crate) fn card_at_window_right(ctx: &egui::Context, rect: egui::Rect) -> bool {
    ctx.content_rect().right() - rect.right() <= chats::CARD_GAP + 1.0
}

/// Per-corner radius of a floating card.
///
/// On macOS the corners on the window's right edge are 4 and the corners
/// toward the chat list, or between this card and the one beside it, are 22.
/// `at_window_right` is that right edge. Elsewhere every corner stays as
/// round as the composer ([`chats::CARD_RADIUS`]).
pub(crate) fn chat_card_corners(at_window_right: bool) -> egui::CornerRadius {
    #[cfg(target_os = "macos")]
    {
        let right = if at_window_right {
            MAC_EDGE_CORNER
        } else {
            MAC_INNER_CORNER
        };
        egui::CornerRadius {
            nw: MAC_INNER_CORNER,
            ne: right,
            sw: MAC_INNER_CORNER,
            se: right,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = at_window_right;
        egui::CornerRadius::same(chats::CARD_RADIUS)
    }
}

/// One radius for a shader or a veil that cannot round each corner alone.
/// A uniform corner comes back as itself.
pub(crate) fn corner_span(radius: egui::CornerRadius) -> f32 {
    f32::from(radius.nw.max(radius.ne).max(radius.sw).max(radius.se))
}

/// The card behind the chat panel (or one pane of it), over the gutter.
pub(crate) fn card_back(app: &App, ui: &egui::Ui, rect: egui::Rect, gutter: egui::Color32) {
    let radius = chat_card_corners(card_at_window_right(ui.ctx(), rect));
    let frame = central_frame(app);
    let painter = ui.painter();
    painter.add(widgets::card_corners(rect, radius, gutter));
    painter.rect(
        rect,
        radius,
        frame.fill,
        frame.stroke,
        egui::StrokeKind::Inside,
    );
}

/// The outline over what a card holds, and its corners: whatever the card
/// holds is cut at their curves ([`rounded_clip`]), with the desktop or the
/// gutter behind them.
pub(crate) fn card_front(
    app: &App,
    ui: &egui::Ui,
    rect: egui::Rect,
    gutter: egui::Color32,
    outline: Stroke,
) {
    let _ = (app, gutter);
    let radius = chat_card_corners(card_at_window_right(ui.ctx(), rect));
    rounded_clip::card(ui.ctx(), rect, radius);
    // Clipped to the card, so its corners are cut on the same curve as what
    // is drawn over them (the header's veil hides the outline along the top).
    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .rect_stroke(rect, radius, outline, egui::StrokeKind::Inside);
}

/// The open chat or page in the central area.
fn central_page(app: &mut App, ui: &mut egui::Ui) {
    match app.page {
        Page::Settings => settings::show(app, ui),
        Page::Chats => conversation::show(app, ui),
        // The open chat stays beside the call history.
        Page::Calls if app.current_chat().is_some() => conversation::show(app, ui),
        Page::Calls => calls::show(app, ui),
        Page::Wallpaper => settings::wallpaper_show(app, ui),
    }
}

/// What a narrow window shows: the chat list, or what was opened from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NarrowView {
    List,
    Detail,
}

/// How long a narrow window takes to slide one view in over the other.
const SLIDE_SECONDS: f64 = theme::MOTION_PANEL as f64;

/// Follows the narrow window's view from frame to frame and returns how far
/// the slide to it has come (0 to 1, eased) while one is under way. A view
/// shown on widening or narrowing the window appears without one.
fn narrow_slide(ctx: &egui::Context, view: Option<NarrowView>) -> Option<f32> {
    let view_id = egui::Id::new("narrow-view");
    let start_id = egui::Id::new("narrow-slide-start");
    let now = ctx.input(|input| input.time);
    let before = ctx.data_mut(|data| {
        let before = data.get_temp::<NarrowView>(view_id);
        match view {
            Some(view) => {
                data.insert_temp(view_id, view);
            }
            None => data.remove::<NarrowView>(view_id),
        }
        before
    });
    if view.is_none() {
        ctx.data_mut(|data| data.remove::<f64>(start_id));
        return None;
    }
    if before.is_some() && before != view {
        ctx.data_mut(|data| data.insert_temp(start_id, now));
    }
    let start = ctx.data(|data| data.get_temp::<f64>(start_id))?;
    let t = ((now - start) / SLIDE_SECONDS) as f32;
    if t >= 1.0 {
        ctx.data_mut(|data| data.remove::<f64>(start_id));
        return None;
    }
    ctx.request_repaint();
    Some(theme::ease_out(t))
}

/// A narrow window's view mid-slide, as a stack: an opened chat or page
/// comes in from the right over the list, which stays beneath it, dimmed;
/// going back brings the list in from the left.
fn slide_in(app: &mut App, ui: &mut egui::Ui, list_only: bool, progress: f32) {
    // Both views are drawn in scopes of their own, so the list in either is
    // a copy of the real one, which it follows.
    ui.ctx()
        .data_mut(|data| data.insert_temp(chats::slide_copy_id(), true));
    let rect = ui.available_rect_before_wrap();
    if list_only {
        // The view it covers is gone (the chat is closed): its backdrop.
        ui.painter().rect_filled(rect, 0.0, central_background(app));
    } else {
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.disable();
            chats::full_show(app, ui);
        });
    }
    let direction = if list_only { -1.0 } else { 1.0 };
    let offset = (1.0 - progress) * rect.width() * direction;
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.with_visual_transform(
            egui::emath::TSTransform::from_translation(vec2(offset, 0.0)),
            |ui| main_view(app, ui, list_only),
        );
    });
    ui.ctx()
        .data_mut(|data| data.remove::<bool>(chats::slide_copy_id()));
}

/// A slide moves what is drawn but not where presses land, so while one
/// runs an empty area over the window takes the pointer: nothing is clicked,
/// hovered or scrolled where it is not drawn. A narrow window keeps the area
/// between slides, taking nothing, because egui lays a new area out unseen
/// and without input in its first frame.
fn slide_shield(ctx: &egui::Context, narrow: bool, sliding: bool) {
    if !narrow {
        return;
    }
    let rect = ctx.content_rect();
    egui::Area::new(egui::Id::new("narrow-slide-shield"))
        .order(egui::Order::Middle)
        .interactable(sliding)
        .constrain(false)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            let sense = if sliding {
                egui::Sense::click_and_drag()
            } else {
                egui::Sense::hover()
            };
            ui.allocate_rect(rect, sense);
        });
}

/// Below this window width the chat list and the open chat take turns at the
/// whole window: the narrowest list beside a readable conversation.
pub(crate) const NARROW_WIDTH: f32 = 620.0;

/// Whether the window is too narrow to show the chat list beside a chat.
pub(crate) fn narrow(ctx: &egui::Context) -> bool {
    ctx.content_rect().width() < NARROW_WIDTH
}

fn central_background(app: &App) -> egui::Color32 {
    // The Calls tab shows the open chat beside its history, or its own pane.
    let conversation =
        app.page == Page::Chats || (app.page == Page::Calls && app.current_chat().is_some());
    if conversation && app.palette.vibrant() {
        // The conversation paints its own translucent background.
        egui::Color32::TRANSPARENT
    } else if conversation && app.current_chat().is_none() {
        // With no chat open the pane is the window's own panel, in every
        // look, rather than the wallpaper colour of the chat it would hold.
        app.palette.panel
    } else if conversation {
        app.settings.wallpaper_background(&app.palette)
    } else if app.page == Page::Settings && app.palette.vibrant() {
        // Settings sits on the same frosted glass as a conversation.
        app.palette.vibrant_chat(app.palette.panel)
    } else {
        app.palette.panel
    }
}

/// The thin edge around the wallpaper page: the palette's text at an eighth.
fn wallpaper_edge(palette: &crate::theme::Palette) -> egui::Color32 {
    let [r, g, b, _] = palette.text.to_srgba_unmultiplied();
    egui::Color32::from_rgba_unmultiplied(r, g, b, 32)
}

fn central_frame(app: &App) -> Frame {
    let stroke = if app.page == Page::Wallpaper {
        Stroke::new(0.5, wallpaper_edge(&app.palette))
    } else {
        Stroke::NONE
    };

    Frame::new().fill(central_background(app)).stroke(stroke)
}

/// Steps through the window's history with the mouse's side buttons, as a
/// browser does: `Extra1` (Back) goes back, `Extra2` (Forward) forward.
/// Overlays are not places, and the buttons stay out of them while one is
/// open, as the keyboard's own shortcuts do: the media viewer, a dialog, the
/// update screen, a picker, a reaction, a recording, a message selection, or
/// a menu.
fn history_buttons(app: &mut App, ctx: &egui::Context) {
    if app.image_preview.is_some()
        || app.pdf_viewer.is_some()
        || app.dialog.is_some()
        || app.show_update
        || app.picker.is_some()
        || app.reaction_target.is_some()
        || app.recording.is_some()
        || app.selection.is_some()
        || egui::Popup::is_any_open(ctx)
    {
        return;
    }
    let (mut back, mut forward) = (false, false);
    ctx.input_mut(|input| {
        input.events.retain(|event| match event {
            egui::Event::PointerButton {
                button: egui::PointerButton::Extra1,
                pressed,
                ..
            } => {
                back |= *pressed;
                false
            }
            egui::Event::PointerButton {
                button: egui::PointerButton::Extra2,
                pressed,
                ..
            } => {
                forward |= *pressed;
                false
            }
            _ => true,
        });
    });
    if back {
        app.actions.push(Action::NavigateBack);
    }
    if forward {
        app.actions.push(Action::NavigateForward);
    }
}

/// Where the focus ring was drawn this frame, used by interaction tests.
pub fn focus_ring_id() -> egui::Id {
    egui::Id::new("focus-ring")
}

/// Tab shows where focus is; a pointer press hides it again. Widgets scroll
/// themselves into view through `theme::reveal_focus`.
fn track_keyboard_focus(ctx: &egui::Context) {
    let (tab, pressed) = ctx.input(|input| {
        let tab = input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: egui::Key::Tab,
                    pressed: true,
                    modifiers,
                    ..
                } if !modifiers.command
            )
        });
        (tab, input.pointer.any_pressed())
    });
    let mut keyboard = ctx.data(|data| {
        data.get_temp::<bool>(theme::keyboard_focus_id())
            .unwrap_or(false)
    });
    if tab {
        keyboard = true;
    } else if pressed {
        keyboard = false;
    }
    ctx.data_mut(|data| data.insert_temp(theme::keyboard_focus_id(), keyboard));
    ctx.data_mut(|data| data.remove::<egui::Rect>(focus_ring_id()));
}

/// Outlines the focused widget after keyboard navigation. Custom widgets
/// paint themselves; a shared fallback covers them while shaped controls and
/// frameless editors register their visible bounds.
fn focus_ring(app: &App, ctx: &egui::Context) {
    let keyboard = ctx.data(|data| {
        data.get_temp::<bool>(theme::keyboard_focus_id())
            .unwrap_or(false)
    });
    let Some(response) = ctx
        .memory(|memory| memory.focused())
        .and_then(|id| ctx.read_response(id))
    else {
        return;
    };
    // Keep text fields visibly active even when reached by clicking or
    // a shortcut. A caret alone is easy to lose in a large conversation.
    let custom = ctx
        .data(|data| data.get_temp::<theme::FocusOutline>(response.id.with("focus-outline")))
        .filter(|outline| outline.frame == ctx.cumulative_frame_nr());
    if !keyboard && !ctx.text_edit_focused() {
        return;
    }
    let rect = custom.map_or(response.rect, |outline| outline.rect);
    if !rect.is_positive() {
        return;
    }
    let ring = rect;
    let radius = custom.map_or(CornerRadius::same(theme::RADIUS_SMALL), |outline| {
        outline
            .corners
            .unwrap_or_else(|| CornerRadius::from(outline.radius))
    });
    let clip = custom.map_or(response.interact_rect, |outline| outline.clip);
    let color = theme::focus_ring_color(&app.palette, custom);
    // Standard egui editors already paint the theme's one-point focus stroke.
    // Frameless editors register their enclosing field above. Never double up.
    if custom.is_some() || !ctx.text_edit_focused() {
        // Paint in the control's own layer. A global Tooltip layer would put
        // focus above dialogs, menus, and even toast notifications.
        ctx.layer_painter(response.layer_id)
            .with_clip_rect(clip)
            .rect_stroke(
                ring,
                radius,
                Stroke::new(theme::FOCUS_STROKE_WIDTH, color),
                egui::StrokeKind::Inside,
            );
    }
    ctx.data_mut(|data| data.insert_temp(focus_ring_id(), ring));
    ctx.data_mut(|data| data.insert_temp(focus_ring_id().with("layer"), response.layer_id));
}

/// Shows where dragged files will be sent.
fn drop_target(app: &mut App, ctx: &egui::Context) {
    if !app.dropping {
        return;
    }
    let palette = app.palette;
    let name = app
        .current_chat()
        .map(|chat| app.chat_title(chat))
        .unwrap_or_default();
    egui::Area::new(egui::Id::new("drop-target"))
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(ctx, |ui| {
            Frame::new()
                .fill(palette.overlay)
                .stroke(Stroke::new(2.0, palette.accent))
                .corner_radius(CornerRadius::same(theme::RADIUS_DIALOG))
                .inner_margin(Margin::symmetric(28, 20))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        theme::icon(ui, Icon::Paperclip, 28.0, palette.accent);
                        let drop_text = crate::i18n::gettext(app.locale, "Drop to send to {name}")
                            .replace("{name}", &name);
                        theme::text(
                            ui,
                            drop_text,
                            theme::semibold(theme::TEXT_SECTION),
                            palette.text,
                        );
                    });
                });
        });
}

/// What the link is busy with while it connects or loads the phone's
/// history, and whether it is the history (`true`) or the connection: the
/// sync mark beside the chat list's title says it, and the banner when the
/// list is not on screen. `None` once the link is idle or in trouble.
pub(crate) fn sync_status(app: &App) -> Option<(String, bool)> {
    match &app.link {
        LinkStatus::Connected if app.syncing => Some((
            match app.sync_percent {
                Some(percent) => {
                    crate::i18n::gettext(app.locale, "Loading chat history… {percent}%")
                        .replace("{percent}", &percent.to_string())
                }
                None => crate::i18n::gettext(app.locale, "Loading chat history…").into_owned(),
            },
            true,
        )),
        LinkStatus::Starting | LinkStatus::Connecting => Some((
            crate::i18n::gettext(app.locale, "Connecting to WhatsApp…").into_owned(),
            false,
        )),
        _ => None,
    }
}

/// Where the chat list's sync mark records the frame it was last drawn in,
/// so the banner leaves connecting and loading to it.
pub(crate) fn sync_mark_drawn_id() -> egui::Id {
    egui::Id::new("sync-mark-drawn")
}

/// Connection and history-sync status, a small toast at the bottom left
/// above `floor`, clear of the list's tab bar and the rail's buttons.
/// Connecting and loading history show there only while the chat list's
/// sync mark is not on screen. Returns where it was drawn, if it was.
fn banner(app: &mut App, ctx: &egui::Context, floor: f32) -> Option<egui::Rect> {
    let palette = app.palette;
    let marked = ctx
        .data(|data| data.get_temp::<u64>(sync_mark_drawn_id()))
        .is_some_and(|frame| frame + 1 >= ctx.cumulative_frame_nr());
    // An available release is the rail's ellipse, not this toast.
    let (icon, text, color, retry) = match &app.link {
        LinkStatus::Connected | LinkStatus::Starting | LinkStatus::Connecting => {
            let (text, history) = sync_status(app)?;
            if marked {
                return None;
            }
            let color = if history {
                palette.accent
            } else {
                palette.secondary
            };
            (Icon::Refresh, text, color, false)
        }
        LinkStatus::Disconnected { reason } => (
            Icon::WifiOff,
            crate::i18n::gettext(app.locale, "Offline ({reason}). Reconnecting…")
                .replace("{reason}", reason),
            palette.warning,
            true,
        ),
        LinkStatus::Failed(message) => (Icon::CircleAlert, message.clone(), palette.danger, true),
        LinkStatus::Unlinked { .. } | LinkStatus::LoggedOut => (
            Icon::Smartphone,
            crate::i18n::gettext(app.locale, "Not linked to a phone").into_owned(),
            palette.warning,
            false,
        ),
    };
    // One row at the bottom left of the side columns (or of the chat when
    // they are hidden), lifted above the composer and the list's tab bar if
    // it would cover them.
    let content = ctx.content_rect();
    let left = bottom_left(ctx);
    let width = (content.right() - left - 12.0).max(120.0);
    let row = Frame::new()
        .fill(palette.overlay)
        .stroke(Stroke::new(1.0, palette.outline))
        .corner_radius(CornerRadius::same(theme::RADIUS))
        .inner_margin(Margin::symmetric(10, 4))
        .shadow(palette.float_shadow());
    // Last frame's size tells whether it reaches the composer.
    let reach = ctx
        .memory(|memory| memory.area_rect(egui::Id::new("banner")))
        .map_or(width, |rect| rect.width());
    let bottom = clear_of_floaters(ctx, left, reach, floor - 12.0);
    let shown = egui::Area::new(egui::Id::new("banner"))
        .pivot(Align2::LEFT_BOTTOM)
        .fixed_pos(egui::pos2(left, bottom))
        .order(egui::Order::Foreground)
        .interactable(retry)
        .show(ctx, |ui| {
            row.show(ui, |ui| {
                ui.set_max_width(width - 20.0);
                ui.horizontal(|ui| {
                    ui.set_min_height(28.0);
                    // Progress/connection events wake the window. A long history
                    // sync must not redraw every message just to spin this icon.
                    theme::icon(ui, icon, 14.0, color);
                    // Wrapped, not truncated: a failure must be readable.
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(text)
                                .font(theme::medium(theme::TEXT_CAPTION))
                                .color(palette.text),
                        )
                        .wrap()
                        .selectable(false),
                    );
                    if retry
                        && theme::soft_button(
                            ui,
                            &palette,
                            Some(Icon::Refresh),
                            &crate::i18n::gettext(app.locale, "Retry"),
                            false,
                        )
                        .clicked()
                    {
                        app.actions.push(Action::Reconnect);
                    }
                });
            });
        });
    Some(shown.response.rect)
}

/// Where the status banner and the toasts start: inside the list column,
/// level with its tab bar, or past the rail when the list is hidden, or at
/// the edge of a narrow window's single view.
fn bottom_left(ctx: &egui::Context) -> f32 {
    let side = ctx.data(|data| data.get_temp::<bool>(side_columns_id()));
    ctx.content_rect().left()
        + match side {
            Some(false) => rail::PANE_WIDTH,
            Some(true) | None => 12.0,
        }
}

/// How low a toast `reach` wide at `left` may sit: at `bottom`, or above
/// the open chat's composer or the list's tab bar where it would cover
/// either (an error waiting to be dismissed must not cover the send button
/// or a tab).
fn clear_of_floaters(ctx: &egui::Context, left: f32, reach: f32, bottom: f32) -> f32 {
    let span = egui::Rangef::new(left, left + reach);
    [composer_rect_id(), tabbar::rect_id()]
        .into_iter()
        .filter_map(|id| ctx.data(|data| data.get_temp::<egui::Rect>(id)))
        .filter(|rect| rect.x_range().intersects(span))
        .fold(bottom, |bottom, rect| bottom.min(rect.top() - 8.0))
}

/// Which side columns were drawn this frame: `true` for the chat list (or
/// Settings' categories) in the list column, `false` for the rail alone
/// beside the chat. Absent in a narrow window, which shows one view.
pub(crate) fn side_columns_id() -> egui::Id {
    egui::Id::new("side-columns")
}

/// Where the open chat's composer was drawn this frame.
pub fn composer_rect_id() -> egui::Id {
    egui::Id::new("composer-rect")
}

/// Stable id of a toast's close button, used by interaction tests.
pub fn toast_close_id(index: usize) -> egui::Id {
    egui::Id::new(("toast-close", index))
}

/// The most toasts shown at once: the newest. Older ones wait their turn.
const SHOWN_TOASTS: usize = 2;
/// Every toast's width, whatever it says, so a stack reads as one.
const TOAST_WIDTH: f32 = 360.0;
/// How far below its place a toast starts as it slides in.
const TOAST_RISE: f32 = 16.0;

/// How far out an info toast `age` seconds into its `lifetime` is, 0 to 1,
/// eased: it leaves as it came, sliding down as it fades, quicker.
fn toast_leaving(age: f32, lifetime: f32) -> f32 {
    theme::ease_out((lifetime - age) / (theme::MOTION_PANEL * theme::CLOSE))
}

/// Toasts stack at the bottom left, above the status banner when it shows
/// (`status`), and above the composer where they would cover it.
fn toasts(app: &mut App, ctx: &egui::Context, floor: f32, status: Option<egui::Rect>) {
    if app.toasts.is_empty() {
        return;
    }
    toast_pill(app, ctx, floor);
    // A plain note ("Copied") is the pill's; the stack keeps the toasts
    // with something to read to the end or a button.
    let stacked: Vec<usize> = app
        .toasts
        .iter()
        .enumerate()
        .filter(|(_, toast)| !plain_toast(toast))
        .map(|(index, _)| index)
        .collect();
    if stacked.is_empty() {
        return;
    }
    let palette = app.palette;
    // Errors and undoable changes carry buttons, so the area must take
    // clicks while one is shown.
    let has_buttons = app.toasts.iter().any(|toast| {
        toast.kind == ToastKind::Error || !toast.undo.is_empty() || toast.offer.is_some()
    });
    let mut actions = Vec::new();
    let left = bottom_left(ctx);
    // Stay clear of the composer and the tab bar.
    let width = TOAST_WIDTH.min(ctx.content_rect().width() - 2.0 * left.max(12.0));
    let bottom = clear_of_floaters(
        ctx,
        left,
        width,
        status.map_or(floor - 12.0, |status| status.top() - 8.0),
    );
    egui::Area::new(egui::Id::new("toasts"))
        .pivot(Align2::LEFT_BOTTOM)
        .fixed_pos(egui::pos2(left, bottom))
        .order(egui::Order::Tooltip)
        .interactable(has_buttons)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let skip = stacked.len().saturating_sub(SHOWN_TOASTS);
            for &index in &stacked[skip..] {
                let toast = &app.toasts[index];
                let error = toast.kind == ToastKind::Error;
                // Errors stay until dismissed, so only info toasts leave.
                // Slides in from below as it fades in, on the window's clock,
                // which asks for the frames it takes and no more.
                let arriving = theme::animate(
                    ctx,
                    egui::Id::new(("toast-in", toast.created)),
                    true,
                    theme::MOTION_PANEL,
                );
                let leaving = if error || crate::motion::reduced(ctx) {
                    1.0
                } else {
                    let left = toast_leaving(
                        toast.created.elapsed().as_secs_f32(),
                        toast.lifetime().as_secs_f32(),
                    );
                    if left < 1.0 {
                        ctx.request_repaint();
                    }
                    left
                };
                let shown = arriving.min(leaving);
                ui.scope(|ui| {
                    ui.set_opacity(shown);
                    let rise = (1.0 - shown) * TOAST_RISE;
                    ui.with_visual_transform(
                        egui::emath::TSTransform::from_translation(vec2(0.0, rise)),
                        |ui| {
                            Frame::new()
                                .fill(palette.overlay)
                                .stroke(Stroke::new(1.0, palette.outline))
                                .corner_radius(CornerRadius::same(theme::RADIUS))
                                .inner_margin(Margin::symmetric(14, 10))
                                .shadow(palette.float_shadow())
                                .show(ui, |ui| {
                                    // One width for all: the message wraps beside its
                                    // buttons.
                                    let font = theme::medium(theme::TEXT_BODY);
                                    let inner = width - 28.0;
                                    let undo = crate::i18n::gettext(app.locale, "Undo");
                                    let offer = toast
                                        .offer
                                        .as_ref()
                                        .map(|(label, _)| crate::i18n::gettext(app.locale, label));
                                    let mut buttons = if error { 2.0 * 26.0 + 12.0 } else { 0.0 };
                                    if !error && !toast.undo.is_empty() {
                                        buttons += theme::soft_button_width(ui, &undo, true) + 12.0;
                                    }
                                    let text = widgets::line(
                                        ui,
                                        &toast.message,
                                        font,
                                        palette.text,
                                        (inner - 26.0 - buttons).max(80.0),
                                        usize::MAX,
                                    );
                                    ui.set_width(inner);
                                    ui.horizontal(|ui| {
                                        ui.set_min_height(text.size().y.max(26.0));
                                        let (icon, color) = if error {
                                            (Icon::CircleAlert, palette.danger)
                                        } else {
                                            (Icon::CircleCheck, palette.accent)
                                        };
                                        theme::icon(ui, icon, 16.0, color);
                                        // Keep the text clear of the buttons beside it.
                                        let (rect, _) = ui
                                            .allocate_exact_size(text.size(), egui::Sense::hover());
                                        text.paint(ui, rect.min, palette.text);
                                        ui.ctx().data_mut(|data| {
                                            data.insert_temp(
                                                toast_close_id(index).with("text"),
                                                rect,
                                            );
                                        });
                                        if !error && !toast.undo.is_empty() {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if theme::soft_button(
                                                        ui,
                                                        &palette,
                                                        Some(Icon::RotateLeft),
                                                        &undo,
                                                        true,
                                                    )
                                                    .clicked()
                                                    {
                                                        actions.extend(toast.undo.iter().cloned());
                                                        actions.push(Action::DismissToast(index));
                                                    }
                                                },
                                            );
                                        }
                                        if error {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    let close = theme::icon_button(
                                                        ui,
                                                        Icon::X,
                                                        14.0,
                                                        palette.secondary,
                                                        palette.text,
                                                        &crate::i18n::gettext(
                                                            app.locale, "Dismiss",
                                                        ),
                                                    );
                                                    // Store the rect for interaction tests.
                                                    ui.ctx().data_mut(|data| {
                                                        data.insert_temp(
                                                            toast_close_id(index),
                                                            close.rect,
                                                        )
                                                    });
                                                    if close.clicked() {
                                                        actions.push(Action::DismissToast(index));
                                                    }
                                                    if theme::icon_button(
                                                        ui,
                                                        Icon::Copy,
                                                        14.0,
                                                        palette.secondary,
                                                        palette.text,
                                                        &crate::i18n::gettext(
                                                            app.locale,
                                                            "Copy this message",
                                                        ),
                                                    )
                                                    .clicked()
                                                    {
                                                        actions.push(Action::CopyText(
                                                            toast.message.clone(),
                                                        ));
                                                    }
                                                },
                                            );
                                        }
                                    });
                                    // The way on gets a row of its own, so the
                                    // message keeps the width to read.
                                    if let (Some(label), Some((_, action))) = (&offer, &toast.offer)
                                    {
                                        ui.add_space(crate::theme::SPACE_XS);
                                        ui.allocate_ui_with_layout(
                                            vec2(ui.available_width(), 28.0),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if theme::soft_button(
                                                    ui, &palette, None, label, true,
                                                )
                                                .clicked()
                                                {
                                                    actions.push(action.clone());
                                                    actions.push(Action::DismissToast(index));
                                                }
                                            },
                                        );
                                    }
                                });
                        },
                    );
                });
            }
        });
    app.actions.extend(actions);
}

/// Whether `toast` is a plain note that fades on its own, with no button
/// and nothing that must be read to the end: the pill's, not the stack's.
fn plain_toast(toast: &crate::model::Toast) -> bool {
    toast.kind == ToastKind::Info && toast.undo.is_empty() && toast.offer.is_none()
}

/// The widest the pill grows before its text wraps.
const PILL_MAX_WIDTH: f32 = 320.0;

/// The newest plain note ("Copied") as a small pill sized to its text,
/// centred just above the open chat's composer, where the eye already is,
/// or at the bottom centre of the window when no chat is open. It slides
/// and fades in and out as the stacked toasts do.
fn toast_pill(app: &App, ctx: &egui::Context, floor: f32) {
    let Some(toast) = app.toasts.iter().rev().find(|toast| plain_toast(toast)) else {
        return;
    };
    let palette = app.palette;
    let content = ctx.content_rect();
    let composer = ctx.data(|data| data.get_temp::<egui::Rect>(composer_rect_id()));
    let (centre, bottom) = match composer {
        Some(rect) => (rect.center().x, rect.top() - 10.0),
        None => (content.center().x, floor - 16.0),
    };
    let arriving = theme::animate(
        ctx,
        egui::Id::new(("toast-in", toast.created)),
        true,
        theme::MOTION_PANEL,
    );
    let leaving = if crate::motion::reduced(ctx) {
        1.0
    } else {
        let left = toast_leaving(
            toast.created.elapsed().as_secs_f32(),
            toast.lifetime().as_secs_f32(),
        );
        if left < 1.0 {
            ctx.request_repaint();
        }
        left
    };
    let shown = arriving.min(leaving);
    egui::Area::new(egui::Id::new("toast-pill"))
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(egui::pos2(centre, bottom))
        .order(egui::Order::Tooltip)
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_opacity(shown);
            let rise = (1.0 - shown) * TOAST_RISE / 2.0;
            ui.with_visual_transform(
                egui::emath::TSTransform::from_translation(vec2(0.0, rise)),
                |ui| {
                    let room = PILL_MAX_WIDTH.min(content.width() - 32.0).max(80.0);
                    let text = widgets::line(
                        ui,
                        &toast.message,
                        theme::medium(theme::TEXT_CAPTION),
                        palette.text,
                        room - 24.0 - 20.0,
                        2,
                    );
                    let height = text.size().y.max(16.0) + 12.0;
                    Frame::new()
                        .fill(palette.overlay)
                        .stroke(Stroke::new(1.0, palette.outline))
                        .corner_radius(CornerRadius::same((height / 2.0).min(255.0) as u8))
                        .inner_margin(Margin::symmetric(12, 6))
                        .shadow(palette.float_shadow())
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                theme::icon(ui, Icon::CircleCheck, 14.0, palette.accent);
                                let (rect, _) =
                                    ui.allocate_exact_size(text.size(), egui::Sense::hover());
                                text.paint(ui, rect.min, palette.text);
                            });
                        });
                },
            );
        });
}

/// Draggable space across the top of the linking and lock screens, which
/// have no header, for the macOS traffic lights.
fn titlebar_strip(app: &App, ui: &mut egui::Ui) {
    // The strip or drag band of the frame Zeus draws on GNOME.
    if frame::top(app, ui) {
        return;
    }
    if app.is_linked() && !app.app_lock.is_locked() {
        return;
    }
    let inset = theme::titlebar_inset(ui.ctx());
    if inset == 0.0 {
        return;
    }
    egui::Panel::top("titlebar")
        .exact_size(inset)
        .show_separator_line(false)
        .frame(Frame::new().fill(app.palette.window))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            titlebar_drag(ui, rect);
        });
}

/// Makes `rect` drag the window, and answers a double click on it as the
/// platform does (fastframe-titlebar).
pub fn titlebar_drag(ui: &mut egui::Ui, rect: egui::Rect) {
    fastframe_titlebar::drag(ui, rect);
}

#[cfg(test)]
mod card_corner_tests {
    use super::chat_card_corners;

    #[test]
    fn macos_edge_is_sharper_than_the_list_side() {
        let edge = chat_card_corners(true);
        let inner = chat_card_corners(false);
        #[cfg(target_os = "macos")]
        {
            assert_eq!(
                edge,
                egui::CornerRadius {
                    nw: 22,
                    ne: 4,
                    sw: 22,
                    se: 4,
                }
            );
            assert_eq!(inner, egui::CornerRadius::same(22));
        }
        #[cfg(not(target_os = "macos"))]
        {
            let same = egui::CornerRadius::same(super::chats::CARD_RADIUS);
            assert_eq!(edge, same);
            assert_eq!(inner, same);
        }
    }
}

#[cfg(test)]
mod idle_tests {
    use super::*;

    #[test]
    fn settings_uses_panel_background_not_wallpaper_color() {
        // Solid Glass: a frosted window's panel is see-through instead.
        crate::backdrop::set_glass(1.0);
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.page = Page::Settings;
        app.palette = crate::theme::Palette::light();

        assert_eq!(central_background(&app), app.palette.panel);
        assert_eq!(central_frame(&app).stroke, Stroke::NONE);

        app.palette = crate::theme::Palette::dark();
        assert_eq!(central_background(&app), app.palette.panel);
        assert_eq!(central_frame(&app).stroke, Stroke::NONE);

        app.page = Page::Wallpaper;
        assert_eq!(
            central_frame(&app).stroke,
            Stroke::new(0.5, wallpaper_edge(&app.palette))
        );
    }

    #[test]
    fn the_mouse_side_buttons_ask_for_history_steps() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        let ctx = egui::Context::default();
        let press = |app: &mut App, button: egui::PointerButton| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::PointerButton {
                        pos: egui::pos2(20.0, 20.0),
                        button,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ui| history_buttons(app, ui.ctx()),
            );
            output.textures_delta.clear();
            std::mem::take(&mut app.actions)
        };
        assert!(
            press(&mut app, egui::PointerButton::Extra1).contains(&Action::NavigateBack),
            "the back side button steps back"
        );
        assert!(
            press(&mut app, egui::PointerButton::Extra2).contains(&Action::NavigateForward),
            "the forward side button steps forward"
        );
        // The media viewer owns the screen, as it does for the keyboard.
        app.image_preview = Some(crate::image_preview::PreviewState::new(
            None,
            "1@s.whatsapp.net".into(),
            "m1".into(),
        ));
        assert!(press(&mut app, egui::PointerButton::Extra1).is_empty());
        app.image_preview = None;
        // A dialog is not a place, and the buttons stay out of it.
        app.dialog = Some(crate::model::Dialog::NewChat);
        assert!(press(&mut app, egui::PointerButton::Extra1).is_empty());
    }

    #[test]
    fn history_sync_banner_does_not_animate_the_idle_window() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.link = LinkStatus::Connected;
        app.syncing = true;
        app.sync_percent = Some(42);
        app.open_chat = None;
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut delay = std::time::Duration::ZERO;
        for index in 0..6 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(index as f64),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1180.0, 780.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    banner(&mut app, ui.ctx(), 780.0);
                },
            );
            delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            output.textures_delta.clear();
        }
        assert!(
            delay > std::time::Duration::from_millis(100),
            "sync banner requested {delay:?}: {:?}",
            ctx.repaint_causes()
        );
    }

    #[test]
    fn a_waiting_error_does_not_keep_the_window_repainting() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.link = LinkStatus::Connected;
        app.toast_error("Could not record: no microphone");
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut delay = std::time::Duration::ZERO;
        for index in 0..6 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(index as f64),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1180.0, 780.0),
                    )),
                    ..Default::default()
                },
                |ui| app.frame_ui(ui),
            );
            delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            output.textures_delta.clear();
        }
        assert_eq!(app.toasts.len(), 1, "the error is still shown");
        // Fading info toasts ask for a frame every 120 ms; a waiting error
        // must not.
        assert!(
            delay > std::time::Duration::from_secs(1),
            "an error toast requested {delay:?}: {:?}",
            ctx.repaint_causes()
        );
    }

    #[test]
    fn conversation_at_bottom_does_not_request_continuous_repaints() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.link = LinkStatus::Connected;
        let chat = crate::model::Chat::new("123@s.whatsapp.net".into(), "Alice".into());
        app.chats.push(chat.clone());
        app.open_chat = Some(chat.id.clone());
        app.scroll_to_bottom = true;
        let mut conversation = crate::app::Conversation::default();
        conversation.messages.push(crate::model::Message {
            id: "m1".into(),
            chat: chat.id.clone(),
            sender: "123@s.whatsapp.net".into(),
            sender_name: Some("Alice".into()),
            from_me: false,
            timestamp: 1000,
            content: crate::model::Content::text("Hello world"),
            status: crate::model::Delivery::None,
            delivered_at: None,
            read_at: None,
            quoted: None,
            reactions: Vec::new(),
            history_order: None,
            edited: false,
            mentions: Vec::new(),
            forwarded: false,
            thumbnail: None,
        });
        conversation.complete = true;
        app.conversations.insert(chat.id.clone(), conversation);

        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut delay = std::time::Duration::ZERO;
        for index in 0..6 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(index as f64),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1180.0, 780.0),
                    )),
                    ..Default::default()
                },
                |ui| conversation::show(&mut app, ui),
            );
            delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            output.textures_delta.clear();
        }
        assert!(
            delay > std::time::Duration::from_millis(100),
            "idle conversation requested {delay:?}: {:?}",
            ctx.repaint_causes()
        );
    }

    #[test]
    fn reopening_a_scrolled_up_chat_scrolls_to_bottom() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        let chat = crate::model::Chat::new("123@s.whatsapp.net".into(), "Alice".into());
        app.chats.push(chat.clone());
        let mut conversation = crate::app::Conversation::default();
        for i in 0..20 {
            conversation.messages.push(crate::model::Message {
                id: format!("m{i}"),
                chat: chat.id.clone(),
                sender: "123@s.whatsapp.net".into(),
                sender_name: Some("Alice".into()),
                from_me: false,
                timestamp: 1000 + i,
                content: crate::model::Content::text(format!("Message {i}")),
                status: crate::model::Delivery::None,
                delivered_at: None,
                read_at: None,
                quoted: None,
                reactions: Vec::new(),
                history_order: None,
                edited: false,
                mentions: Vec::new(),
                forwarded: false,
                thumbnail: None,
            });
        }
        conversation.complete = true;
        app.conversations.insert(chat.id.clone(), conversation);

        let ctx = egui::Context::default();
        theme::install(&ctx);

        // Open chat initially
        app.open_chat = Some(chat.id.clone());
        app.scroll_to_bottom = true;

        for _ in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1180.0, 780.0),
                    )),
                    ..Default::default()
                },
                |ui| conversation::show(&mut app, ui),
            );
            output.textures_delta.clear();
        }
        assert!(app.at_bottom, "at bottom after opening");

        // Simulate user scrolling up
        app.scroll_to_bottom = false;
        app.at_bottom = false;

        // Reopening chat requests scroll to bottom
        app.scroll_to_bottom = true;

        for _ in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1180.0, 780.0),
                    )),
                    ..Default::default()
                },
                |ui| conversation::show(&mut app, ui),
            );
            output.textures_delta.clear();
        }
        assert!(app.at_bottom, "at bottom after reopening");
    }

    #[test]
    fn a_narrow_window_shows_the_list_or_the_chat_with_a_way_back() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.link = LinkStatus::Connected;
        let chat = crate::model::Chat::new("123@s.whatsapp.net".into(), "Alice".into());
        app.chats.push(chat.clone());
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let frame = std::cell::Cell::new(0.0);
        // Lets a slide between the list and the chat finish.
        let settle = || frame.set(frame.get() + 1.0);
        // Lays out one frame at `width` and returns where the chat list's and
        // the conversation's header rows landed, if they were drawn.
        let run = |app: &mut App, width: f32, events: Vec<egui::Event>| {
            ctx.data_mut(|data| {
                data.remove::<egui::Rect>(chats::header_row_id());
                data.remove::<egui::Rect>(conversation::header_row_id());
                data.remove::<egui::Rect>(rail::rect_id());
                data.remove::<egui::Rect>(tabbar::rect_id());
            });
            // Frame times a click apart; egui ignores a press held too long.
            frame.set(frame.get() + 1.0 / 60.0);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(frame.get()),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 780.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
            ctx.data(|data| {
                (
                    data.get_temp::<egui::Rect>(chats::header_row_id()),
                    data.get_temp::<egui::Rect>(conversation::header_row_id()),
                )
            })
        };

        // Wide: the list stands beside the open chat.
        app.open_chat = Some(chat.id.clone());
        let (list, header) = run(&mut app, 1180.0, Vec::new());
        assert!(list.is_some() && header.is_some());

        // Narrow with no chat open: the list takes the whole window, with
        // its tab bar at its foot and no rail.
        app.open_chat = None;
        let (list, header) = run(&mut app, 480.0, Vec::new());
        let list = list.expect("the chat list is drawn");
        assert!(
            ctx.data(|data| data.get_temp::<egui::Rect>(rail::rect_id()))
                .is_none(),
            "no rail beside the narrow list"
        );
        assert!(
            list.left() < 40.0 && list.width() > 400.0,
            "the list fills the window from its edge: {list:?}"
        );
        let bar = ctx
            .data(|data| data.get_temp::<egui::Rect>(tabbar::rect_id()))
            .expect("the tab bar is drawn under the narrow list");
        assert!(
            bar.left() >= 0.0 && bar.right() <= 480.0 && bar.bottom() <= 780.0,
            "the tab bar stays in the window: {bar:?}"
        );
        assert!(header.is_none());

        // Narrow with a chat open: only the conversation, from the left edge.
        app.open_chat = Some(chat.id.clone());
        let (list, _) = run(&mut app, 480.0, Vec::new());
        assert!(list.is_some(), "the chat slides in over the list");
        settle();
        let (list, header) = run(&mut app, 480.0, Vec::new());
        assert!(list.is_none(), "no chat list beside a narrow conversation");
        assert!(
            ctx.data(|data| data.get_temp::<egui::Rect>(rail::rect_id()))
                .is_none(),
            "no rail beside a narrow conversation"
        );
        assert!(
            ctx.data(|data| data.get_temp::<egui::Rect>(tabbar::rect_id()))
                .is_none(),
            "the tab bar goes with the list"
        );
        let header = header.expect("the conversation header is drawn");
        assert!(
            header.left() < 20.0,
            "the chat starts at the edge: {header:?}"
        );

        let back = ctx
            .data(|data| data.get_temp::<egui::Rect>(conversation::back_button_id()))
            .expect("Back is drawn")
            .center();
        let press = |pressed| egui::Event::PointerButton {
            pos: back,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        app.actions.clear();
        run(&mut app, 480.0, vec![egui::Event::PointerMoved(back)]);
        run(&mut app, 480.0, vec![press(true)]);
        run(&mut app, 480.0, vec![press(false)]);
        assert!(
            app.actions
                .iter()
                .any(|action| matches!(action, Action::CloseChat)),
            "Back returns to the list: {:?}",
            app.actions
        );
    }

    /// The list column carries its own way around, the tab bar at its foot,
    /// so no rail stands before it; with the list hidden the rail stands
    /// beside the chat instead, and the tab bar goes with the list.
    #[test]
    fn the_tab_bar_floats_under_the_list_and_the_rail_stands_in_when_it_hides() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.link = LinkStatus::Connected;
        let chat = crate::model::Chat::new("123@s.whatsapp.net".into(), "Alice".into());
        app.chats.push(chat.clone());
        app.open_chat = Some(chat.id.clone());
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let run = |app: &mut App| {
            ctx.data_mut(|data| {
                data.remove::<egui::Rect>(rail::rect_id());
                data.remove::<egui::Rect>(tabbar::rect_id());
                data.remove::<egui::Rect>(chats::panel_rect_id());
            });
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1180.0, 780.0),
                    )),
                    ..Default::default()
                },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
            ctx.data(|data| {
                (
                    data.get_temp::<egui::Rect>(rail::rect_id()),
                    data.get_temp::<egui::Rect>(tabbar::rect_id()),
                    data.get_temp::<egui::Rect>(chats::panel_rect_id()),
                )
            })
        };

        // The list shown: it starts at the window's edge, and the tab bar
        // floats at its foot.
        let (strip, bar, column) = run(&mut app);
        assert!(strip.is_none(), "no rail beside the list: {strip:?}");
        let column = column.expect("the chat list is drawn");
        assert!(
            column.left() < 1.0,
            "the list starts at the window's edge: {column:?}"
        );
        assert!(
            (column.width() - app.settings.sidebar_width).abs() < 1.5,
            "the list column is the list's own width: {column:?}"
        );
        let bar = bar.expect("the tab bar is drawn under the list");
        assert!(
            column.expand(0.5).contains_rect(bar),
            "the tab bar stays inside the list column: {bar:?} in {column:?}"
        );
        assert!(
            bar.bottom() <= column.bottom() && bar.bottom() > column.bottom() - tabbar::RESERVE,
            "the tab bar sits at the column's foot: {bar:?} in {column:?}"
        );

        // The list hidden: the rail stands beside the chat, and the tab bar
        // goes with the list.
        app.sidebar_visible = false;
        let (strip, bar, column) = run(&mut app);
        let strip = strip.expect("the rail stands in for the hidden list");
        assert!(
            strip.left() < 1.0 && (strip.width() - rail::PANE_WIDTH).abs() < 1.0,
            "the rail runs down the window's left: {strip:?}"
        );
        assert!(bar.is_none(), "no tab bar without the list: {bar:?}");
        assert!(column.is_none(), "no list column: {column:?}");
    }

    #[test]
    fn a_narrow_window_slides_between_the_list_and_what_it_opens() {
        let ctx = egui::Context::default();
        let at = |time: f64, view: Option<NarrowView>| {
            let mut progress = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |_| progress = narrow_slide(&ctx, view),
            );
            output.textures_delta.clear();
            progress
        };
        // Narrowing the window shows its view at once.
        assert_eq!(at(0.0, None), None);
        assert_eq!(at(0.1, Some(NarrowView::List)), None);
        // Opening a chat starts a slide that eases into place and ends.
        assert_eq!(at(1.0, Some(NarrowView::Detail)), Some(0.0));
        let halfway = at(1.0 + SLIDE_SECONDS / 2.0, Some(NarrowView::Detail)).unwrap();
        assert!(halfway > 0.5 && halfway < 1.0, "eased: {halfway}");
        assert_eq!(at(1.0 + SLIDE_SECONDS, Some(NarrowView::Detail)), None);
        // Back to the list slides too.
        assert_eq!(at(2.0, Some(NarrowView::List)), Some(0.0));
        // Widening mid-slide drops it, and narrowing again does not slide.
        assert_eq!(at(2.05, None), None);
        assert_eq!(at(2.1, Some(NarrowView::Detail)), None);
    }

    #[test]
    fn the_list_beneath_a_sliding_chat_ignores_the_keyboard() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.link = LinkStatus::Connected;
        let alice = crate::model::Chat::new("123@s.whatsapp.net".into(), "Alice".into());
        let alan = crate::model::Chat::new("456@s.whatsapp.net".into(), "Alan".into());
        app.chats.push(alice.clone());
        app.chats.push(alan.clone());
        app.search = "Al".into();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let frame = std::cell::Cell::new(0.0);
        let run = |app: &mut App, events: Vec<egui::Event>| {
            frame.set(frame.get() + 1.0 / 60.0);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(frame.get()),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480.0, 780.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
        };
        // The search field holds the keyboard over the narrow list.
        run(&mut app, Vec::new());
        ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("chat-search")));
        run(&mut app, Vec::new());
        assert!(ctx.memory(|memory| memory.has_focus(egui::Id::new("chat-search"))));
        // A chat opens without the field giving the keyboard up (as a
        // notification click does), and slides in over the list.
        app.open_chat = Some(alan.id.clone());
        app.actions.clear();
        app.focus_search = true;
        app.scroll_chat_into_view = Some(alice.id.clone());
        let enter = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        run(&mut app, vec![enter(true), enter(false)]);
        assert!(
            !app.actions
                .iter()
                .any(|action| matches!(action, Action::OpenChat(_) | Action::Search(_))),
            "the dimmed list took the key: {:?}",
            app.actions
        );
        assert!(app.search_selected.is_none());
        // Requests meant for the list wait for it to come back.
        assert!(app.focus_search);
        assert_eq!(
            app.scroll_chat_into_view.as_deref(),
            Some(alice.id.as_str())
        );
    }

    #[test]
    fn a_sliding_chat_takes_no_presses_until_it_lands() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.link = LinkStatus::Connected;
        let chat = crate::model::Chat::new("123@s.whatsapp.net".into(), "Alice".into());
        app.chats.push(chat.clone());
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let time = std::cell::Cell::new(0.0);
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time.get()),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480.0, 780.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
        };
        let click = |app: &mut App, pos: egui::Pos2| {
            app.actions.clear();
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            run(app, vec![egui::Event::PointerMoved(pos)]);
            run(app, vec![press(true)]);
            run(app, vec![press(false)]);
            run(app, vec![egui::Event::PointerGone]);
            app.actions
                .iter()
                .any(|action| matches!(action, Action::CloseChat))
        };
        run(&mut app, Vec::new());
        // Open the chat and hold its slide halfway in.
        app.open_chat = Some(chat.id.clone());
        time.set(1.0);
        run(&mut app, Vec::new());
        time.set(1.0 + SLIDE_SECONDS / 2.0);
        run(&mut app, Vec::new());
        // Where Back ends up (its laid-out rect, which the slide only moves
        // on screen), and where it is drawn halfway in.
        let landed = ctx
            .data(|data| data.get_temp::<egui::Rect>(conversation::back_button_id()))
            .expect("Back is drawn")
            .center();
        let eased = 1.0 - 0.5_f32.powi(3);
        let drawn = landed + egui::vec2((1.0 - eased) * 480.0, 0.0);
        assert!(!click(&mut app, landed), "not drawn there yet");
        assert!(!click(&mut app, drawn), "still moving");
        // Once it has landed, Back takes the press.
        time.set(2.0);
        run(&mut app, Vec::new());
        assert!(
            click(&mut app, landed),
            "Back works once the chat is in place"
        );
    }

    #[test]
    fn a_scrolled_list_stays_put_through_both_slides() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.link = LinkStatus::Connected;
        for i in 0..60 {
            app.chats.push(crate::model::Chat {
                last_activity: 1,
                ..crate::model::Chat::new(format!("{i}@s.whatsapp.net"), format!("Chat {i}"))
            });
        }
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let time = std::cell::Cell::new(0.0);
        let run = |app: &mut App, events: Vec<egui::Event>| {
            time.set(time.get() + 1.0 / 60.0);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time.get()),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480.0, 780.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
            ctx.data(|data| data.get_temp::<f32>(chats::list_offset_id()))
                .unwrap_or_default()
        };
        // Scroll the narrow list down, and let it come to rest.
        run(&mut app, Vec::new());
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -300.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
        };
        for _ in 0..3 {
            run(
                &mut app,
                vec![
                    egui::Event::PointerMoved(egui::pos2(200.0, 500.0)),
                    wheel.clone(),
                ],
            );
        }
        run(&mut app, vec![egui::Event::PointerGone]);
        time.set(time.get() + 1.0);
        let scrolled = run(&mut app, Vec::new());
        assert!(scrolled > 100.0, "the list scrolled: {scrolled}");
        // The list shows the same rows beneath the chat sliding in, and as
        // it slides back in once the chat closes.
        for open in [Some("5@s.whatsapp.net".to_owned()), None] {
            app.open_chat = open;
            for frame in 0..4 {
                let offset = run(&mut app, Vec::new());
                assert!(
                    (offset - scrolled).abs() < 1.0,
                    "frame {frame} of the slide: {offset} vs {scrolled}"
                );
            }
            time.set(time.get() + 1.0);
            run(&mut app, Vec::new());
        }
        assert!((run(&mut app, Vec::new()) - scrolled).abs() < 1.0);
    }

    #[test]
    fn a_chat_opened_for_the_first_time_shows_its_end_in_the_first_frame() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        let chat = crate::model::Chat::new("123@s.whatsapp.net".into(), "Alice".into());
        app.chats.push(chat.clone());
        let mut conversation = crate::app::Conversation::default();
        for i in 0..60 {
            conversation.messages.push(crate::model::Message {
                id: format!("m{i}"),
                chat: chat.id.clone(),
                sender: "123@s.whatsapp.net".into(),
                sender_name: Some("Alice".into()),
                from_me: false,
                timestamp: 1000 + i,
                content: crate::model::Content::text(format!("Message {i}")),
                status: crate::model::Delivery::None,
                delivered_at: None,
                read_at: None,
                quoted: None,
                reactions: Vec::new(),
                edited: false,
                mentions: Vec::new(),
                forwarded: false,
                thumbnail: None,
                history_order: None,
            });
        }
        conversation.complete = true;
        app.conversations.insert(chat.id.clone(), conversation);
        // Another chat was open before, so the window is laid out already.
        let other = crate::model::Chat::new("456@s.whatsapp.net".into(), "Bob".into());
        app.chats.push(other.clone());
        app.open_chat = Some(other.id.clone());

        let ctx = egui::Context::default();
        theme::install(&ctx);
        let frame = |app: &mut App| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1180.0, 780.0),
                    )),
                    ..Default::default()
                },
                |ui| conversation::show(app, ui),
            );
            output.textures_delta.clear();
            output
        };
        for _ in 0..3 {
            frame(&mut app);
        }
        app.open_chat = Some(chat.id.clone());
        app.scroll_to_bottom = true;
        let output = frame(&mut app);
        // The text the reader sees: drawn inside its clip rect.
        let shown: Vec<String> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text)
                    if clipped.clip_rect.intersects(text.visual_bounding_rect()) =>
                {
                    Some(text.galley.text().to_owned())
                }
                _ => None,
            })
            .collect();
        assert!(
            shown.iter().any(|text| text == "Message 59"),
            "the newest message is in view at once: {shown:?}"
        );
        assert!(
            !shown.iter().any(|text| text == "Message 0"),
            "the oldest never flashes: {shown:?}"
        );
    }
}
