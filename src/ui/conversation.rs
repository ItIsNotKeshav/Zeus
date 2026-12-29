//! The open chat: its header, the messages, and the composer.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Key, KeyboardShortcut, Layout, Margin, Modifiers,
    Rect, Sense, Stroke, Vec2, pos2, vec2,
};

use super::widgets::FrostedPopup;
use crate::animation;
use crate::app::{App, Conversation, JumpHighlight, KeyScroll, LinkPreviewState, RowHeight};
use crate::geo::Spot;
use crate::markup;
use crate::model::{
    Action, Chat, ChatId, Content, Delivery, Dialog, LinkPreview, Media, MediaState, Message,
    PickerTab, PinFor, Scroll,
};
use crate::theme::{self, Icon, Palette};
use crate::wallpaper;

use super::focus::{self, Stop, TabStop};
use super::widgets;

/// Group-message avatar size.
const SENDER_AVATAR: f32 = 28.0;
/// Below this width a pane of a split drops the header's call buttons into
/// its menu.
const SPLIT_COMPACT: f32 = 520.0;
const BODY_SIZE: f32 = widgets::MESSAGE_TEXT_SIZE;
/// Extra space above the first message of a run from one side, on top of the
/// list's 3 points between rows.
const RUN_GAP: f32 = 5.0;
/// The same in the Messages style: runs stand 11.5 points apart there and a
/// run's balloons 3, at ZapFast's text size 12.8 and 3.3. The tail of the
/// run before hangs into it.
const MESSAGES_RUN_GAP: f32 = 10.0;
/// How much of the transcript's width a bubble may take in the Messages
/// style (`CKUIBehaviorMac.balloonMaxWidthPercent`), and in WhatsApp's.
const MESSAGES_WIDTH_SHARE: f32 = 0.65;
const WHATSAPP_WIDTH_SHARE: f32 = 0.72;
/// The transcript's side margin in the Messages style: the 20 points macOS
/// 27 leaves beside its balloons, at ZapFast's text size.
const MESSAGES_SIDE_MARGIN: i8 = 22;
/// The transcript's side margin in WhatsApp's style.
const WHATSAPP_SIDE_MARGIN: i8 = 18;
/// Room around a Messages bubble's contents: Messages' 12.5 points beside its
/// text and 7 above and below at ZapFast's text size, 13.9 and 7.8, rounded.
const MESSAGES_BUBBLE_MARGIN: Margin = Margin {
    left: 14,
    right: 14,
    top: 8,
    bottom: 8,
};

mod bubble;
mod composer;
mod content;
mod footer;
mod header;
mod media;
mod menus;
mod messages;
mod messages_style;
mod recording;
mod selection;
mod uploads;

pub use bubble::*;
pub(crate) use composer::*;
use content::*;
#[cfg(test)]
pub(crate) use footer::menu_shaded;
use footer::*;
use header::*;
use media::*;
use menus::*;
#[cfg(test)]
pub(crate) use messages::flying_to;
use messages::*;
use messages_style::*;
use recording::*;
use selection::*;
pub(crate) use uploads::*;
/// The side of a selecting row's check box, and the column that holds it.
const SELECT_BOX: f32 = 18.0;
const SELECT_GUTTER: f32 = SELECT_BOX + 14.0;
/// Footer label on an outgoing message that failed to send.
const NOT_SENT: &str = "Not sent";
const NOT_SENT_HINT: &str =
    "This message could not be sent, and Zeus will not retry it. Send it again yourself.";

/// How a pane of the chat panel takes part: the one chat of the panel, the
/// open chat of a split, or the other chat of a split, whose composer is a
/// quiet field a press anywhere in the pane wakes (it makes the chat the open
/// one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pane {
    Solo,
    Active,
    Passive,
    /// The pop-out window's transcript.
    PopOut,
    /// An open chat bubble's transcript.
    Bubble,
}

/// The open chat, alone in the chat panel or beside another chat.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let Some(chat) = app.current_chat().cloned() else {
        empty(app, ui);
        return;
    };
    let area = ui.max_rect();
    match super::split::layout(app, ui.ctx(), area) {
        Some(panes) => super::split::show(app, ui, panes, chat),
        // The same scope as a pane of a split has, so the chat's scroll
        // state and everything keyed by the ui survives a split opening or
        // closing around it.
        None => show_scoped(app, ui, area, chat, Pane::Solo),
    }
}

/// `chat`'s pane drawn in `rect`, in a scope keyed by the chat.
pub(super) fn show_scoped(app: &mut App, ui: &mut egui::Ui, rect: Rect, chat: Chat, pane: Pane) {
    let id = ("chat-pane", chat.id.clone());
    ui.scope_builder(egui::UiBuilder::new().id_salt(id).max_rect(rect), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        show_pane(app, ui, chat, pane);
    });
}

/// Demo/test: our newest text is being edited in its bubble, once drawn.
#[cfg(any(test, feature = "demo"))]
fn demo_edit(app: &mut App, ctx: &egui::Context, chat: &str) {
    if app.demo_popup != Some("edit-message") {
        return;
    }
    let own = app.conversations.get(chat).and_then(|conversation| {
        let mut rows = conversation.messages.iter().rev();
        rows.find_map(|message| match &message.content {
            Content::Text { text, .. } if message.from_me => {
                Some((message.id.clone(), text.clone()))
            }
            _ => None,
        })
    });
    let Some((id, text)) = own else {
        return;
    };
    let body = ctx.data(|data| data.get_temp::<Rect>(bubble_id(chat, &id).with("body")));
    let slot = inline_edit_slot(chat);
    // Kept open when another field takes the keyboard.
    let open = ctx.data(|data| data.get_temp::<(String, String)>(slot).is_some());
    if let Some(body) = body.filter(|_| !open) {
        ctx.data_mut(|data| {
            data.insert_temp(slot, (id, text));
            data.insert_temp(slot.with("size"), body.size());
        });
    }
}

fn show_pane(app: &mut App, ui: &mut egui::Ui, chat: Chat, pane: Pane) {
    let radius = if super::narrow(ui.ctx()) {
        egui::CornerRadius::ZERO
    } else {
        super::chat_card_corners(super::card_at_window_right(ui.ctx(), ui.max_rect()))
    };
    wallpaper::paint(ui, &app.wallpaper(), radius);
    let card = ui.max_rect();
    // The festive snow falls between the wallpaper and the messages, and
    // lies on the open chat's composer alone.
    let snowy = matches!(pane, Pane::Solo | Pane::Active);
    if snowy {
        super::snow::fall(app, ui, &chat);
    }
    let composing = snowy
        && chat.can_send()
        && !app.blocklist.contains(&chat.id)
        && app
            .selection
            .as_ref()
            .is_none_or(|(selected, _)| *selected != chat.id);
    #[cfg(any(test, feature = "demo"))]
    demo_edit(app, ui.ctx(), &chat.id);
    // While a message is edited in its bubble, the rest of the chat recedes
    // under a scrim on a layer of its own. Asked before the messages, so the
    // row they lift and the scrim agree on the frame.
    paint_edit_focus(ui.ctx(), &app.palette, &chat.id, card, radius);
    // On a vibrant window the messages scroll on under the header, as in
    // Messages: the header goes on a layer above them.
    if app.palette.vibrant() {
        let layer = egui::LayerId::new(egui::Order::Middle, ui.id().with("chat-header"));
        let bar = ui
            .scope_builder(egui::UiBuilder::new().layer_id(layer), |ui| {
                // Beneath the header: the messages under it, frosted, and a
                // veil of the chat's colour that keeps the title readable.
                let glass = ui.painter().add(egui::Shape::Noop);
                let veil = ui.painter().add(egui::Shape::Noop);
                header(app, ui, &chat, pane);
                let bar = ui.min_rect();
                // Strongest at the top, both ease off from within the bar to
                // a little below it, so where they start never shows.
                let frosted = bar.with_max_y(bar.bottom() + HEADER_TAIL);
                let ease = HEADER_TAIL + bar.height() * HEADER_EASE;
                ui.painter()
                    .set(glass, super::glass::sheet_shape(frosted, ease, radius));
                ui.painter().set(
                    veil,
                    header_veil(
                        app.palette.vibrant_header(app.palette.chat),
                        frosted,
                        ease,
                        radius,
                    ),
                );
                bar
            })
            .inner;
        // The pinned line hangs under the header on a layer of its own, over
        // frosted messages that scroll under it, and they start below it.
        let pins = has_live_pins(app, &chat);
        let below_pins = if pins {
            // A pill floating clear of the panel's edges, as the header's own
            // buttons do.
            let rect = Rect::from_min_size(
                pos2(
                    bar.left() + PIN_FLOAT_GAP,
                    bar.bottom() + PIN_FLOAT_GAP / 2.0,
                ),
                vec2(bar.width() - PIN_FLOAT_GAP * 2.0, PIN_ROW_HEIGHT),
            );
            let layer = egui::LayerId::new(egui::Order::Middle, ui.id().with("chat-pins"));
            ui.scope_builder(
                egui::UiBuilder::new().layer_id(layer).max_rect(rect),
                |ui| {
                    let glass = ui.painter().add(egui::Shape::Noop);
                    pin_banner(app, ui, &chat, true);
                    ui.painter().set(
                        glass,
                        super::glass::sheet_rounded(rect, PIN_ROW_HEIGHT / 2.0),
                    );
                },
            );
            rect.bottom() + PIN_FLOAT_GAP / 2.0
        } else {
            bar.bottom()
        };
        let bar = bar.with_max_y(below_pins);
        // The composer too floats on its own layer, over frosted messages
        // that scroll on under it, as under the header.
        let area = ui.available_rect_before_wrap();
        let layer = egui::LayerId::new(egui::Order::Middle, ui.id().with("chat-composer"));
        let foot = ui
            // Laid out from the bottom: a scope's own area spans from where
            // its layout starts to its last widget, and on this layer above
            // the messages it would take every click over them.
            .scope_builder(
                egui::UiBuilder::new()
                    .layer_id(layer)
                    .layout(Layout::bottom_up(Align::Min)),
                |ui| {
                    match pane {
                        Pane::Passive => quiet_composer(app, ui, &chat),
                        _ => composer(app, ui, &chat),
                    }
                    if snowy {
                        super::snow::settle(app, ui, &chat.id, card, composing);
                    }
                    // From a little above the field, or the reply, edit or voice
                    // strip over it, to the bottom, as wide as the chat. Nothing
                    // is blurred under it: the wallpaper and the theme's tint
                    // show through the translucent field.
                    let pill = ui
                        .ctx()
                        .data(|data| data.get_temp::<Rect>(composer_pill_id()))
                        .unwrap_or(area);
                    let top = pill.top().min(ui.min_rect().top());
                    Rect::from_x_y_ranges(
                        area.x_range(),
                        (top - 12.0).max(area.top())..=area.bottom(),
                    )
                },
            )
            .inner;
        let list = area.with_min_y(bar.top());
        // A strip opening over the field slides the messages up with it, so
        // the last one is never left behind it. The strips over the field
        // (reply, edit, link preview, attachments) open and close on their
        // own springs, which the messages follow exactly.
        let reply = strip_room(ui.ctx(), &chat.id);
        let over = theme::animate_value(
            ui.ctx(),
            ui.id().with("composer-over"),
            foot.height() - reply,
            theme::MOTION_QUICK,
        ) + reply;
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            messages_in(app, ui, &chat, bar.height(), over, pane);
        });
        // A vibrant window is flat, as Messages is: no shadows over the chat.
        return;
    }
    let header = header(app, ui, &chat, pane);
    pin_banner(app, ui, &chat, false);
    match pane {
        Pane::Passive => quiet_composer(app, ui, &chat),
        _ => composer(app, ui, &chat),
    }
    messages_in(app, ui, &chat, 0.0, 0.0, pane);
    if snowy {
        // Above the messages, which a snowman stands before.
        let layer = egui::LayerId::new(egui::Order::Middle, ui.id().with("chat-snow"));
        ui.scope_builder(egui::UiBuilder::new().layer_id(layer), |ui| {
            super::snow::settle(app, ui, &chat.id, card, composing);
        });
    }
    // Over the messages, which scroll under the header: a hairline, no
    // shadow, as the whole chat is flat.
    widgets::paint_edge_below(
        ui,
        &app.palette,
        header.left(),
        header.right(),
        header.bottom(),
    );
}

/// Height of the pinned-message line under the header. It is one line
/// whatever the number of pins, as on WhatsApp: it shows one pin at a time.
const PIN_ROW_HEIGHT: f32 = 44.0;
/// Gap between the banner edge and the pin count bar, and the icon's own box.
const PIN_ROW_INSET: f32 = 12.0;
const PIN_ICON: f32 = 16.0;
/// The bar at the line's left edge: one segment per pin, the shown one lit.
const PIN_BAR_WIDTH: f32 = 3.0;
const PIN_BAR_GAP: f32 = 2.0;

/// Which pin the line shows: the one it showed last, or the newest pin when
/// that one is gone. `rows` is newest first.
fn shown_pin(rows: &[crate::archive::Pinned], cursor: Option<&str>) -> usize {
    cursor
        .and_then(|id| rows.iter().position(|row| row.id == id))
        .unwrap_or(0)
}

/// The pin a click leaves on the line: the next older one, back to the
/// newest after the oldest, so repeated clicks walk every pin.
fn next_pin(rows: usize, shown: usize) -> usize {
    if rows == 0 { 0 } else { (shown + 1) % rows }
}

/// Which way an arrow on the pinned line steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PinStep {
    /// Up the transcript, to the next older pin.
    Older,
    /// Down the transcript, to the next newer pin.
    Newer,
}

/// The pin an arrow steps to from the one shown, or `None` at the end of the
/// pins that way. `rows` is newest first. The arrows stop at the ends rather
/// than wrap, so the reader always knows which way the next pin lies.
fn stepped_pin(rows: usize, shown: usize, step: PinStep) -> Option<usize> {
    match step {
        PinStep::Older => (shown + 1 < rows).then_some(shown + 1),
        PinStep::Newer => shown.checked_sub(1).filter(|_| rows > 0),
    }
}

/// Size of an arrow's icon on the pinned line, and the room each takes.
const PIN_ARROW_ICON: f32 = 16.0;
const PIN_ARROW_SLOT: f32 = PIN_ARROW_ICON + theme::ICON_BUTTON_PAD;

/// Where each segment of the pin count bar goes, top to bottom, for `count`
/// pins in a bar `height` tall. The newest pin is the bottom segment, as on
/// WhatsApp.
fn pin_bar_segments(top: f32, height: f32, count: usize) -> Vec<(f32, f32)> {
    let count = count.max(1);
    let gaps = PIN_BAR_GAP * (count - 1) as f32;
    let segment = ((height - gaps) / count as f32).max(1.0);
    (0..count)
        .map(|index| {
            let start = top + (segment + PIN_BAR_GAP) * index as f32;
            (start, start + segment)
        })
        .collect()
}

/// The chat's pinned messages under its header, one line like WhatsApp's: it
/// shows one pin, the newest first, with the message's own words cut off with
/// an ellipsis when they do not fit. Clicking it opens that message and moves
/// the line on to the next pin, so repeated clicks walk the chat's pins. A bar
/// at its left has a segment per pin and lights the one shown. With more than
/// one pin, an up and a down arrow at its right go straight to the older or
/// newer pin, so a long group's pins are reached without scrolling.
fn pin_banner(app: &mut App, ui: &mut egui::Ui, chat: &Chat, floating: bool) {
    let now = crate::util::now();
    if let Some(wait) = app.chat_pins.get(&chat.id).and_then(|rows| {
        rows.iter()
            .filter(|row| row.expires_at > now)
            .map(|row| row.expires_at)
            .min()
    }) {
        let left = wait.saturating_sub(now).clamp(0, 86_400) as u64;
        ui.ctx()
            .request_repaint_after(Duration::from_secs(left.saturating_add(1)));
    }
    let rows = live_pins(
        app.chat_pins.get(&chat.id).map_or(&[][..], Vec::as_slice),
        now,
    );
    if rows.is_empty() {
        return;
    }
    // Which pin is shown is the view's own state, kept per chat.
    let cursor_id = pin_cursor_id(&chat.id);
    let cursor = ui.ctx().data(|data| data.get_temp::<String>(cursor_id));
    let shown = shown_pin(&rows, cursor.as_deref());
    let row = &rows[shown];
    let palette = app.palette;
    let (bar, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), PIN_ROW_HEIGHT), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let radius = if floating { PIN_ROW_HEIGHT / 2.0 } else { 0.0 };
    ui.painter().rect_filled(
        bar,
        radius,
        if response.hovered() {
            palette.surface_hover
        } else if floating {
            palette.frosted(palette.panel)
        } else {
            palette.panel
        },
    );
    // Newest pin at the bottom, so the bar fills upward as pins are added.
    let segments = pin_bar_segments(bar.top() + 8.0, bar.height() - 16.0, rows.len());
    let left = bar.left() + PIN_ROW_INSET + if floating { 8.0 } else { 0.0 };
    for (index, (top, bottom)) in segments.iter().enumerate() {
        let pin = rows.len() - 1 - index;
        let colour = if pin == shown {
            palette.accent
        } else {
            palette.dim
        };
        ui.painter().rect_filled(
            Rect::from_x_y_ranges(left..=left + PIN_BAR_WIDTH, *top..=*bottom),
            PIN_BAR_WIDTH / 2.0,
            colour,
        );
    }
    let icon_left = left + PIN_BAR_WIDTH + 10.0;
    let icon = Rect::from_center_size(
        pos2(icon_left + PIN_ICON / 2.0, bar.center().y),
        Vec2::splat(PIN_ICON),
    );
    theme::paint_icon(ui, Icon::Pin, icon, 14.0, palette.accent);
    let text_left = icon_left + PIN_ICON + 8.0;
    let right = bar.right() - PIN_ROW_INSET - if floating { 8.0 } else { 0.0 };
    let arrows = rows.len() > 1;
    let text_right = if arrows {
        right - PIN_ARROW_SLOT * 2.0 + theme::ICON_BUTTON_PAD / 2.0 - 4.0
    } else {
        right
    };
    let text_width = (text_right - text_left).max(1.0);
    let label = widgets::line(
        ui,
        &crate::markup::plain(&app.resolve_mention_tokens(&row.text), &[]),
        theme::regular(theme::TEXT_CONTROL),
        palette.text,
        text_width,
        1,
    );
    label.paint(
        ui,
        pos2(text_left, bar.center().y - label.size().y / 2.0),
        palette.text,
    );
    theme::reveal_focus(&response);
    let described = crate::i18n::gettext(app.locale, "Pinned message {index} of {count}: {text}")
        .replace("{index}", &(shown + 1).to_string())
        .replace("{count}", &rows.len().to_string())
        .replace("{text}", &row.text);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &described)
    });
    if response.clicked() {
        app.actions.push(Action::OpenPinned {
            chat: chat.id.clone(),
            message: row.id.clone(),
        });
        let next = rows[next_pin(rows.len(), shown)].id.clone();
        ui.ctx().data_mut(|data| data.insert_temp(cursor_id, next));
    }
    if arrows {
        // Down at the far right, up beside it, both inside the pill's ends.
        let slot = |index: f32| {
            Rect::from_min_size(
                pos2(
                    right + theme::ICON_BUTTON_PAD / 2.0 - PIN_ARROW_SLOT * (index + 1.0),
                    bar.center().y - PIN_ARROW_SLOT / 2.0,
                ),
                Vec2::splat(PIN_ARROW_SLOT),
            )
        };
        for (step, rect) in [(PinStep::Older, slot(1.0)), (PinStep::Newer, slot(0.0))] {
            let target = stepped_pin(rows.len(), shown, step);
            let (icon, label) = match step {
                PinStep::Older => (Icon::ChevronUp, "Older pinned message"),
                PinStep::Newer => (Icon::ChevronDown, "Newer pinned message"),
            };
            let label = crate::i18n::gettext(app.locale, label);
            let clicked = ui
                .scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    ui.add_enabled_ui(target.is_some(), |ui| {
                        theme::icon_button(
                            ui,
                            icon,
                            PIN_ARROW_ICON,
                            if target.is_some() {
                                palette.secondary
                            } else {
                                palette.dim
                            },
                            palette.text,
                            &label,
                        )
                        .clicked()
                    })
                    .inner
                })
                .inner;
            if clicked && let Some(target) = target {
                let pin = &rows[target];
                app.actions.push(Action::OpenPinned {
                    chat: chat.id.clone(),
                    message: pin.id.clone(),
                });
                ui.ctx()
                    .data_mut(|data| data.insert_temp(cursor_id, pin.id.clone()));
            }
        }
    }
}

/// Where the pin line keeps the id of the pin it shows, per chat.
fn pin_cursor_id(chat: &str) -> egui::Id {
    egui::Id::new(("pin-cursor", chat))
}

fn empty(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    super::split::publish_area(ui.ctx(), ui.max_rect(), app);
    let rect = ui.max_rect();
    // A quiet mark and one line saying what to do. The window already says
    // which app this is, so the brand is not repeated in words.
    let center = rect.center() - vec2(0.0, 30.0);
    theme::logo(
        ui,
        center - vec2(0.0, 48.0),
        56.0,
        palette.surface,
        palette.dim,
    );
    ui.painter().text(
        center + vec2(0.0, theme::SPACE_S),
        Align2::CENTER_CENTER,
        if app.chats.is_empty() {
            crate::i18n::gettext(app.locale, "Your chats appear on the left as they load.")
        } else {
            crate::i18n::gettext(app.locale, "Select a chat on the left.")
        },
        theme::medium(theme::TEXT_BODY),
        palette.secondary,
    );
    if app.settings.show_shortcut_hints {
        ui.painter().text(
            center + vec2(0.0, theme::SPACE_S + 26.0),
            Align2::CENTER_CENTER,
            super::keys::label(
                crate::i18n::gettext(app.locale, "Ctrl+K to search · ? for keyboard shortcuts")
                    .as_ref(),
            ),
            theme::regular(theme::TEXT_CAPTION),
            palette.dim,
        );
    }
}

/// The share of a vibrant header, from its bottom, over which its frost and
/// veil begin to ease off.
pub(super) const HEADER_EASE: f32 = 0.35;
/// How far below a vibrant header its frost and veil carry on, easing off.
pub(super) const HEADER_TAIL: f32 = 24.0;
/// Rows of the veil's ease, enough for its curve to look smooth.
const VEIL_STEPS: usize = 8;

/// Horizontal inset of a top corner's quarter circle, `radius` points, at
/// `y_off` points below the top of the card. Past the arc the side is square.
fn arc_inset(radius: f32, y_off: f32) -> f32 {
    if radius <= 0.0 || y_off >= radius {
        0.0
    } else {
        let dy = radius - y_off;
        radius - (radius * radius - dy * dy).max(0.0).sqrt()
    }
}

/// The veil over a vibrant header's frost: `top` at the top, then
/// easing to nothing over the bottom `ease` points of `rect` along the same
/// curve as the frost, so the messages under it never stop at a line. Its
/// top corners follow the card's `radius`, so they stay round over a
/// see-through window too.
pub(super) fn header_veil(
    top: Color32,
    rect: Rect,
    ease: f32,
    radius: impl Into<egui::CornerRadius>,
) -> egui::Shape {
    let start = rect.bottom() - ease;
    let corners = radius.into();
    let limit = (rect.height() - ease).max(0.0);
    let left = f32::from(corners.nw).clamp(0.0, limit);
    let right = f32::from(corners.ne).clamp(0.0, limit);
    let radius = left.max(right);
    let mut mesh = egui::Mesh::default();
    let mut row = |y: f32, left_inset: f32, right_inset: f32, color: Color32| {
        mesh.colored_vertex(pos2(rect.left() + left_inset, y), color);
        mesh.colored_vertex(pos2(rect.right() - right_inset, y), color);
    };
    // Down each top corner's quarter circle, then straight. Equal corners
    // keep the sine samples, so a uniform card does not move.
    if radius > 0.0 {
        let uniform = (left - right).abs() < f32::EPSILON;
        for step in 0..CORNER_STEPS {
            let angle = std::f32::consts::FRAC_PI_2 * step as f32 / CORNER_STEPS as f32;
            let y_off = radius - radius * angle.cos();
            let (left_inset, right_inset) = if uniform {
                let inset = radius - radius * angle.sin();
                (inset, inset)
            } else {
                (arc_inset(left, y_off), arc_inset(right, y_off))
            };
            row(rect.top() + y_off, left_inset, right_inset, top);
        }
    }
    row(rect.top() + radius, 0.0, 0.0, top);
    for step in 0..=VEIL_STEPS {
        let t = step as f32 / VEIL_STEPS as f32;
        // smoothstep, as the frost's shader eases.
        let strength = 1.0 - t * t * (3.0 - 2.0 * t);
        row(start + ease * t, 0.0, 0.0, top.gamma_multiply(strength));
    }
    let rows = mesh.vertices.len() as u32 / 2;
    for row in 0..rows - 1 {
        let at = row * 2;
        mesh.add_triangle(at, at + 1, at + 3);
        mesh.add_triangle(at, at + 3, at + 2);
    }
    egui::Shape::mesh(mesh)
}

/// How round the glass under a vibrant header's name is: straight-sided,
/// leaving room around the text, rather than a capsule.
const NAME_GLASS_RADIUS: f32 = 18.0;
/// The room around the name and status on their glass: wide at the sides,
/// and little above, so the glass keeps clear of the window's top edge.
const NAME_GLASS_PADDING: Vec2 = vec2(14.0, 3.5);
/// The room above and below a name alone on its glass.
const NAME_GLASS_SINGLE: f32 = 7.0;
/// How tall the name and status stand together on glass: less than the
/// avatar, so the two lines sit a little closer around its middle.
const NAME_GLASS_LINES: f32 = 32.0;
/// How wide the round glass under each of a vibrant header's buttons is.
const BUTTON_GLASS: f32 = 36.0;
/// The space between two of a vibrant header's buttons, beyond their glass.
pub(super) const BUTTON_GAP: f32 = 10.0;
/// The space between search, video and audio, which read as one group.
const GROUP_GAP: f32 = 4.0;
/// The space between that group and More.
const MORE_GAP: f32 = 12.0;

/// The round glass under one of a vibrant header's buttons, without an outline.
pub(super) fn glass_button(palette: &Palette, button: Rect) -> egui::Shape {
    glass_fill(
        palette,
        Rect::from_center_size(button.center(), Vec2::splat(BUTTON_GLASS)),
        BUTTON_GLASS / 2.0,
    )
}

/// Header glass with no outline: the veil thickened where it sits.
fn glass_fill(palette: &Palette, rect: Rect, radius: f32) -> egui::Shape {
    egui::Shape::rect_filled(
        rect,
        CornerRadius::from(radius),
        palette.vibrant_pill(palette.chat),
    )
}

/// Glass under a vibrant header's name or one of its buttons: the veil
/// thickened where they sit, with a faint edge, as Messages floats them.
pub(crate) fn glass(palette: &Palette, rect: Rect, radius: f32) -> egui::Shape {
    let radius = CornerRadius::from(radius);
    egui::Shape::Vec(vec![
        egui::Shape::rect_filled(rect, radius, palette.vibrant_pill(palette.chat)),
        egui::Shape::rect_stroke(
            rect,
            radius,
            Stroke::new(1.0, palette.text.gamma_multiply(0.08)),
            egui::StrokeKind::Inside,
        ),
    ])
}

/// The picture over a Messages title: a little over the Mac's 37 points,
/// which belong to 13-point text, as this text is larger.
const TITLE_PICTURE: f32 = 44.0;
/// The capsule the name stands on, hung over the picture's foot.
const TITLE_CAPSULE: f32 = 27.0;
/// How far the capsule covers the picture.
const TITLE_OVERLAP: f32 = 5.0;
/// How much taller the capsule is with a status under the name.
const TITLE_STATUS: f32 = 13.0;
/// How tall the picture and its capsule stand with a status. The header keeps
/// this room always, so nothing moves when one comes or goes.
const TITLE_HEIGHT: f32 = TITLE_PICTURE + TITLE_CAPSULE + TITLE_STATUS - TITLE_OVERLAP;
/// Room over the header's row of buttons.
const TITLE_MARGIN: f32 = 8.0;
/// Room over the picture, clear of the card's edge.
const TITLE_TOP: f32 = theme::SPACE_M;
/// Room under the capsule, where the header's veil already eases off.
const TITLE_FOOT: f32 = theme::SPACE_XS;
/// Room at either end of the capsule: off the spacing scale, a little short
/// of its round ends' radius, as Messages sets its name.
const TITLE_PAD: f32 = 10.0;
/// The chevron that says the title opens the chat's info.
const TITLE_CHEVRON: f32 = 12.0;

/// The Messages title: the chat's picture in the middle of the header with
/// its name on a glass capsule over the picture's foot, and a chevron, since
/// the header opens the info panel. `status` is a line under the name. It
/// keeps inside `room`, off the buttons, and centres on the whole header
/// while it fits there. `drop` is how far the header's row sits below its
/// usual margin.
#[allow(clippy::too_many_arguments)]
fn centred_title(
    ui: &egui::Ui,
    palette: &Palette,
    chat: &Chat,
    title: &str,
    status: Option<(&str, Color32)>,
    picture: Option<&std::path::Path>,
    room: Rect,
    drop: f32,
) {
    let whole = ui.max_rect();
    let fixed = 2.0 * TITLE_PAD + TITLE_CHEVRON;
    let most = (room.width() - fixed).max(1.0);
    let name = widgets::line(ui, title, theme::semibold(BODY_SIZE), palette.text, most, 1);
    let status = status.map(|(words, color)| {
        let most = (room.width() - 2.0 * TITLE_PAD).max(1.0);
        (
            widgets::line(ui, words, theme::regular(theme::TEXT_MICRO), color, most, 1),
            color,
        )
    });
    let width = (name.size().x + fixed).max(
        status
            .as_ref()
            .map_or(0.0, |(line, _)| line.size().x + 2.0 * TITLE_PAD),
    );
    let under = theme::animate_value(
        ui.ctx(),
        ui.id().with("title-status"),
        if status.is_some() { TITLE_STATUS } else { 0.0 },
        theme::MOTION_QUICK,
    );
    // The picture and its capsule stand taller than the row of buttons, from
    // near the card's edge down into the room it leaves under the row.
    let top = whole.top() - drop + TITLE_TOP - TITLE_MARGIN;
    let half = width / 2.0;
    let x = whole
        .center()
        .x
        .min(room.right() - half)
        .max(room.left() + half);
    let avatar = Rect::from_min_size(
        pos2(x - TITLE_PICTURE / 2.0, top),
        Vec2::splat(TITLE_PICTURE),
    );
    widgets::paint_avatar(ui, palette, avatar, title, &chat.id, picture);
    if chat.disappearing_timer().is_some() {
        // Clear of the capsule, which covers the picture's foot.
        let raised = avatar.translate(vec2(0.0, -2.0 * TITLE_OVERLAP));
        widgets::paint_disappearing_badge(ui, palette, raised);
    }
    let capsule = Rect::from_min_size(
        pos2(x - half, avatar.bottom() - TITLE_OVERLAP),
        vec2(width, TITLE_CAPSULE + under),
    );
    ui.painter()
        .add(glass(palette, capsule, TITLE_CAPSULE / 2.0));
    let y = capsule.top() + TITLE_CAPSULE / 2.0;
    // The name and its chevron centre as one over a longer status.
    let at = x - (name.size().x + fixed) / 2.0 + TITLE_PAD;
    name.paint(ui, pos2(at, y - name.size().y / 2.0), palette.text);
    if let Some((line, color)) = &status {
        let top = y + name.size().y / 2.0 - theme::SPACE_HAIR;
        line.paint(ui, pos2(x - line.size().x / 2.0, top), *color);
    }
    theme::paint_icon(
        ui,
        Icon::ChevronRight,
        Rect::from_center_size(
            // The glyph fills the middle of its box, so it looks centred in
            // the round end 2 points past where the box would sit.
            pos2(at + name.size().x + TITLE_CHEVRON / 2.0 + 2.0, y),
            Vec2::splat(TITLE_CHEVRON),
        ),
        TITLE_CHEVRON,
        palette.dim,
    );
}

fn header(app: &mut App, ui: &mut egui::Ui, chat: &Chat, pane: Pane) -> Rect {
    let palette = app.palette;
    let title = app.chat_title(chat);
    // Beside the list or the rail, the header's row sits as far down as the
    // list's title row, so the two read as one line; the card's own gutter
    // already gives part of it. A narrow window shows the chat alone and
    // keeps the header tight.
    let drop = if super::narrow(ui.ctx()) {
        0
    } else {
        (super::chats::HEADER_DROP - super::chats::CARD_GAP) as i8
    };
    // The Messages title stands taller than the row of buttons.
    let bottom = if palette.bubbles == theme::BubbleStyle::Messages {
        (TITLE_TOP - TITLE_MARGIN + TITLE_HEIGHT - HEADER_ROW + TITLE_FOOT) as i8 - drop
    } else {
        8
    };
    egui::Panel::top(ui.id().with("chat-header"))
        .show_separator_line(false)
        .frame(
            Frame::new()
                // On a vibrant window the messages scroll on under it,
                // frosted, with the veil drawn beneath the header instead.
                .fill(if palette.vibrant() {
                    Color32::TRANSPARENT
                } else {
                    palette.panel
                })
                .inner_margin(Margin {
                    left: 14,
                    right: 14,
                    top: TITLE_MARGIN as i8 + drop,
                    bottom,
                }),
        )
        .show(ui, |ui| {
            // The chat list, expanded or collapsed, clears the traffic lights.
            if theme::chrome_in_headers(ui.ctx()) {
                super::titlebar_drag(ui, ui.max_rect());
            }
            let narrow = super::narrow(ui.ctx());
            let row = ui.horizontal(|ui| {
                // Give both rows a fixed height so their contents align.
                ui.set_min_height(HEADER_ROW);
                // With no chat list beside it, the header clears the traffic
                // lights itself.
                if narrow && theme::buttons_in_headers(ui.ctx()) {
                    ui.add_space(theme::traffic_light_inset(ui.ctx()));
                } else if app.sidebar_mode() == crate::model::SidebarDisplayMode::CollapsedIconsOnly
                    && app.page == crate::model::Page::Chats
                {
                    // Beside the rail alone, the lights reach over this header.
                    ui.add_space(super::rail::lights_overhang(ui.ctx()));
                }
                let picture = app.avatar(&chat.id);
                let (subtitle, color) = subtitle(app, chat);
                let call_here = app.call_live_here(&chat.id);
                // More and Search, and Back in a narrow window, and the call
                // buttons in a person's or a group's chat, each on its own
                // glass with room around it on a vibrant window.
                let can_call = callable(chat, app.me.as_deref());
                // Hiding calls leaves an ongoing call's hang-up button in place.
                let hide_calls = app.settings.hide_call_buttons && !call_here;
                // A pane of a split is narrower: the call buttons move into
                // its menu, and the pane's own close button takes their room.
                let compact = pane != Pane::Solo && ui.available_width() < SPLIT_COMPACT;
                let call_buttons = if can_call && !hide_calls && !compact {
                    if call_here { 1.0 } else { 2.0 }
                } else {
                    0.0
                };
                // Messages has the way back at the far left, across from the
                // other buttons, where its title leaves the room.
                let centred = palette.bubbles == theme::BubbleStyle::Messages;
                let back_left = narrow && centred;
                let start = ui.available_rect_before_wrap().left();
                let buttons = if narrow && !back_left { 3.0 } else { 2.0 }
                    + call_buttons
                    + if pane == Pane::Solo { 0.0 } else { 1.0 };
                let right_controls = if palette.vibrant() {
                    buttons * 36.0
                        + (buttons - 0.5) * GROUP_GAP
                        + (MORE_GAP - GROUP_GAP)
                        + (BUTTON_GLASS - 30.0)
                } else {
                    buttons * 36.0
                };
                if centred {
                    // The people in a group are on its info panel; here only
                    // who is typing is news.
                    let quiet = chat.is_group() && app.typing_in(&chat.id).is_empty();
                    let room = ui.available_rect_before_wrap();
                    centred_title(
                        ui,
                        &palette,
                        chat,
                        &title,
                        (!quiet && !subtitle.is_empty()).then_some((subtitle.as_str(), color)),
                        picture.as_deref(),
                        if back_left {
                            room.with_min_x(start + BUTTON_GLASS + theme::SPACE_M)
                        } else {
                            room
                        }
                        .with_max_x(
                            (room.right() - right_controls - theme::SPACE_M)
                                .max(room.left() + BUTTON_GLASS + theme::SPACE_M),
                        ),
                        f32::from(drop),
                    );
                }
                // On a vibrant window the name and the buttons sit on glass
                // pills, drawn beneath them once they are measured.
                let name_pill = ui.painter().add(egui::Shape::Noop);
                let mut text = Rect::NOTHING;
                let mut avatar = Rect::NOTHING;
                // Treat the avatar, name, and subtitle as one info button.
                let block = ui
                    .scope(|ui| {
                        // Fix the child height before centering its contents.
                        ui.allocate_ui_with_layout(
                            vec2(
                                (ui.available_width() - right_controls).max(80.0),
                                HEADER_ROW,
                            ),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                if centred {
                                    return;
                                }
                                let avatar_response = widgets::avatar(
                                    ui,
                                    &palette,
                                    &title,
                                    &chat.id,
                                    40.0,
                                    picture.as_deref(),
                                );
                                avatar = avatar_response.rect;
                                if chat.disappearing_timer().is_some() {
                                    widgets::paint_disappearing_badge(
                                        ui,
                                        &palette,
                                        avatar_response.rect,
                                    );
                                }
                                // Room for the name's glass pill to clear the avatar.
                                ui.add_space(if palette.vibrant() { 14.0 } else { 4.0 });
                                ui.vertical(|ui| {
                                    // The outer allocation already stops short of the
                                    // buttons: take all that remains of it.
                                    let width = ui.available_width().max(80.0);
                                    ui.set_max_width(width);
                                    // On glass the lines centre on the avatar: the
                                    // column starts at the row's top otherwise.
                                    if palette.vibrant() {
                                        let column = if subtitle.is_empty() {
                                            40.0
                                        } else {
                                            NAME_GLASS_LINES
                                        };
                                        let top = avatar.center().y - column / 2.0;
                                        ui.add_space((top - ui.cursor().top()).max(0.0));
                                    }
                                    if subtitle.is_empty() {
                                        // Center the name on the avatar.
                                        ui.allocate_ui_with_layout(
                                            vec2(width, 40.0),
                                            Layout::left_to_right(Align::Center),
                                            |ui| {
                                                text = widgets::rich_text(
                                                    ui,
                                                    &title,
                                                    // Lighter on glass, as Apple's.
                                                    if palette.vibrant() {
                                                        theme::medium(theme::TEXT_SECTION)
                                                    } else {
                                                        theme::semibold(theme::TEXT_SECTION)
                                                    },
                                                    palette.text,
                                                )
                                                .rect;
                                            },
                                        );
                                    } else {
                                        // Align the name and subtitle with the avatar edges,
                                        // or on glass a little closer, around its middle.
                                        ui.allocate_ui_with_layout(
                                            vec2(
                                                width,
                                                if palette.vibrant() {
                                                    NAME_GLASS_LINES
                                                } else {
                                                    40.0
                                                },
                                            ),
                                            Layout::top_down(Align::Min),
                                            |ui| {
                                                text = widgets::rich_text(
                                                    ui,
                                                    &title,
                                                    theme::semibold(if palette.vibrant() {
                                                        14.0
                                                    } else {
                                                        15.0
                                                    }),
                                                    palette.text,
                                                )
                                                .rect;
                                                ui.with_layout(
                                                    Layout::bottom_up(Align::Min),
                                                    |ui| {
                                                        text = text.union(
                                                            widgets::rich_text(
                                                                ui,
                                                                &subtitle,
                                                                theme::regular(
                                                                    if palette.vibrant() {
                                                                        11.5
                                                                    } else {
                                                                        12.5
                                                                    },
                                                                ),
                                                                color,
                                                            )
                                                            .rect,
                                                        );
                                                    },
                                                );
                                            },
                                        );
                                    }
                                });
                            },
                        );
                    })
                    .response;
                if palette.vibrant() && text.is_positive() {
                    // A lone name gets Apple's roomier padding.
                    let padding = vec2(
                        NAME_GLASS_PADDING.x,
                        if subtitle.is_empty() {
                            NAME_GLASS_SINGLE
                        } else {
                            NAME_GLASS_PADDING.y
                        },
                    );
                    // Centred on the avatar, whatever room the lines leave
                    // above and below their glyphs.
                    let glass_rect = Rect::from_center_size(
                        pos2(text.center().x, avatar.center().y),
                        text.size() + 2.0 * padding,
                    );
                    ui.painter().set(
                        name_pill,
                        glass_fill(&palette, glass_rect, NAME_GLASS_RADIUS),
                    );
                }
                // The whole row opens the info panel; the buttons, added
                // after this target, take their own clicks.
                let row_rect = Rect::from_min_max(
                    pos2(ui.max_rect().left(), ui.max_rect().top()),
                    pos2(ui.max_rect().right(), ui.max_rect().top() + HEADER_ROW),
                );
                let block = ui
                    .interact(
                        row_rect.union(block.rect),
                        ui.id().with("chat-header-info"),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if block.clicked() {
                    app.actions.push(Action::OpenInfo(chat.id.clone()));
                }
                // The item and the width that has to hold it are measured from
                // the same localized label: a translation wider than the
                // English one would otherwise be clipped.
                let leave_label = if chat.is_channel() {
                    crate::i18n::gettext(app.locale, "Leave channel")
                } else {
                    crate::i18n::gettext(app.locale, "Leave group")
                };
                let select_messages_label = crate::i18n::gettext(app.locale, "Select messages");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // Each button on a vibrant window floats on its own glass,
                    // with room around it.
                    if palette.vibrant() {
                        ui.add_space(BUTTON_GAP / 2.0);
                    }
                    // A pane of a split closes on its own: the other fills
                    // the panel.
                    if pane != Pane::Solo {
                        let close_glass = ui.painter().add(egui::Shape::Noop);
                        let close = theme::icon_button(
                            ui,
                            Icon::X,
                            18.0,
                            palette.secondary,
                            palette.text,
                            &crate::i18n::gettext(app.locale, "Close pane"),
                        );
                        if palette.vibrant() {
                            ui.painter()
                                .set(close_glass, glass_button(&palette, close.rect));
                            ui.add_space(BUTTON_GAP);
                        }
                        if close.clicked() {
                            app.actions.push(Action::CloseSplit(chat.id.clone()));
                        }
                    }
                    let more_glass = ui.painter().add(egui::Shape::Noop);
                    let more = theme::icon_button(
                        ui,
                        Icon::Ellipsis,
                        18.0,
                        palette.secondary,
                        palette.text,
                        &crate::i18n::gettext(app.locale, "More"),
                    );
                    if palette.vibrant() {
                        ui.painter()
                            .set(more_glass, glass_button(&palette, more.rect));
                    }
                    let info_label = crate::i18n::gettext(app.locale, "Info");
                    let pin_label = if chat.pinned {
                        crate::i18n::gettext(app.locale, "Unpin")
                    } else {
                        crate::i18n::gettext(app.locale, "Pin to top")
                    };
                    let archive_label = if chat.archived {
                        crate::i18n::gettext(app.locale, "Unarchive")
                    } else {
                        crate::i18n::gettext(app.locale, "Archive")
                    };
                    let export_label = crate::i18n::gettext(app.locale, "Export chat");
                    let clear_label = crate::i18n::gettext(app.locale, "Clear chat");
                    // A picture of its own, over the account's wallpaper.
                    let own_wallpaper = app
                        .account()
                        .settings
                        .chat_wallpapers
                        .contains_key(&chat.id);
                    let wallpaper_label = if own_wallpaper {
                        crate::i18n::gettext(app.locale, "Change chat wallpaper…")
                    } else {
                        crate::i18n::gettext(app.locale, "Set chat wallpaper…")
                    };
                    let remove_wallpaper_label =
                        crate::i18n::gettext(app.locale, "Remove chat wallpaper");
                    let copy_number_label = crate::i18n::gettext(app.locale, "Copy number");
                    let close_label = crate::i18n::gettext(app.locale, "Close chat");
                    let pop_out_label = crate::i18n::gettext(app.locale, "Pop out chat");
                    let swap_label = crate::i18n::gettext(app.locale, "Swap sides");
                    let bubble_label = crate::i18n::gettext(app.locale, "Open as bubble");
                    let voice_label = crate::i18n::gettext(app.locale, "Voice call");
                    let video_label = crate::i18n::gettext(app.locale, "Video call");
                    let width = widgets::menu_width(
                        ui,
                        &[
                            info_label.as_ref(),
                            select_messages_label.as_ref(),
                            pin_label.as_ref(),
                            archive_label.as_ref(),
                            export_label.as_ref(),
                            clear_label.as_ref(),
                            wallpaper_label.as_ref(),
                            remove_wallpaper_label.as_ref(),
                            leave_label.as_ref(),
                            copy_number_label.as_ref(),
                            close_label.as_ref(),
                            pop_out_label.as_ref(),
                            bubble_label.as_ref(),
                            swap_label.as_ref(),
                            voice_label.as_ref(),
                            video_label.as_ref(),
                        ],
                        true,
                    );
                    // Demo/test: hold this menu open for a screenshot.
                    #[cfg(any(test, feature = "demo"))]
                    if app.open_header_menu.as_deref() == Some(chat.id.as_str()) {
                        egui::Popup::open_id(ui.ctx(), more.id.with("popup"));
                    }
                    egui::Popup::menu(&more)
                        .width(width)
                        .frame(widgets::menu_frame(&palette))
                        .show_compact(ui.ctx(), &palette, |ui| {
                            if widgets::menu_item_inset(ui, &palette, info_label.as_ref()) {
                                app.actions.push(Action::OpenInfo(chat.id.clone()));
                            }
                            if widgets::menu_item_inset(
                                ui,
                                &palette,
                                select_messages_label.as_ref(),
                            ) {
                                app.actions.push(Action::StartSelection);
                            }
                            if widgets::menu_item(
                                ui,
                                &palette,
                                Some(if chat.pinned { Icon::PinOff } else { Icon::Pin }),
                                pin_label.as_ref(),
                            ) {
                                app.actions
                                    .push(Action::SetPinned(chat.id.clone(), !chat.pinned));
                            }
                            if widgets::menu_item(
                                ui,
                                &palette,
                                Some(Icon::Archive),
                                archive_label.as_ref(),
                            ) {
                                app.actions
                                    .push(Action::SetArchived(chat.id.clone(), !chat.archived));
                            }
                            if compact && can_call && !hide_calls {
                                if widgets::menu_item(
                                    ui,
                                    &palette,
                                    Some(Icon::Phone),
                                    voice_label.as_ref(),
                                ) {
                                    app.actions.push(Action::StartCall(chat.id.clone()));
                                }
                                if widgets::menu_item(
                                    ui,
                                    &palette,
                                    Some(Icon::Video),
                                    video_label.as_ref(),
                                ) {
                                    app.actions.push(Action::StartVideoCall(chat.id.clone()));
                                }
                            }
                            widgets::menu_separator(ui, &palette);
                            if let Some(phone) = chat.phone()
                                && widgets::menu_item(
                                    ui,
                                    &palette,
                                    Some(Icon::Copy),
                                    copy_number_label.as_ref(),
                                )
                            {
                                app.actions.push(Action::CopyText(format!("+{phone}")));
                            }
                            if widgets::menu_item_enabled_inset(
                                ui,
                                &palette,
                                export_label.as_ref(),
                                !chat.locked && app.chat_export.is_none(),
                            ) {
                                app.actions.push(Action::ShowDialog(Dialog::ExportChat {
                                    chat: chat.id.clone(),
                                    include_media: false,
                                }));
                            }
                            if widgets::menu_item_inset(ui, &palette, wallpaper_label.as_ref()) {
                                app.actions.push(Action::PickChatWallpaper(chat.id.clone()));
                            }
                            if own_wallpaper
                                && widgets::menu_item_inset(
                                    ui,
                                    &palette,
                                    remove_wallpaper_label.as_ref(),
                                )
                            {
                                app.actions
                                    .push(Action::RemoveChatWallpaper(chat.id.clone()));
                            }
                            if app.settings.split_view
                                && widgets::menu_item_inset(ui, &palette, pop_out_label.as_ref())
                            {
                                app.actions.push(Action::PopOut(chat.id.clone()));
                            }
                            if app.settings.chat_bubbles
                                && !chat.locked
                                && widgets::menu_item_inset(ui, &palette, bubble_label.as_ref())
                            {
                                app.actions.push(Action::Bubble(chat.id.clone()));
                            }
                            if pane != Pane::Solo
                                && widgets::menu_item_inset(ui, &palette, swap_label.as_ref())
                            {
                                app.actions.push(Action::SwapSplit);
                            }
                            if widgets::menu_item_inset(ui, &palette, close_label.as_ref()) {
                                app.actions.push(Action::CloseChat);
                            }
                            widgets::menu_separator(ui, &palette);
                            if chat.can_leave(&app.our_ids())
                                && widgets::menu_item_danger(
                                    ui,
                                    &palette,
                                    Some(Icon::LogOut),
                                    leave_label.as_ref(),
                                    true,
                                )
                            {
                                app.actions
                                    .push(Action::ShowDialog(Dialog::ConfirmLeaveGroup(
                                        chat.id.clone(),
                                    )));
                            }
                            // Clearing reaches the phone, so it waits for a
                            // connection, as deleting does in the chat list.
                            if widgets::menu_item_danger(
                                ui,
                                &palette,
                                Some(Icon::Eraser),
                                clear_label.as_ref(),
                                app.is_connected(),
                            ) {
                                app.actions
                                    .push(Action::ShowDialog(Dialog::ConfirmClearChat(
                                        chat.id.clone(),
                                    )));
                            }
                        });
                    // A person's chat calls them and a group's starts a call
                    // in the group; a channel, a broadcast list and the chat
                    // with ourselves have no call button. While this chat has
                    // the call, the button ends it.
                    if call_buttons > 0.0 {
                        let (call_tooltip, call_icon, call_fill, call) = if call_here {
                            (
                                crate::i18n::gettext(app.locale, "Hang up").into_owned(),
                                Icon::PhoneOff,
                                palette.danger,
                                Action::HangupCall,
                            )
                        } else {
                            (
                                crate::i18n::gettext(app.locale, "Voice call").into_owned(),
                                Icon::Phone,
                                palette.secondary,
                                Action::StartCall(chat.id.clone()),
                            )
                        };
                        // On a vibrant window each sits on its own glass, as
                        // Search and More do.
                        if palette.vibrant() {
                            ui.add_space(MORE_GAP);
                        }
                        let call_glass = ui.painter().add(egui::Shape::Noop);
                        let call_button = theme::icon_button(
                            ui,
                            call_icon,
                            18.0,
                            call_fill,
                            palette.text,
                            &call_tooltip,
                        );
                        if palette.vibrant() {
                            ui.painter()
                                .set(call_glass, glass_button(&palette, call_button.rect));
                        }
                        if call_button.clicked() {
                            app.actions.push(call);
                        }
                        if !call_here {
                            let tip = crate::i18n::gettext(app.locale, "Video call");
                            if palette.vibrant() {
                                ui.add_space(GROUP_GAP);
                            }
                            let video_glass = ui.painter().add(egui::Shape::Noop);
                            let video = theme::icon_button(
                                ui,
                                Icon::Video,
                                18.0,
                                palette.secondary,
                                palette.text,
                                &tip,
                            );
                            if palette.vibrant() {
                                ui.painter()
                                    .set(video_glass, glass_button(&palette, video.rect));
                            }
                            if video.clicked() {
                                app.actions.push(Action::StartVideoCall(chat.id.clone()));
                            }
                        }
                    }
                    let searching = app.chat_search_open;
                    let tip = format!(
                        "{} ({})",
                        crate::i18n::gettext(app.locale, "Search messages"),
                        super::keys::label("Ctrl+F")
                    );
                    if palette.vibrant() {
                        ui.add_space(if call_buttons > 0.0 {
                            GROUP_GAP
                        } else {
                            MORE_GAP
                        });
                    }
                    let search_glass = ui.painter().add(egui::Shape::Noop);
                    let search = theme::icon_button(
                        ui,
                        Icon::Search,
                        18.0,
                        if searching {
                            palette.accent
                        } else {
                            palette.secondary
                        },
                        palette.text,
                        &tip,
                    )
                    .tab_stop(Stop::ChatSearch);
                    if palette.vibrant() {
                        ui.painter()
                            .set(search_glass, glass_button(&palette, search.rect));
                    }
                    if search.clicked() {
                        app.actions.push(if searching {
                            Action::CloseChatSearch
                        } else {
                            Action::OpenChatSearch
                        });
                    }
                    // A narrow window shows the list or the chat, not both;
                    // this is the way back to the list.
                    if narrow {
                        let mut left;
                        let ui = if back_left {
                            let place = Rect::from_min_size(
                                pos2(start, ui.max_rect().top()),
                                vec2(BUTTON_GLASS, HEADER_ROW),
                            );
                            left = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(place)
                                    .layout(Layout::left_to_right(Align::Center)),
                            );
                            &mut left
                        } else {
                            if palette.vibrant() {
                                ui.add_space(BUTTON_GAP);
                            }
                            &mut *ui
                        };
                        let back_glass = ui.painter().add(egui::Shape::Noop);
                        // On the Calls tab the list underneath is the call
                        // history.
                        let back_label = if app.page == crate::model::Page::Calls {
                            crate::i18n::gettext(app.locale, "Back to the calls").into_owned()
                        } else {
                            "Back to chats".to_owned()
                        };
                        let back = theme::icon_button(
                            ui,
                            if back_left {
                                Icon::ChevronLeft
                            } else {
                                Icon::ArrowLeft
                            },
                            18.0,
                            palette.secondary,
                            palette.text,
                            &back_label,
                        )
                        .tab_stop(Stop::Back);
                        if palette.vibrant() {
                            ui.painter()
                                .set(back_glass, glass_button(&palette, back.rect));
                        }
                        ui.ctx()
                            .data_mut(|data| data.insert_temp(back_button_id(), back.rect));
                        if back.clicked() {
                            app.actions.push(Action::CloseChat);
                        }
                    }
                });
            });
            ui.ctx()
                .data_mut(|data| data.insert_temp(header_row_id(), row.response.rect));
        })
        .response
        .rect
}

/// Where a narrow window's Back was laid out, for interaction tests.
pub(crate) fn back_button_id() -> egui::Id {
    egui::Id::new("conversation-back")
}

/// Where the conversation header's row was laid out, for layout tests.
pub(crate) fn header_row_id() -> egui::Id {
    egui::Id::new("conversation-header-row")
}

/// Chat-header subtitle.
fn subtitle(app: &App, chat: &Chat) -> (String, Color32) {
    let palette = app.palette;
    let typing = app.typing_in(&chat.id);
    if !typing.is_empty() {
        let text = if chat.is_group() {
            let names: Vec<&str> = typing.iter().map(|(_, name)| name.as_str()).collect();
            match names.as_slice() {
                [] => String::new(),
                [one] => format!("{one} is typing…"),
                [rest @ .., last] => format!("{} and {last} are typing…", rest.join(", ")),
            }
        } else {
            "typing…".to_owned()
        };
        return (text, palette.accent);
    }
    if chat.is_group() {
        let names = app.participant_names(chat);
        return (
            if names.is_empty() {
                "Group".to_owned()
            } else {
                names
            },
            palette.secondary,
        );
    }
    if let Some(presence) = app.presence.get(&chat.id) {
        if presence.online {
            return ("online".to_owned(), palette.accent);
        }
        if let Some(seen) = presence.last_seen {
            return (crate::util::last_seen(app.locale, seen), palette.secondary);
        }
    }
    match chat.phone() {
        Some(phone) if !app.is_saved_contact(&chat.id) => {
            (crate::util::phone(phone), palette.secondary)
        }
        _ => (String::new(), palette.secondary),
    }
}

/// Byte position of a freshly typed standalone trigger immediately before
/// the text cursor. Colons inside times and URLs, and `@` inside addresses,
/// remain ordinary text.
fn standalone_trigger(text: &str, cursor: usize, trigger: char) -> Option<usize> {
    let cursor = text
        .char_indices()
        .nth(cursor)
        .map_or(text.len(), |(at, _)| at);
    let (at, found) = text[..cursor].char_indices().next_back()?;
    if found != trigger {
        return None;
    }
    (at == 0
        || text[..at]
            .chars()
            .next_back()
            .is_some_and(|character| !character.is_alphanumeric()))
    .then_some(at)
}

/// Active mention query from its `@` through the current text cursor.
fn active_mention(text: &str, start: Option<usize>, cursor: usize) -> Option<(usize, &str)> {
    let start = start?;
    let end = text
        .char_indices()
        .nth(cursor)
        .map_or(text.len(), |(at, _)| at);
    let query = text.get(start.checked_add(1)?..end)?;
    (!query.contains(['@', '\n'])).then_some((end, query))
}

/// How the composer draws a picked mention: bold, in the colour the sent
/// message gives it.
fn mention_format(palette: &Palette) -> egui::TextFormat {
    egui::TextFormat::simple(theme::bold(BODY_SIZE), palette.accent)
}

/// Where a mention starts when `typed` was just typed before `cursor`.
///
/// `@` follows the emoji trigger's rule. Another trigger (`/`, `+`, `#`,
/// `&`) also turns up in links, sums and tags, so it starts a mention only at
/// the start of the text or after a space.
fn mention_trigger_at(text: &str, cursor: usize, typed: char) -> Option<usize> {
    let at = standalone_trigger(text, cursor, typed)?;
    (typed == '@'
        || text[..at]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace))
    .then_some(at)
}

/// Active emoji query from its `:` through the current text cursor. Spaces
/// and punctuation end autocomplete without changing what the user typed.
fn active_emoji(text: &str, start: Option<usize>, cursor: usize) -> Option<(usize, &str)> {
    let start = start?;
    let after = start.checked_add(1)?;
    if text.get(start..after) != Some(":") {
        return None;
    }
    let end = text
        .char_indices()
        .nth(cursor)
        .map_or(text.len(), |(at, _)| at);
    let query = text.get(after..end)?;
    query
        .chars()
        .all(|character| character.is_alphanumeric() || matches!(character, '_' | '-' | '+'))
        .then_some((end, query))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EmojiSuggestion {
    pub(crate) emoji: &'static str,
    pub(crate) shortcode: String,
    pub(crate) name: &'static str,
}

fn emoji_match_score(emoji: &emojis::Emoji, query: &str) -> Option<u8> {
    let name = emoji.name();
    let shortcodes = emoji.shortcodes();
    if shortcodes.clone().any(|code| code == query) {
        Some(0)
    } else if shortcodes.clone().any(|code| code.starts_with(query)) {
        Some(1)
    } else if name == query {
        Some(2)
    } else if name.starts_with(query)
        || name
            .split([' ', '-', '_'])
            .any(|word| word.starts_with(query))
    {
        Some(3)
    } else if shortcodes.clone().any(|code| code.contains(query)) {
        Some(4)
    } else if name.contains(query) {
        Some(5)
    } else {
        None
    }
}

fn emoji_suggestion(emoji: &'static emojis::Emoji) -> EmojiSuggestion {
    let shortcode = emoji
        .shortcode()
        .map_or_else(|| emoji.name().replace([' ', '-'], "_"), str::to_owned);
    EmojiSuggestion {
        emoji: emoji.as_str(),
        shortcode: format!(":{shortcode}:"),
        name: emoji.name(),
    }
}

/// Completions for `:query`. `emojis::iter` yields each emoji once, and a
/// skin-tone-capable one such as 👍 reports `Some(SkinTone::Default)`.
pub(crate) fn emoji_candidates(app: &App, query: &str) -> Vec<EmojiSuggestion> {
    const LIMIT: usize = 6;
    let query = query.to_lowercase();
    let mut seen = HashSet::new();
    if query.is_empty() {
        let recent = app
            .settings
            .recent_emoji
            .iter()
            .filter_map(|emoji| crate::emoji::lookup(emoji))
            .chain(crate::emoji::catalogue())
            .filter(|emoji| seen.insert(emoji.as_str()))
            .take(LIMIT)
            .map(emoji_suggestion)
            .collect();
        return recent;
    }

    let mut found: Vec<_> = crate::emoji::catalogue()
        .enumerate()
        .filter_map(|(order, emoji)| {
            emoji_match_score(emoji, &query).map(|score| (score, order, emoji))
        })
        .collect();
    found.sort_by_key(|(score, order, _)| (*score, *order));
    found
        .into_iter()
        .filter(|(_, _, emoji)| seen.insert(emoji.as_str()))
        .take(LIMIT)
        .map(|(_, _, emoji)| emoji_suggestion(emoji))
        .collect()
}

pub(crate) fn take_plain_key(ui: &mut egui::Ui, key: Key) -> bool {
    ui.input_mut(|input| {
        let mut taken = false;
        input.events.retain(|event| {
            if taken {
                return true;
            }
            let matches = matches!(
                event,
                egui::Event::Key {
                    key: found,
                    pressed: true,
                    modifiers,
                    ..
                } if *found == key && *modifiers == Modifiers::NONE
            );
            taken |= matches;
            !matches
        });
        taken
    })
}

/// Slack-style emoji suggestions above the composer. The composer keeps
/// focus, so ordinary typing continues refining the query.
fn emoji_suggestions(app: &mut App, ui: &mut egui::Ui, field: egui::Id) {
    let cursor = egui::TextEdit::load_state(ui.ctx(), field)
        .and_then(|state| state.cursor.char_range())
        .map(|range| range.primary.index.0)
        .unwrap_or_else(|| app.composer.chars().count());
    let Some((end, query)) = active_emoji(&app.composer, app.emoji_start, cursor) else {
        app.emoji_start = None;
        return;
    };
    let start = app.emoji_start.expect("checked above");
    let candidates = emoji_candidates(app, query);
    if candidates.is_empty() {
        return;
    }

    let down = take_plain_key(ui, Key::ArrowDown);
    let up = take_plain_key(ui, Key::ArrowUp);
    if down {
        app.emoji_selected = (app.emoji_selected + 1) % candidates.len();
    }
    if up {
        app.emoji_selected = (app.emoji_selected + candidates.len() - 1) % candidates.len();
    }
    app.emoji_selected = app.emoji_selected.min(candidates.len() - 1);
    let submit = take_plain_key(ui, Key::Enter) || take_plain_key(ui, Key::Tab);
    let mut picked = submit.then(|| candidates[app.emoji_selected].clone());
    let palette = app.palette;

    let list = suggestion_frame(&palette).show(ui, |ui| {
        let row_height = 36.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        for (index, candidate) in candidates.iter().enumerate() {
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), row_height), Sense::click());
            if index == app.emoji_selected {
                ui.painter().rect_filled(
                    rect,
                    SUGGESTION_ROW_RADIUS,
                    palette.accent.gamma_multiply(0.18),
                );
                ui.painter().rect_stroke(
                    rect,
                    SUGGESTION_ROW_RADIUS,
                    Stroke::new(1.0, palette.accent),
                    egui::StrokeKind::Inside,
                );
            } else if response.hovered() {
                ui.painter()
                    .rect_filled(rect, SUGGESTION_ROW_RADIUS, palette.surface_hover);
            }

            let emoji = widgets::line(
                ui,
                candidate.emoji,
                // An emoji glyph, sized to its tile rather than the type scale.
                theme::regular(22.0),
                palette.text,
                30.0,
                1,
            );
            emoji.paint(
                ui,
                pos2(rect.left() + 6.0, rect.center().y - emoji.size().y / 2.0),
                palette.text,
            );
            let shortcode = widgets::line(
                ui,
                &candidate.shortcode,
                theme::medium(theme::TEXT_CONTROL),
                palette.text,
                (rect.width() * 0.4).max(100.0),
                1,
            );
            let text_x = rect.left() + 42.0;
            shortcode.paint(
                ui,
                pos2(text_x, rect.center().y - shortcode.size().y / 2.0),
                palette.text,
            );
            let name_x = text_x + shortcode.size().x + 12.0;
            let name = widgets::line(
                ui,
                candidate.name,
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
                (rect.right() - name_x - 8.0).max(0.0),
                1,
            );
            name.paint(
                ui,
                pos2(name_x, rect.center().y - name.size().y / 2.0),
                palette.secondary,
            );
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                app.emoji_selected = index;
                picked = Some(candidate.clone());
            }
        }
    });
    ui.ctx()
        .data_mut(|data| data.insert_temp(suggestion_list_id(), list.response.rect));
    strip_gap(ui);
    if let Some(candidate) = picked {
        app.actions.push(Action::InsertEmojiCompletion {
            emoji: candidate.emoji.to_owned(),
            start,
            end,
        });
    }
}

/// Group-member suggestions above the composer.
fn mention_picker(
    app: &mut App,
    ui: &mut egui::Ui,
    chat: &Chat,
    field: egui::Id,
) -> Vec<(String, String)> {
    let cursor = egui::TextEdit::load_state(ui.ctx(), field)
        .and_then(|state| state.cursor.char_range())
        .map(|range| range.primary.index.0)
        .unwrap_or_else(|| app.composer.chars().count());
    let Some((end, query)) = active_mention(&app.composer, app.mention_start, cursor) else {
        app.mention_start = None;
        return Vec::new();
    };
    let start = app.mention_start.expect("checked above");
    let candidates = app.mention_candidates(chat, query);
    if candidates.is_empty() {
        return candidates;
    }
    let down = take_plain_key(ui, Key::ArrowDown);
    let up = take_plain_key(ui, Key::ArrowUp);
    if down {
        app.mention_selected = (app.mention_selected + 1) % candidates.len();
    }
    if up {
        app.mention_selected = (app.mention_selected + candidates.len() - 1) % candidates.len();
    }
    app.mention_selected = app.mention_selected.min(candidates.len() - 1);
    let submit = take_plain_key(ui, Key::Enter) || take_plain_key(ui, Key::Tab);
    let mut picked = submit.then(|| candidates[app.mention_selected].clone());
    let palette = app.palette;
    let everyone_alias = crate::mentions::everyone_alias(app.locale);

    let list = suggestion_frame(&palette).show(ui, |ui| {
        let row_height = 38.0;
        egui::ScrollArea::vertical()
            .id_salt("mention-members")
            .max_height(row_height * candidates.len().min(5) as f32)
            .auto_shrink([false, true])
            .show_rows(ui, row_height, candidates.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for index in range {
                    let (id, label) = &candidates[index];
                    let (rect, response) = ui.allocate_exact_size(
                        vec2(ui.available_width(), row_height),
                        Sense::click(),
                    );
                    if index == app.mention_selected || response.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            SUGGESTION_ROW_RADIUS,
                            palette.surface_hover,
                        );
                    }
                    let avatar = Rect::from_center_size(
                        pos2(rect.left() + 19.0, rect.center().y),
                        Vec2::splat(28.0),
                    );
                    let everyone = id == crate::mentions::ALL_ID;
                    if everyone {
                        let hue = crate::util::hue(id);
                        ui.painter().circle_filled(
                            avatar.center(),
                            avatar.width() / 2.0,
                            palette.avatar(hue),
                        );
                        theme::paint_icon(
                            ui,
                            Icon::Users,
                            avatar,
                            avatar.width() * 0.5,
                            palette.avatar_glyph(hue),
                        );
                    } else {
                        let picture = app.avatar(id);
                        widgets::paint_avatar(
                            ui,
                            &palette,
                            avatar,
                            label.trim_start_matches('~'),
                            id,
                            picture.as_deref(),
                        );
                    }
                    let detail = if everyone
                        && !everyone_alias.eq_ignore_ascii_case(crate::mentions::ALL_USER)
                    {
                        everyone_alias.clone()
                    } else {
                        crate::model::phone_of(id)
                            .map(crate::util::phone)
                            .unwrap_or_default()
                    };
                    let detail = widgets::line(
                        ui,
                        &detail,
                        theme::regular(theme::TEXT_CAPTION),
                        palette.secondary,
                        (rect.width() * 0.36).min(150.0),
                        1,
                    );
                    let name = widgets::line(
                        ui,
                        label,
                        theme::medium(theme::TEXT_BODY),
                        palette.text,
                        rect.width() - detail.size().x - 62.0,
                        1,
                    );
                    name.paint(
                        ui,
                        pos2(rect.left() + 40.0, rect.center().y - name.size().y / 2.0),
                        palette.text,
                    );
                    detail.paint(
                        ui,
                        pos2(
                            rect.right() - detail.size().x - 8.0,
                            rect.center().y - detail.size().y / 2.0,
                        ),
                        palette.secondary,
                    );
                    if response.hovered() {
                        app.mention_selected = index;
                    }
                    if (down || up) && index == app.mention_selected {
                        response.scroll_to_me(Some(Align::Center));
                    }
                    if response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        picked = Some((id.clone(), label.clone()));
                    }
                }
            });
    });
    ui.ctx()
        .data_mut(|data| data.insert_temp(suggestion_list_id(), list.response.rect));
    strip_gap(ui);
    if let Some((id, name)) = picked {
        app.actions.push(Action::InsertMention {
            id,
            name,
            start,
            end,
        });
    }
    candidates
}

/// Draws the composer and queues sends with the originating account and selected mentions.
fn composer(app: &mut App, ui: &mut egui::Ui, chat: &Chat) {
    let palette = app.palette;
    // The selection bar and the composer trade places: the one leaving
    // fades where it was from a copy of its last pass, while the one
    // coming fades in, the bar rising into place on a spring.
    let calm = selection_calm(ui.ctx(), app.window_focused);
    let motion = selection_motion(
        ui.ctx(),
        &chat.id,
        app.selection
            .as_ref()
            .filter(|(selected_chat, _)| *selected_chat == chat.id)
            .map(|(_, ids)| ids.as_slice()),
        calm,
    );
    // Where the composer's own shapes start, once the leaving bar is painted.
    let mut composer_from: Option<(egui::LayerId, egui::layers::ShapeIdx)> = None;
    let shown = egui::Panel::bottom("composer")
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(Color32::TRANSPARENT)
                .inner_margin(Margin {
                    left: COMPOSER_MARGIN,
                    right: COMPOSER_MARGIN,
                    top: 12,
                    bottom: COMPOSER_MARGIN,
                }),
        )
        .show(ui, |ui| {
            let layer = ui.layer_id();
            if let Some((selected_chat, selected)) = app.selection.clone()
                && selected_chat == chat.id
            {
                paint_kept_bar(ui.ctx(), layer, &chat.id, false, 1.0 - motion.opacity, 0.0);
                let start = super::swipe::mark(ui);
                selection_bar(app, ui, &chat.id, &selected);
                if !calm {
                    keep_bar(ui.ctx(), layer, &chat.id, true, start);
                }
                settle_bar(
                    ui.ctx(),
                    layer,
                    start,
                    motion.opacity,
                    SELECT_BAR_RISE * (1.0 - motion.slide),
                );
                return;
            }
            paint_kept_bar(
                ui.ctx(),
                layer,
                &chat.id,
                true,
                motion.opacity,
                SELECT_BAR_RISE * (1.0 - motion.slide),
            );
            composer_from = Some((layer, super::swipe::mark(ui)));
            // When an admin opens or closes the group to everyone, the
            // composer and the read-only note fade in as they swap.
            let open = theme::animate(
                ui.ctx(),
                egui::Id::new(("composer-open", chat.id.as_str())),
                chat.can_send(),
                theme::MOTION_PANEL,
            );
            ui.multiply_opacity(if chat.can_send() { open } else { 1.0 - open });
            if chat.can_send() && app.blocklist.contains(&chat.id) {
                ui.vertical_centered(|ui| {
                    ui.add_space(6.0);
                    theme::text(
                        ui,
                        crate::i18n::gettext(app.locale, "You blocked this contact").as_ref(),
                        theme::regular(13.5),
                        palette.secondary,
                    );
                    ui.add_space(4.0);
                    if ui
                        .add_enabled_ui(app.is_connected() && app.blocklist.editable(), |ui| {
                            theme::pill_button(
                                ui,
                                &palette,
                                &crate::i18n::gettext(app.locale, "Unblock"),
                                false,
                            )
                        })
                        .inner
                        .clicked()
                    {
                        app.actions.push(Action::ShowDialog(Dialog::ConfirmBlock {
                            chat: chat.id.clone(),
                            blocked: false,
                            from_list: false,
                        }));
                    }
                });
                return;
            }
            if !chat.can_send() {
                if chat.kind == crate::model::ChatKind::Broadcast {
                    // A channel we left says so; the rest are only read-only.
                    ui.vertical_centered(|ui| {
                        theme::text(
                            ui,
                            if chat.left {
                                crate::i18n::gettext(app.locale, "You left this channel")
                            } else {
                                crate::i18n::gettext(
                                    app.locale,
                                    "Channels are read-only in Zeus",
                                )
                            }
                            .as_ref(),
                            theme::regular(theme::TEXT_BODY),
                            palette.secondary,
                        );
                    });
                    return;
                }
                ui.vertical_centered(|ui| {
                    ui.add_space(crate::theme::SPACE_S);
                    // A group we left says so instead of blaming the admins:
                    // either we left it here, or the phone says we are no
                    // longer a member.
                    let ours = app.our_ids();
                    let left = chat.left
                        || (!ours.is_empty()
                            && !chat.participants.is_empty()
                            && !chat.lists_any(&ours));
                    if left {
                        theme::text(
                            ui,
                            crate::i18n::gettext(app.locale, "You left this group"),
                            theme::regular(theme::TEXT_BODY),
                            palette.secondary,
                        );
                    } else {
                        ui.horizontal(|ui| {
                            let width = 230.0;
                            ui.add_space((ui.available_width() - width).max(0.0) / 2.0);
                            theme::text(ui, "Only", theme::regular(theme::TEXT_BODY), palette.secondary);
                            theme::text(ui, "admins", theme::semibold(theme::TEXT_BODY), palette.accent);
                            theme::text(
                                ui,
                                "can send messages",
                                theme::regular(theme::TEXT_BODY),
                                palette.secondary,
                            );
                        });
                    }
                    ui.add_space(crate::theme::SPACE_S);
                });
                return;
            }
            // A refused voice message waits in its own chat only.
            let unsent_voice = app
                .unsent_voice
                .as_ref()
                .filter(|(unsent, _)| *unsent == chat.id && app.editing.is_none())
                .map(|(_, samples)| unsent_seconds(samples.len()));
            reveal_strip(
                ui,
                calm,
                egui::Id::new("unsent-voice-reveal"),
                &chat.id,
                unsent_voice.as_ref(),
                false,
                |strip, seconds| unsent_voice_strip(app, strip, *seconds),
            );
            // Editing and replying trade places: one strip sinks as the
            // other rises.
            let editing = app.editing.is_some();
            reveal_strip(
                ui,
                calm,
                egui::Id::new("edit-reveal"),
                &chat.id,
                editing.then_some(&()),
                false,
                |strip, _| edit_strip(app, strip),
            );
            {
                let card = match app.reply_to.clone().filter(|_| !editing) {
                    Some(reply_id) => match app.reply_preview(&reply_id, &chat.id) {
                        Some(quoted) => Some(ReplyCard::of(app, quoted)),
                        // Losing the source page must never silently turn a
                        // private reply into an unquoted send. The worker
                        // resolves the original from the archive on Send.
                        None if reply_id.chat.is_some() => Some(ReplyCard::Unavailable),
                        None => {
                            app.reply_to = None;
                            None
                        }
                    },
                    None => None,
                };
                // Drawn while no reply is open too, so the strip it shows
                // next opens from nothing and one just closed can leave.
                reply_strip(app, ui, &chat.id, card);
            }
            // Nearest the pill, under a reply. A caption goes without one.
            link_preview_strip(app, ui, &chat.id, calm);
            app.prepare_composer_undo(ui.ctx());
            let id = egui::Id::new("composer-text");
            let has_focus = ui.memory(|memory| memory.has_focus(id));
            let enter_sends = app.settings.enter_sends;
            let trigger = app.settings.mention_trigger;
            let (typed_colon, typed_mention) = ui.input(|input| {
                let typed = |needle: &str| {
                    input
                        .events
                        .iter()
                        .any(|event| matches!(event, egui::Event::Text(text) if text == needle))
                };
                let mention = input.events.iter().find_map(|event| match event {
                    egui::Event::Text(text) => {
                        let mut chars = text.chars();
                        let first = chars.next()?;
                        (chars.next().is_none() && trigger.starts_mention(first)).then_some(first)
                    }
                    _ => None,
                });
                // A picked mention closes the list. Deleting its label back
                // to a standalone @ should offer the members again.
                let backspace = input.events.iter().any(|event| {
                    matches!(event, egui::Event::Key { key: Key::Backspace, pressed: true, .. })
                });
                (
                    has_focus && typed(":"),
                    mention.or(backspace.then_some('@')).filter(|_| has_focus),
                )
            });
            forget_pending_posters(ui.ctx(), app);
            attachment_strip(app, ui, &chat.id, calm);
            if app.recording.is_some() {
                composer_glass(ui, &palette, |ui| recording_strip(app, ui));
                return;
            }
            emoji_suggestions(app, ui, id);
            let shown_mentions = mention_picker(app, ui, chat, id);
            // `consume_key(NONE, Enter)` also matches Shift+Enter. Check the
            // event modifiers directly. An active suggestion list consumes
            // plain Enter first when it has a selection.
            let send_key = has_focus
                && ui.input_mut(|input| {
                    let mut sent = false;
                    input.events.retain(|event| {
                        if sent {
                            return true;
                        }
                        let is_send = matches!(
                            event,
                            egui::Event::Key {
                                key: Key::Enter,
                                pressed: true,
                                modifiers,
                                ..
                            } if !modifiers.shift && !modifiers.alt
                                && (if enter_sends { !modifiers.command && !modifiers.ctrl } else { modifiers.command })
                        );
                        sent |= is_send;
                        !is_send
                    });
                    sent
                });
            let mut send_click = false;
            let line_height = ui
                .painter()
                .layout_no_wrap("x".to_owned(), theme::regular(BODY_SIZE), palette.text)
                .size()
                .y;
            // Every control sits in a band as tall as a one-line field at the
            // bottom of the row, centred on it. The field grows to six lines
            // above that band, so the buttons stay beside its last line.
            // A one-line field, like the composer before the rounded field:
            // the text line with padding, the send button as tall as that.
            let line = (line_height + COMPOSER_PADDING)
                .round()
                .max(COMPOSER_CONTROL);
            let view_once = app.editing.is_none()
                && (app.pending_supports_view_once() || app.pending_view_once);
            // The view-once toggle grows into the row as a single photo is
            // staged and shrinks away once it is not, so the field narrows
            // and widens smoothly beside it.
            let view_once_shown = theme::animate(
                ui.ctx(),
                egui::Id::new(("view-once-shown", chat.id.as_str())),
                view_once,
                theme::MOTION_QUICK,
            );
            let view_once_width =
                (COMPOSER_CONTROL + ui.spacing().item_spacing.x) * view_once_shown;
            let field_margin = ((line - line_height) / 2.0).round().max(0.0);
            // The text edit is at least one unrounded font row tall, a
            // fraction above the galley's rounded line. Measured in those rows,
            // the scroll area shows its bar only past six lines.
            let min_text_height =
                ui.fonts_mut(|fonts| fonts.row_height(&theme::regular(BODY_SIZE))).max(line_height);
            // Measure this frame's draft at the text column's width, so the
            // field and the panel holding it grow on the keystroke that wraps
            // a line rather than a frame later, which made them jump.
            let wrap_id = id.with("wrap");
            let text_height = ui
                .ctx()
                .data(|data| data.get_temp::<f32>(wrap_id))
                .map(|wrap| {
                    let format =
                        egui::TextFormat::simple(theme::regular(BODY_SIZE), palette.text);
                    let mark = mention_format(&palette);
                    crate::bidi::layout_editor_marked(
                        ui,
                        &app.composer,
                        &format,
                        wrap,
                        true,
                        &app.composer_mention_ranges(),
                        &mark,
                    )
                    .0
                        .size()
                        .y
                })
                .or_else(|| ui.ctx().read_response(id).map(|previous| previous.rect.height()))
                .unwrap_or(line_height)
                .clamp(min_text_height, min_text_height * 6.0);
            // The field eases to its new height as lines wrap or go, as the
            // strips over it do, and the messages follow it. Emptied (sent or
            // cleared) it is one line again at once.
            let field_height_id = id.with(("eased-height", chat.id.as_str()));
            if calm || app.composer.is_empty() {
                crate::motion::forget(ui.ctx(), field_height_id);
            }
            let shown_height = crate::motion::spring_to(
                ui.ctx(),
                field_height_id,
                text_height,
                crate::motion::Spring::settling_in(f64::from(theme::MOTION_QUICK)),
            );
            let row_height = (shown_height + 2.0 * field_margin).max(line);
            let ready = !app.composer.trim().is_empty()
                || !app.pending.is_empty()
                || (unsent_voice.is_some() && app.editing.is_none());
            let outer = line;
            let send_reserve = outer + COMPOSER_OUTER_GAP;
            let plus_reserve = if app.editing.is_none() {
                outer + COMPOSER_OUTER_GAP
            } else {
                0.0
            };
            // The pill's inset and edge: the row is as tall as the pill, and
            // the circles beside it centre on its last-line band, which sits
            // this far above the pill's foot.
            let pill_margin = composer_pill(&palette).total_margin();
            let band = line + 2.0 * pill_margin.bottom;
            let pill_w = (ui.available_width() - send_reserve - plus_reserve - pill_margin.sum().x)
                .max(0.0);
            let pill = ui
                .allocate_ui_with_layout(
                    vec2(ui.available_width(), row_height + pill_margin.sum().y),
                    Layout::left_to_right(Align::Max),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = COMPOSER_OUTER_GAP;
                        if app.editing.is_none() {
                            let plus_icon = if app.composer_tools_open {
                                palette.accent
                            } else {
                                palette.secondary
                            };
                            // Over a vibrant conversation the button is the
                            // same frosted glass as the field beside it, so
                            // the wallpaper doesn't show through one and not
                            // the other.
                            let (plus_fill, plus_hover) = if palette.vibrant() {
                                (
                                    palette.menu_glass(),
                                    palette.frosted(theme::blend(
                                        palette.overlay,
                                        palette.text,
                                        0.08,
                                    )),
                                )
                            } else {
                                (palette.surface, palette.surface_hover)
                            };
                            let plus_glass = ui.painter().add(egui::Shape::Noop);
                            let tools = last_line(ui, band, |ui| {
                                theme::circle_button(
                                    ui,
                                    Icon::Plus,
                                    outer,
                                    plus_fill,
                                    plus_hover,
                                    plus_icon,
                                    &crate::i18n::gettext(app.locale, "Attach"),
                                )
                            })
                            .tab_stop(Stop::Attach);
                            if palette.vibrant() {
                                ui.painter().set(
                                    plus_glass,
                                    crate::ui::glass::sheet_rounded(tools.rect, outer / 2.0),
                                );
                                ui.painter().circle_stroke(
                                    tools.rect.center(),
                                    outer / 2.0 - theme::OUTLINE_STROKE / 2.0,
                                    Stroke::new(
                                        theme::OUTLINE_STROKE,
                                        palette.text.gamma_multiply(0.16),
                                    ),
                                );
                            }
                            composer_tools_menu(app, chat, &tools);
                        }
                        let pill = composer_glass(ui, &palette, |ui| {
                            ui.set_min_width(pill_w);
                            ui.set_width(pill_w);
                            ui.allocate_ui_with_layout(
                                vec2(pill_w, row_height),
                                Layout::left_to_right(Align::Max),
                                |ui| {
                if app.editing.is_none() {
                    // The button shows the picker's tab used last.
                    let (mode_icon, mode_label) = match app.settings.picker_mode {
                        PickerTab::Emoji => (Icon::Smile, "Emoji, GIFs, and stickers"),
                        PickerTab::Gifs => (Icon::Gif, "GIFs, emoji, and stickers"),
                        PickerTab::Stickers => (Icon::Sticker, "Stickers, emoji, and GIFs"),
                    };
                    // As far from the field's rounded edge as from the text,
                    // so the button sits evenly between the two.
                    ui.add_space((COMPOSER_TEXT_GAP - pill_margin.left).max(0.0));
                    // The icon fades in when the mode changes.
                    let mode_fade = theme::appear(
                        ui.ctx(),
                        egui::Id::new(("picker-mode", app.settings.picker_mode as u8)),
                        theme::MOTION_QUICK,
                    );
                    let smile = last_line(ui, line, |ui| ui.scope(|ui| {
                        ui.multiply_opacity(mode_fade);
                        theme::icon_button(
                        ui,
                        mode_icon,
                        22.0,
                        if app.picker.is_some() {
                            palette.accent
                        } else {
                            palette.secondary
                        },
                        palette.text,
                        mode_label,
                    )}).inner).tab_stop(Stop::Emoji);
                    app.picker_anchor = Some(smile.rect);
                    if smile.clicked() {
                        if app.composer_tools_open {
                            app.actions.push(Action::SetComposerTools(false));
                        }
                        app.actions.push(Action::TogglePicker(app.settings.picker_mode));
                    }
                    ui.add_space(COMPOSER_TEXT_GAP - ui.spacing().item_spacing.x - 8.0);
                }
                // The send circle sits outside the pill: only view-once may
                // follow the text inside it.
                let field_width = (ui.available_width()
                    - view_once_width
                    - ui.spacing().item_spacing.x)
                .max(0.0);
                // The ink is centred on the controls, not the line box: the
                // span from a capital's top to a descender's bottom sits as far
                // from the field's top as from its bottom. Inter's box leaves
                // more room above the capitals than below the descenders, and
                // at fractional scales the glyphs round to the pixel grid off
                // centre in it. Measured at this scale, snapped to a pixel.
                let ink_middle = ink_middle(ui, line_height);
                let top = fastframe_text::snap_to_pixels(
                    row_height - line / 2.0 - (shown_height - line_height) - ink_middle,
                    ui.ctx().pixels_per_point(),
                )
                .max(0.0);
                let bottom = (row_height - shown_height - top).max(0.0);
                Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(Margin {
                        left: 8,
                        right: 8,
                        top: 0,
                        bottom: 0,
                    })
                    .show(ui, |ui| {
                        ui.set_width((field_width - 16.0).max(0.0));
                        ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add_space(top);
                        // egui's default scroll-area fade paints a 20 pt dark
                        // gradient over the top line whenever the field scrolls
                        // or eases its height while typing.
                        ui.spacing_mut().scroll.fade.strength = 0.0;
                        // Grow from one to six lines, then scroll. The height
                        // is this frame's draft, measured above, rather than
                        // the scroll area's memory of the last frame.
                        egui::ScrollArea::vertical()
                            .id_salt("composer-scroll")
                            .max_height(shown_height)
                            .min_scrolled_height(shown_height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                // Keep emoji in the buffer so character offsets match, then
                                // paint their color bitmaps over the transparent glyphs.
                                let mut clusters: Vec<(usize, usize, String)> = Vec::new();
                                let format = egui::TextFormat::simple(
                                    theme::regular(BODY_SIZE),
                                    palette.text,
                                );
                                let composer_rtl = crate::bidi::base_rtl(&app.composer);
                                // The editor lays out both the old text and
                                // the edited text in one pass. Resolve marks
                                // on that exact buffer so picked mentions keep
                                // their formatting as other text is edited.
                                let mentions = app.composer_mentions();
                                let can_mention_everyone = chat.can_mention_everyone();
                                let mark = mention_format(&palette);
                                let mut layouter = |ui: &egui::Ui,
                                                    text: &dyn egui::TextBuffer,
                                                    wrap: f32| {
                                    let marks = App::mention_ranges(
                                        text.as_str(),
                                        &mentions,
                                        can_mention_everyone,
                                    );
                                    let (galley, found) = crate::bidi::layout_editor_marked(
                                        ui,
                                        text.as_str(),
                                        &format,
                                        wrap,
                                        true,
                                        &marks,
                                        &mark,
                                    );
                                    clusters = found;
                                    galley
                                };
                                let wrap = ui.available_width();
                                ui.ctx().data_mut(|data| data.insert_temp(wrap_id, wrap));
                                let range_before = egui::TextEdit::load_state(ui.ctx(), id)
                                    .and_then(|state| state.cursor.char_range());
                                let selection_before =
                                    range_before.filter(|range| !range.is_empty());
                                let mut output = egui::TextEdit::multiline(&mut app.composer)
                                    .id(id)
                                    .frame(Frame::NONE)
                                    .margin(Margin::ZERO)
                                    .hint_text(
                                        egui::RichText::new(if app.pending.is_empty() {
                                            crate::i18n::gettext(app.locale, "Type a message")
                                                .into_owned()
                                        } else {
                                            crate::i18n::gettext(app.locale, "Add a caption")
                                                .into_owned()
                                        })
                                        .color(palette.dim)
                                        .font(theme::regular(BODY_SIZE)),
                                    )
                                    .font(theme::regular(BODY_SIZE))
                                    .text_color(palette.text)
                                    .desired_rows(1)
                                    .desired_width(f32::INFINITY)
                                    .horizontal_align(if composer_rtl {
                                        Align::RIGHT
                                    } else {
                                        Align::LEFT
                                    })
                                    .return_key(if enter_sends {
                                        Some(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                                    } else {
                                        Some(KeyboardShortcut::new(Modifiers::NONE, Key::Enter))
                                    })
                                    .layouter(&mut layouter)
                                    .show(ui);
                                // egui moves the caret on any pointer press, a
                                // secondary click included. Keep the selection the
                                // formatting menu acts on until it closes.
                                let format_menu_id =
                                    egui::Popup::default_response_id(&output.response.response);
                                if (egui::Popup::is_id_open(ui.ctx(), format_menu_id)
                                    || (ui.input(|input| {
                                        input.pointer.button_pressed(egui::PointerButton::Secondary)
                                    }) && output.response.response.contains_pointer()))
                                    && let Some(range) = selection_before
                                {
                                    output.state.cursor.set_char_range(Some(range));
                                    output.cursor_range = Some(range);
                                    egui::TextEdit::store_state(ui.ctx(), id, output.state.clone());
                                }
                                reveal_caret(ui, id, &output, range_before);
                                for (start, length, cluster) in &clusters {
                                    let Some(bounds) = crate::bidi::char_bounds(
                                        &output.galley,
                                        *start,
                                        start + length,
                                    ) else {
                                        continue;
                                    };
                                    // Skip emoji clusters split across rows.
                                    if bounds.height() > line_height * 1.5 {
                                        continue;
                                    }
                                    let rect = bounds.translate(output.galley_pos.to_vec2());
                                    crate::emoji::paint_cluster(ui, cluster, rect);
                                }
                                // Spell check: a wavy line under each misspelled
                                // word, and on a right-click the word it lands on,
                                // for the menu below.
                                let spelling = crate::spelling::Spelling::resolve(app.settings.spelling);
                                let spell_target_id = id.with("spelling-target");
                                // Demo only: where the menu opened on its own shows.
                                let mut demo_menu_at: Option<egui::Pos2> = None;
                                {
                                    let caret = output
                                        .state
                                        .cursor
                                        .char_range()
                                        .filter(|range| range.is_empty())
                                        .map(|range| range.primary.index.0);
                                    let marks = super::spelling::marks(
                                        ui,
                                        id,
                                        spelling,
                                        &app.settings.spelling_words,
                                        &app.composer,
                                        caret,
                                        output.response.response.changed(),
                                    );
                                    super::spelling::paint(
                                        ui,
                                        id,
                                        &palette,
                                        &output.galley,
                                        output.galley_pos,
                                        &marks,
                                    );
                                    // The menu opens as the button comes up, so the word
                                    // is found then too.
                                    if output.response.response.secondary_clicked()
                                        && let Some(pointer) = ui.input(|input| input.pointer.interact_pos())
                                    {
                                        let target = super::spelling::target_at(
                                            ui,
                                            spelling,
                                            &app.settings.spelling_words,
                                            &app.composer,
                                            &output.galley,
                                            output.galley_pos,
                                            pointer,
                                        );
                                        ui.ctx().data_mut(|data| match target {
                                            Some(target) => {
    data.insert_temp(spell_target_id, target);
}
                                            None => {
    data.remove::<super::spelling::Target>(spell_target_id);
}
                                        });
                                    }
                                    if app.demo_spelling_menu
                                        && let Some(word) = marks.first()
                                        && let Some(bounds) = crate::bidi::char_bounds(
                                            &output.galley,
                                            word.chars.start,
                                            word.chars.end,
                                        )
                                    {
                                        let at = bounds.translate(output.galley_pos.to_vec2()).center_top();
                                        let known = ui.ctx().data_mut(|data| {
                                            data.get_temp::<super::spelling::Target>(spell_target_id).is_some()
                                        });
                                        if !known
                                            && let Some(target) = super::spelling::target_at(
                                                ui,
                                                spelling,
                                                &app.settings.spelling_words,
                                                &app.composer,
                                                &output.galley,
                                                output.galley_pos,
                                                at + vec2(0.0, 2.0),
                                            )
                                        {
                                            ui.ctx().data_mut(|data| data.insert_temp(spell_target_id, target));
                                        }
                                        egui::Popup::open_id(
                                            ui.ctx(),
                                            egui::Popup::default_response_id(&output.response.response),
                                        );
                                        demo_menu_at = Some(at);
                                    }
                                }
                                // The row was sized from last frame's text. When a
                                // keystroke wraps or unwraps a line, lay the frame
                                // out again instead of showing the field a frame
                                // late, which made it jump while typing.
                                // egui sizes the box before applying the keystroke,
                                // and text typed into an empty field reaches its
                                // galley a frame later still, so measure the
                                // edited draft itself.
                                let painted = Rect::from_min_size(
                                    output.galley_pos,
                                    output.galley.size(),
                                );
                                let measured = crate::bidi::layout_editor_marked(
                                    ui,
                                    &app.composer,
                                    &format,
                                    wrap,
                                    true,
                                    &app.composer_mention_ranges(),
                                    &mention_format(&palette),
                                )
                                .0
                                .size()
                                .y
                                .clamp(min_text_height, min_text_height * 6.0);
                                ui.ctx().data_mut(|data| {
                                    data.insert_temp(composer_text_id(), painted);
                                });
                                if (measured - text_height).abs() > 0.5 {
                                    ui.ctx().request_discard("composer height changed");
                                }
                                let response = output.response.response.clone().tab_stop(Stop::Composer);
                                ui.ctx().accesskit_node_builder(response.id, |node| node.set_label("Message"));
                                // Bold, Italic, Strikethrough and Monospace for the
                                // selected text, as WhatsApp's own markers.
                                {
                                    use crate::model::ComposerFormat;
                                    let range = output
                                        .state
                                        .cursor
                                        .char_range()
                                        .map(|range| range.as_sorted_char_range());
                                    let selected =
                                        range.as_ref().is_some_and(|range| !range.is_empty());
                                    let labels = [
                                        (ComposerFormat::Bold, crate::i18n::gettext(app.locale, "Bold")),
                                        (ComposerFormat::Italic, crate::i18n::gettext(app.locale, "Italic")),
                                        (ComposerFormat::Strikethrough, crate::i18n::gettext(app.locale, "Strikethrough")),
                                        (ComposerFormat::Monospace, crate::i18n::gettext(app.locale, "Monospace")),
                                    ];
                                    let target: Option<super::spelling::Target> =
                                        ui.ctx().data_mut(|data| data.get_temp(spell_target_id));
                                    let no_suggestions = crate::i18n::gettext(app.locale, "No suggestions");
                                    let add_word = crate::i18n::gettext(app.locale, "Add to dictionary");
                                    let ignore_word = crate::i18n::gettext(app.locale, "Ignore");
                                    let remove_word = crate::i18n::gettext(app.locale, "Remove from dictionary");
                                    let mut names: Vec<&str> =
                                        labels.iter().map(|(_, label)| label.as_ref()).collect();
                                    if let Some(target) = &target {
                                        if target.misspelled {
                                            names.extend(target.suggestions.iter().map(String::as_str));
                                            names.extend([no_suggestions.as_ref(), add_word.as_ref(), ignore_word.as_ref()]);
                                        } else if target.added {
                                            names.push(remove_word.as_ref());
                                        }
                                    }
                                    let menu_width = widgets::menu_width(ui, &names, false);
                                    let mut chosen = None;
                                    let mut spelling_action = None;
                                    let menu_id = egui::Popup::default_response_id(&response);
                                    let menu = egui::Popup::context_menu(&response);
                                    let menu = match demo_menu_at {
                                        Some(at) => menu.at_position(at),
                                        None => menu,
                                    };
                                    menu.width(menu_width)
                                        .frame(widgets::menu_frame(&palette))
                                        .show_frosted(ui.ctx(), |ui| {
                                            if let Some(target) = &target {
                                                let word = &target.word;
                                                if target.misspelled {
                                                    for suggestion in &target.suggestions {
                                                        if widgets::menu_item(ui, &palette, None, suggestion) {
                                                            spelling_action = Some(Action::ReplaceComposerWord {
                                                                start: word.chars.start,
                                                                end: word.chars.end,
                                                                word: word.text.clone(),
                                                                with: suggestion.clone(),
                                                            });
                                                            ui.close();
                                                        }
                                                    }
                                                    if target.suggestions.is_empty() {
                                                        widgets::menu_item_enabled(ui, &palette, None, &no_suggestions, false);
                                                    }
                                                    widgets::menu_separator(ui, &palette);
                                                    if widgets::menu_item(ui, &palette, None, &add_word) {
                                                        spelling_action = Some(Action::SpellingWord(word.text.clone(), true));
                                                        ui.close();
                                                    }
                                                    if widgets::menu_item(ui, &palette, None, &ignore_word) {
                                                        spelling_action = Some(Action::IgnoreSpelling(word.text.clone()));
                                                        ui.close();
                                                    }
                                                    widgets::menu_separator(ui, &palette);
                                                } else if target.added {
                                                    if widgets::menu_item(ui, &palette, None, &remove_word) {
                                                        spelling_action = Some(Action::SpellingWord(word.text.clone(), false));
                                                        ui.close();
                                                    }
                                                    widgets::menu_separator(ui, &palette);
                                                }
                                            }
                                            for (format, label) in &labels {
                                                if widgets::menu_item_enabled(ui, &palette, None, label, selected) {
                                                    chosen = Some(*format);
                                                    ui.close();
                                                }
                                            }
                                        });
                                    if let Some(action) = spelling_action {
                                        app.actions.push(action);
                                    }
                                    if !egui::Popup::is_id_open(ui.ctx(), menu_id) {
                                        ui.ctx().data_mut(|data| data.remove::<super::spelling::Target>(spell_target_id));
                                    }
                                    if let (Some(format), Some(range)) = (chosen, range) {
                                        app.actions.push(Action::FormatComposer {
                                            format,
                                            start: range.start.0,
                                            end: range.end.0,
                                        });
                                    }
                                }
                                if response.changed() {
                                    app.actions.push(Action::Composing {
                                        chat: chat.id.clone(),
                                        composing: true,
                                    });
                                    let cursor = output
                                        .cursor_range
                                        .map(|range| range.primary.index.0)
                                        .unwrap_or_else(|| app.composer.chars().count());
                                    if typed_colon
                                        && let Some(at) = standalone_trigger(
                                            &app.composer,
                                            cursor,
                                            ':',
                                        )
                                    {
                                        app.picker = None;
                                        app.emoji_start = Some(at);
                                        app.emoji_selected = 0;
                                        app.mention_start = None;
                                    } else if let Some(typed) = typed_mention
                                        && chat.is_group()
                                        && !chat.participants.is_empty()
                                        && let Some(at) =
                                            mention_trigger_at(&app.composer, cursor, typed)
                                    {
                                        app.emoji_start = None;
                                        app.mention_start = Some(at);
                                        app.mention_selected = 0;
                                    } else if app.emoji_start.is_some() {
                                        app.emoji_selected = 0;
                                    }
                                }
                                let cursor = output
                                    .cursor_range
                                    .map(|range| range.primary.index.0)
                                    .unwrap_or_else(|| app.composer.chars().count());
                                if app.emoji_start.is_some()
                                    && active_emoji(&app.composer, app.emoji_start, cursor).is_none()
                                {
                                    app.emoji_start = None;
                                }
                                if app.mention_start.is_some()
                                    && active_mention(&app.composer, app.mention_start, cursor)
                                        .is_none()
                                {
                                    app.mention_start = None;
                                }
                                if response.changed() {
                                    let candidates = active_mention(&app.composer, app.mention_start, cursor)
                                        .map_or_else(Vec::new, |(_, query)| app.mention_candidates(chat, query));
                                    if candidates != shown_mentions {
                                        // The list was drawn before the editor changed.
                                        // Update its contents and height before showing the
                                        // edited frame, only when the results change.
                                        ui.ctx().request_discard("mention suggestions changed");
                                    }
                                }
                                // The composer waits for the image preview to
                                // close before taking focus back.
                                if app.focus_composer
                                    && app.image_preview.is_none()
                                    && app.sticker_view.is_none()
                                {
                                    app.focus_composer = false;
                                    response.request_focus();
                                    if std::mem::take(&mut app.composer_caret_end) {
                                        let mut state = egui::TextEdit::load_state(ui.ctx(), response.id)
                                            .unwrap_or_default();
                                        state.cursor.set_char_range(Some(
                                            egui::text::CCursorRange::one(egui::text::CCursor::new(
                                                app.composer.chars().count(),
                                            )),
                                        ));
                                        egui::TextEdit::store_state(ui.ctx(), response.id, state);
                                        ui.ctx().request_repaint();
                                    }
                                }
                            });
                        ui.add_space(bottom);
                        });
                    });
                if view_once_shown > 0.0
                    && last_line(ui, line, |ui| view_once_button(app, ui, view_once_shown))
                        .tab_stop(Stop::ViewOnce)
                        .clicked()
                    && view_once
                {
                    app.actions.push(Action::SetPendingViewOnce(!app.pending_view_once));
                }
                                },
                            )
                            .inner
                        });
                        let (fill, hover, tint) = (
                            palette.accent_fill,
                            palette.accent_hover,
                            palette.on_accent,
                        );
                        last_line(ui, band, |ui| {
                            let recording = !ready && app.editing.is_none();
                            let (icon_kind, tip) = if recording {
                                (Icon::Mic, "Record a voice message")
                            } else if app.editing.is_some() {
                                (Icon::Check, "Send")
                            } else {
                                (Icon::Send, "Send")
                            };
                            ui.set_min_width(outer);
                            let send = theme::circle_button_morph(
                                ui,
                                "composer-send",
                                icon_kind,
                                outer,
                                fill,
                                hover,
                                tint,
                                tip,
                            )
                            .tab_stop(Stop::Send);
                            if recording {
                                if send.clicked() {
                                    app.actions.push(Action::StartRecording);
                                }
                            } else {
                                ui.ctx().data_mut(|data| {
                                    data.insert_temp(send_flight_id().with("button"), send.rect);
                                });
                                if send.clicked() {
                                    send_click = true;
                                }
                                super::scheduled::send_menu(app, ui, &chat.id, &send);
                            }
                        });
                        pill
                    },
                )
                .inner;
            // Clicking into the field draws no accent ring around it: the caret
            // shows where typing goes. Tabbing to it still outlines the field.
            if ui.ctx().data(|data| {
                data.get_temp::<bool>(theme::keyboard_focus_id())
                    .unwrap_or(false)
            }) {
                theme::focus_outline(ui, id, pill.response.rect, f32::from(COMPOSER_RADIUS));
            }
            ui.ctx()
                .data_mut(|data| data.insert_temp(composer_pill_id(), pill.response.rect));
            if (send_key || send_click)
                && (!app.composer.trim().is_empty() || !app.pending.is_empty())
            {
                let text = std::mem::take(&mut app.composer);
                if app.pending.is_empty() {
                    // The bubble leaves from where its text sat in the field,
                    // as iMessage's does, in the field's colours. A draft
                    // scrolled past the field's edge leaves from inside it.
                    let pill_rect = pill.response.rect;
                    let typed = ui
                        .ctx()
                        .data(|data| data.get_temp::<Rect>(composer_text_id()))
                        .map(|typed| {
                            let bottom =
                                typed.bottom().min(pill_rect.bottom()).max(pill_rect.top());
                            Rect::from_x_y_ranges(
                                typed.x_range(),
                                (bottom - typed.height()).max(pill_rect.top())..=bottom,
                            )
                        })
                        .unwrap_or(pill_rect);
                    let flight = SendFlight {
                        chat: chat.id.clone(),
                        from: typed,
                        field: composer_pill(&palette).fill,
                        ink: palette.text,
                        sent: ui.input(|input| input.time),
                        wall: crate::util::now(),
                        message: None,
                    };
                    // Fast sends queue: each keeps its own flight.
                    let now = flight.sent;
                    ui.ctx().data_mut(|data| {
                        let flights =
                            data.get_temp_mut_or_default::<Vec<SendFlight>>(send_flight_id());
                        flights.retain(|old| now - old.sent < 3.0);
                        flights.push(flight);
                    });
                    app.actions.push(Action::SendText {
                        chat: chat.id.clone(),
                        text,
                        quoting: app.reply_to.clone(),
                    });
                } else {
                    // Each attachment flies from its tile to its row.
                    if !calm {
                        record_attachment_flights(app, ui.ctx(), &chat.id);
                    }
                    app.actions.push(Action::SendPending {
                        account: app.account().id.clone(),
                        mentions: app.composer_mentions(),
                        chat: chat.id.clone(),
                        caption: text,
                    });
                }
                app.focus_composer = true;
            } else if (send_key || send_click) && unsent_voice.is_some() && app.editing.is_none() {
                // An empty composer with a refused voice message: Send tries
                // that message again.
                app.actions.push(Action::SendRecording);
                app.focus_composer = true;
            }
        });
    // The composer as drawn, kept to fade out when a selection takes its
    // place, then faded in itself while the selection bar leaves.
    if let Some((layer, start)) = composer_from {
        if !calm {
            keep_bar(ui.ctx(), layer, &chat.id, false, start);
        }
        settle_bar(ui.ctx(), layer, start, 1.0 - motion.opacity, 0.0);
    }
    // A bottom panel is placed from last frame's height. When the composer
    // grows or shrinks, lay the frame out again so it never shows the field
    // hanging below the window or a gap above it for a frame.
    let height = shown.response.rect.height();
    let height_id = egui::Id::new("composer-panel-height");
    let previous = ui.ctx().data_mut(|data| {
        let previous = data.get_temp::<f32>(height_id);
        data.insert_temp(height_id, height);
        previous
    });
    if previous.is_some_and(|previous| (previous - height).abs() > 0.5) {
        ui.ctx().request_discard("composer height changed");
    }
    // Toasts sit above the composer so they never cover its buttons.
    ui.ctx()
        .data_mut(|data| data.insert_temp(super::composer_rect_id(), shown.response.rect));
}

/// Corner radius of the composer's rounded field.
pub(crate) const COMPOSER_RADIUS: u8 = 24;
/// Padding around the text of a one-line composer row. The row, and the send
/// and record button, are one text line plus this; the controls are centred
/// on it.
const COMPOSER_PADDING: f32 = 14.0;
/// Height of the emoji button: a row is never shorter, or it would stretch
/// the pill and pull the text off its centre.
const COMPOSER_CONTROL: f32 = 36.0;
/// Space inside the pill beside the emoji button and the text.
const COMPOSER_INSET: i8 = 2;
/// Gap between the pill and the attach and send circles beside it.
pub(crate) const COMPOSER_OUTER_GAP: f32 = 8.0;
/// From the emoji button's edge to the text.
pub(crate) const COMPOSER_TEXT_GAP: f32 = 10.0;

/// How long after an edit or a caret move the composer keeps scrolling its
/// caret back into view, in seconds: long enough to cover the frames the field
/// takes to grow to its new height.
const CARET_REVEAL: f64 = 0.3;

/// Keeps the composer's caret in view once its draft outgrows the field.
///
/// egui scrolls to the caret only in the frame of the edit, while the scroll
/// area still has the height of the text before it: a pasted paragraph or a
/// new line past the sixth left the caret below the field, out of sight until
/// the next keystroke, and a paste of many lines showed only the first six.
/// For a short while after the text or the caret changes, scroll the caret
/// into view again from the frame's own layout whenever it is out of view.
fn reveal_caret(
    ui: &mut egui::Ui,
    id: egui::Id,
    output: &egui::text_edit::TextEditOutput,
    range_before: Option<egui::text::CCursorRange>,
) {
    let until_id = id.with("reveal-caret");
    let now = ui.input(|input| input.time);
    let response = &output.response.response;
    let moved = response.changed()
        || response.gained_focus()
        || (output.cursor_range.is_some() && output.cursor_range != range_before);
    let mut until = ui.ctx().data(|data| data.get_temp::<f64>(until_id));
    if moved && response.has_focus() {
        until = Some(now + CARET_REVEAL);
    }
    // Scrolling by hand takes over: the field must not pull the caret back.
    if ui.input(|input| input.smooth_scroll_delta.y != 0.0)
        && ui.rect_contains_pointer(ui.clip_rect())
    {
        until = None;
    }
    let Some(deadline) = until.filter(|deadline| now < *deadline) else {
        ui.ctx().data_mut(|data| data.remove::<f64>(until_id));
        return;
    };
    ui.ctx()
        .data_mut(|data| data.insert_temp(until_id, deadline));
    let Some(range) = output.cursor_range.filter(|_| response.has_focus()) else {
        return;
    };
    let caret = output
        .galley
        .pos_from_cursor(range.primary)
        .translate(output.galley_pos.to_vec2() - vec2(output.galley.rect.left(), 0.0));
    if !ui.clip_rect().contains_rect(caret) {
        // At once, as a text field follows its caret: easing there behind
        // each keystroke left the caret out of view while typing.
        ui.scroll_to_rect_animation(caret, None, egui::style::ScrollAnimation::none());
    }
    ui.ctx().request_repaint();
}

/// Where the composer's text was painted in the frame's last pass, for
/// layout tests.
pub(crate) fn composer_text_id() -> egui::Id {
    egui::Id::new("composer-text-rect")
}

/// Where the composer's rounded field was drawn, for layout tests.
pub(crate) fn composer_pill_id() -> egui::Id {
    egui::Id::new("composer-pill")
}

/// The open chat's message list scroll offset and viewport height, as
/// `(offset.y, height)`, as of its last frame: for tests that need them
/// precisely. `App::at_bottom` covers ordinary UI checks.
pub(crate) fn scroll_metrics_id(chat: &ChatId) -> egui::Id {
    in_window(egui::Id::new(("message-scroll-metrics", chat)))
}

/// How far below the top of a composer text row the middle of its ink sits,
/// at this scale: halfway from a capital's top to a descender's bottom.
fn ink_middle(ui: &egui::Ui, line_height: f32) -> f32 {
    let format = egui::TextFormat::simple(theme::regular(BODY_SIZE), Color32::WHITE);
    let (galley, _) = crate::bidi::layout_editor(ui, "Hy", &format, f32::INFINITY, true);
    widgets::ink_middle(&galley).unwrap_or(line_height / 2.0)
}

/// Lays out a control centred in the composer's last-line band, however
/// tall the draft has grown, so every control shares one vertical centre.
fn last_line<R>(ui: &mut egui::Ui, line: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui_with_layout(vec2(0.0, line), Layout::left_to_right(Align::Center), add)
        .inner
}

/// The fill and the edge of the composer's field: glass over a vibrant
/// conversation, as the header's.
fn composer_surface(palette: &Palette) -> (Color32, Stroke) {
    if palette.vibrant() {
        (
            palette.menu_glass(),
            Stroke::new(theme::OUTLINE_STROKE, palette.text.gamma_multiply(0.16)),
        )
    } else {
        (
            palette.bubble_in,
            Stroke::new(theme::OUTLINE_STROKE, palette.outline),
        )
    }
}

/// The rounded field that holds the composer's controls, or the recorder.
fn composer_pill(palette: &Palette) -> Frame {
    let (fill, edge) = composer_surface(palette);
    Frame::new()
        .fill(fill)
        .stroke(edge)
        .corner_radius(CornerRadius::same(COMPOSER_RADIUS))
        .inner_margin(Margin {
            left: COMPOSER_INSET,
            right: COMPOSER_INSET,
            top: COMPOSER_INSET,
            bottom: COMPOSER_INSET,
        })
}

/// The plus menu beside the composer: send files, documents or a location,
/// or create a poll.
fn composer_tools_menu(app: &mut App, chat: &Chat, plus: &egui::Response) {
    let id = plus.id.with("composer-tools");
    let mut open = app.composer_tools_open;
    let picker_open = app.picker.is_some();
    if plus.clicked() {
        open = !open;
        if open && picker_open {
            app.actions.push(Action::ClosePicker);
        }
    }
    let mut draw_open = open;
    if draw_open && !picker_open {
        egui::Popup::menu(plus)
            .id(id)
            .open_bool(&mut draw_open)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
            .width(190.0)
            .frame(widgets::menu_frame(&app.palette))
            .show_frosted(&plus.ctx, |ui| {
                let send_files = crate::i18n::gettext(app.locale, "Send files");
                if widgets::menu_item(ui, &app.palette, Some(Icon::Paperclip), &send_files) {
                    app.actions.push(Action::Attach { documents: false });
                }
                // Pictures picked here keep their own bytes instead of
                // becoming compressed photos.
                let document = crate::i18n::gettext(app.locale, "Send as document");
                if widgets::menu_item(ui, &app.palette, Some(Icon::FileText), &document) {
                    app.actions.push(Action::Attach { documents: true });
                }
                let send_location = crate::i18n::gettext(app.locale, "Send location");
                if widgets::menu_item(ui, &app.palette, Some(Icon::MapPin), &send_location) {
                    app.actions
                        .push(Action::ShowDialog(Dialog::SendLocation(chat.id.clone())));
                }
                let create_poll = crate::i18n::gettext(app.locale, "Create poll");
                if widgets::menu_item(ui, &app.palette, Some(Icon::ListChecks), &create_poll) {
                    app.actions
                        .push(Action::ShowDialog(Dialog::CreatePoll(chat.id.clone())));
                }
                // Scheduled messages (beta): nothing unless turned on.
                super::scheduled::menu_items(app, ui, &chat.id);
            });
    }
    if draw_open != app.composer_tools_open {
        app.actions.push(Action::SetComposerTools(draw_open));
    }
}

/// Offers a refused voice message for another try, or to discard it.
/// From a strip above the composer (reply, edit, unsent voice) to the field
/// it belongs to: close enough to read as one piece.
pub(crate) const STRIP_GAP: f32 = 3.0;

/// Leaves [`STRIP_GAP`] below a strip, the layout's own spacing included.
fn strip_gap(ui: &mut egui::Ui) {
    ui.add_space(STRIP_GAP - ui.spacing().item_spacing.y);
}

/// Corner radius of the strips above the composer and of its suggestion
/// lists: rounder than a bubble, closer to the composer's own ends.
const STRIP_RADIUS: u8 = 22;

/// What floats over the composer (strips and suggestion lists) is made of:
/// the composer's own fill and edge, so they read as one piece with it. The
/// fill is the glass as it looks over the plain chat but solid, since the
/// messages it covers are not frosted.
fn strip_surface(palette: &Palette) -> Frame {
    let (fill, edge) = composer_surface(palette);
    Frame::new()
        .fill(palette.chat.blend(fill))
        .stroke(edge)
        .corner_radius(CornerRadius::same(STRIP_RADIUS))
}

/// The frame of a strip above the composer (reply, edit, unsent voice). Its
/// content starts 14 points in, so a reply's accent bar lines up with the
/// composer's plus below it.
fn strip_frame(palette: &Palette) -> Frame {
    strip_surface(palette).inner_margin(Margin {
        left: 14,
        right: 10,
        top: 6,
        bottom: 6,
    })
}

/// The link preview that goes with the message being written: "Loading
/// preview…" while it is fetched, then the card with an X that sends the
/// message without it. Nothing once dismissed, or while an attachment or a
/// recording takes its place. It opens out of the field and sinks back
/// into it ([`reveal_strip`]).
fn link_preview_strip(app: &mut App, ui: &mut egui::Ui, chat: &str, calm: bool) {
    let palette = app.palette;
    let locale = app.locale;
    let shown = app
        .shown_preview()
        .filter(|shown| !matches!(shown.state, LinkPreviewState::Dismissed))
        .filter(|_| app.pending.is_empty() && app.recording.is_none());
    let mut dismiss = false;
    reveal_strip(
        ui,
        calm,
        egui::Id::new("link-preview-reveal"),
        chat,
        shown,
        true,
        |strip, shown| dismiss |= link_preview_card(strip, &palette, locale, shown),
    );
    if dismiss {
        app.actions.push(Action::DismissLinkPreview);
    }
}

/// The image id of the composer card's thumbnail for `url`.
fn composer_thumbnail_id(url: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut hasher);
    format!("composer-preview-{:016x}", hasher.finish())
}

/// Where the composer's link preview was drawn, for layout tests.
pub(crate) fn link_preview_strip_id() -> egui::Id {
    egui::Id::new("link-preview-strip")
}

/// The emoji and @mention suggestion lists, raised above the composer like
/// the strips, with the same fill and corners.
fn suggestion_frame(palette: &Palette) -> Frame {
    strip_surface(palette).inner_margin(Margin::same(SUGGESTION_INSET))
}

/// Space between a suggestion list's edge and its rows.
const SUGGESTION_INSET: i8 = 4;
/// A suggestion row's corners, concentric with the list's.
const SUGGESTION_ROW_RADIUS: f32 = (STRIP_RADIUS as i8 - SUGGESTION_INSET) as f32;

fn unsent_voice_strip(app: &mut App, ui: &mut egui::Ui, seconds: u32) {
    let palette = app.palette;
    let label = crate::i18n::gettext(app.locale, "Voice message ({duration}) not sent")
        .replace("{duration}", &crate::util::duration(seconds));
    let discard = crate::i18n::gettext(app.locale, "Discard voice message");
    strip_frame(&palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            theme::icon(ui, Icon::Mic, 16.0, palette.danger);
            theme::text(
                ui,
                &label,
                theme::semibold(theme::TEXT_CAPTION),
                palette.danger,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = theme::icon_button(
                    ui,
                    Icon::X,
                    16.0,
                    palette.secondary,
                    palette.text,
                    discard.as_ref(),
                );
                #[cfg(test)]
                ui.ctx().data_mut(|data| {
                    data.insert_temp(egui::Id::new("unsent-voice-discard"), button.rect)
                });
                if button.clicked() {
                    app.actions.push(Action::DiscardUnsentVoice);
                }
            });
        });
    });
    strip_gap(ui);
}

fn edit_strip(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    strip_frame(&palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            theme::icon(ui, Icon::Pencil, 16.0, palette.accent);
            theme::text(
                ui,
                crate::i18n::gettext(locale, "Editing message"),
                theme::semibold(theme::TEXT_CAPTION),
                palette.accent,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(
                    ui,
                    Icon::X,
                    16.0,
                    palette.secondary,
                    palette.text,
                    &crate::i18n::gettext(locale, "Stop editing (Esc)"),
                )
                .clicked()
                {
                    app.actions.push(Action::CancelEdit);
                }
            });
        });
    });
    strip_gap(ui);
}

/// The strip over the composer that quotes the message being replied to,
/// `card`, or `None` while no reply is open, opening out of the field and
/// sinking back into it as [`reveal_strip`] does.
fn reply_strip(app: &mut App, ui: &mut egui::Ui, chat: &str, card: Option<ReplyCard>) {
    let calm = selection_calm(ui.ctx(), app.window_focused);
    reveal_strip(
        ui,
        calm,
        egui::Id::new("reply-reveal"),
        chat,
        card.as_ref(),
        true,
        |strip, card| {
            let rect = reply_card(app, strip, card);
            strip_gap(strip);
            strip
                .ctx()
                .data_mut(|data| data.insert_temp(reply_strip_id(), rect));
        },
    );
}

/// Where the emoji or @mention suggestion list was drawn, for layout tests.
pub(crate) fn suggestion_list_id() -> egui::Id {
    egui::Id::new("suggestion-list")
}

/// Where the reply strip was drawn, for layout tests.
pub(crate) fn reply_strip_id() -> egui::Id {
    egui::Id::new("reply-strip")
}

/// App data needed while drawing a checked-out conversation.
#[derive(Clone)]
struct View<'a> {
    palette: Palette,
    /// The chat's own palette, outside any bubble. [`View::palette`] turns
    /// into the bubble's inside a message (white text on the Black accent's
    /// ink bubbles and on Light Messages' blue), so menus, popups and labels
    /// that float over the chat from a bubble draw with this one instead.
    chat_palette: Palette,
    locale: crate::i18n::Locale,
    chat: &'a Chat,
    /// The loaded messages, where a quote finds the picture it quotes.
    messages: &'a [Message],
    me: Option<&'a str>,
    auto_download: bool,
    connected: bool,
    account_receipts_off: bool,
    poll_voting: &'a HashSet<(ChatId, String)>,
    interactive_pending: &'a HashSet<(ChatId, String)>,
    /// Our messages that say their state (see [`status_rows`]); `None`
    /// lets every one of them say it, as a row outside the chat does.
    status_rows: Option<&'a HashSet<String>>,
    /// Whether this chat is selecting whole messages.
    selecting: bool,
    /// The ids of the selected messages, when selecting.
    selected: &'a [String],
    anchor: Option<&'a str>,
    /// Demo/test: keep this message's context menu open.
    open_menu: Option<&'a str>,
    /// Ids of the starred messages of this chat, for the mark in the footer.
    starred: Option<&'a HashSet<String>>,
    /// Ids of this chat's pinned messages, for the menu and the bubble mark.
    pins: Option<&'a HashSet<String>>,
    /// Active pins of this chat, for the notices in the transcript.
    pin_notices: &'a [crate::archive::Pinned],
    reaction: Option<&'a str>,
    /// The reaction picker was opened from the message's context menu.
    reaction_menu: bool,
    reaction_emoji: &'a [(String, u32)],
    keyboard_navigation: &'a std::cell::Cell<bool>,
    /// Resolves a name with the message's stored name as fallback.
    names_or: &'a dyn Fn(&str, Option<&str>) -> String,
    /// Resolves mention names without replacing our name with "You".
    mention_names: &'a dyn Fn(&str) -> String,
    avatars: &'a HashMap<String, Option<PathBuf>>,
    contacts: &'a crate::model::Contacts,
    now: i64,
    /// Animate media only while this window is active.
    animate: bool,
    /// The motion photo of this chat whose clip plays.
    motion_playing: Option<&'a str>,
    player: &'a crate::audio::Player,
    /// The speed this chat's voice messages play at.
    voice_speed: f32,
    /// Whether the time and ticks sit inside every bubble. The Nothing
    /// style leaves them below the bubble unless Always show time is on.
    time_inside: bool,
    /// Our own messages sit on the left with everyone else's: Settings'
    /// experimental choice, in a group chat.
    own_left: bool,
    video: &'a crate::video::Player,
    copy_rows: Option<&'a std::sync::Mutex<Vec<crate::transcript::Row>>>,
    /// What touchpad swipes do in the open chat; only a reply is the
    /// message rows' to do.
    swipes: crate::settings::Swipes,
    /// Where the transcript collects the top of each message row it lays
    /// out, so the list can rise for a new message in a wave, each row a
    /// little after the one below it.
    rows: Option<&'a std::cell::RefCell<Vec<f32>>>,
}

impl View<'_> {
    /// Whether `message` sits on the transcript's right: ours, unless
    /// Settings put our own on the left in a group chat ([`View::own_left`]).
    /// Colours and what a message can do still follow who sent it.
    fn on_right(&self, message: &Message) -> bool {
        message.from_me && !self.own_left
    }
}

pub(super) fn album_id(message: &Message) -> Option<&str> {
    match &message.content {
        Content::Image { media, .. }
        | Content::Video {
            media, note: false, ..
        } => media.album.as_deref(),
        _ => None,
    }
}

/// The consecutive messages belonging to the album beginning at `start`.
/// A single marked item is rendered normally because there is nothing to group.
fn album_run(messages: &[Message], start: usize) -> Option<&[Message]> {
    let first = messages.get(start)?;
    let album = album_id(first)?;
    let mut end = start + 1;
    while let Some(message) = messages.get(end) {
        if album_id(message) != Some(album)
            || message.from_me != first.from_me
            || message.sender != first.sender
            || crate::util::day_key(message.timestamp) != crate::util::day_key(first.timestamp)
        {
            break;
        }
        end += 1;
    }
    (end > start + 1).then_some(&messages[start..end])
}

/// A row height to assume for a message that has not been laid out yet. Rows
/// near the viewport are always measured, and a change in the height of a row
/// above the viewport moves the scroll offset with it, so this only shapes the
/// scrollbar until the reader scrolls near the row.
fn estimated_height(
    message: &Message,
    width: f32,
    new_day: bool,
    time_line: bool,
    notices: usize,
) -> f32 {
    // Bubbles take at most 72% of the transcript, and 560 points.
    let bubble = ((width * 0.72).min(560.0) - 20.0).max(40.0);
    let text_rows = |text: &str| {
        let per_row = bubble / 7.5;
        (text.chars().count() as f32 / per_row).ceil().max(1.0)
    };
    let caption_rows = |caption: &Option<String>| {
        caption
            .as_deref()
            .map_or(0.0, |caption| text_rows(caption) * 19.0)
    };
    let body = match &message.content {
        Content::Text { text, preview } => {
            text_rows(text) * 19.0 + if preview.is_some() { 60.0 } else { 0.0 }
        }
        Content::Interactive { text, .. } => text_rows(text) * 19.0 + 60.0,
        Content::Image { caption, .. } | Content::Video { caption, .. } => {
            200.0 + caption_rows(caption)
        }
        Content::Document {
            caption,
            media,
            file_name,
            ..
        } => {
            let pdf = media.mime.eq_ignore_ascii_case("application/pdf")
                || file_name.to_ascii_lowercase().ends_with(".pdf");
            let preview = pdf && (media.path.is_some() || message.thumbnail.is_some());
            70.0 + caption_rows(caption) + if preview { PREVIEW_HEIGHT } else { 0.0 }
        }
        Content::Sticker { .. } => 140.0,
        Content::Audio { .. } => 60.0,
        Content::DisappearingTimer { .. } | Content::GroupNotice { .. } => 0.0,
        Content::Scheduled { .. } => 60.0,
        _ => 40.0,
    };
    // Bubble padding, the sender line, and the row spacing, plus the date
    // chip above the first message of a day, the time line after a pause,
    // and any pin notice this row carries.
    40.0 + body
        + if new_day { 44.0 } else { 0.0 }
        + if time_line && !new_day {
            TIME_LINE_HEIGHT
        } else {
            0.0
        }
        + notices as f32 * PIN_NOTICE_HEIGHT
}

/// The pins the transcript places, oldest first. `chat_pins` hands them over
/// newest first, and a notice belongs above the first message that came after
/// its pin, so the list goes back into time order before it is placed.
fn pin_notices_in_time_order(rows: &[crate::archive::Pinned]) -> Vec<crate::archive::Pinned> {
    let mut sorted = rows.to_vec();
    sorted.sort_by_key(|row| row.pinned_at);
    sorted
}

/// How many notices, from the front of the list, belong above a message that
/// arrived at `timestamp`.
fn notices_above(notices: &[crate::archive::Pinned], timestamp: i64) -> usize {
    notices
        .iter()
        .take_while(|notice| notice.pinned_at <= timestamp)
        .count()
}

/// The notice a pin leaves in the transcript, where the pin happened, as the
/// phone shows it.
fn pin_notice(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: crate::i18n::Locale,
    names: &dyn Fn(&str, Option<&str>) -> String,
    row: &crate::archive::Pinned,
) {
    let label = pin_notice_label(locale, row, names);
    ui.vertical_centered(|ui| {
        widgets::chip(ui, palette, &label);
    });
}

/// The words a pin notice shows: who pinned it, or a neutral line when the
/// archive does not say.
fn pin_notice_label(
    locale: crate::i18n::Locale,
    row: &crate::archive::Pinned,
    names: &dyn Fn(&str, Option<&str>) -> String,
) -> String {
    if row.pinner.by_me {
        return crate::i18n::gettext(locale, "You pinned a message").to_string();
    }
    if row.pinner.sender.is_empty() {
        return crate::i18n::gettext(locale, "A message was pinned").to_string();
    }
    crate::i18n::gettext(locale, "{} pinned a message")
        .replace("{}", &names(&row.pinner.sender, None))
}

/// The pins the line under the header shows: one that has run out its seven
/// days leaves, whether or not a refresh has reached this window yet.
fn live_pins(rows: &[crate::archive::Pinned], now: i64) -> Vec<crate::archive::Pinned> {
    rows.iter()
        .filter(|row| row.expires_at > now)
        .cloned()
        .collect()
}

/// What one pin notice takes in the transcript: the chip and its spacing.
const PIN_NOTICE_HEIGHT: f32 = 32.0;

/// Incoming messages carry their sender's picture and name in groups only,
/// as on WhatsApp.
fn shows_sender_pictures(chat: &Chat) -> bool {
    chat.is_group()
}

/// How long the sticky date stays after the transcript stops moving.
const STICKY_DATE_HOLD: f64 = 1.0;
/// How long the sticky date takes to fade out.
const STICKY_DATE_FADE: f32 = theme::MOTION_PANEL;

/// Keeps the first visible message's date at the top of the transcript once
/// its day separator has scrolled away, while the reader scrolls: it fades
/// out a moment after the transcript stops moving, as on the phone.
/// Following new messages at the bottom does not count as scrolling.
fn sticky_date<R>(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: crate::i18n::Locale,
    chat: &Chat,
    output: &egui::scroll_area::ScrollAreaOutput<R>,
    visible_day: Option<(i64, f32)>,
    under: f32,
) {
    let id = egui::Id::new(("visible-message-date", &chat.id));
    let ctx = ui.ctx().clone();
    let now = ui.input(|input| input.time);
    let offset = output.state.offset.y;
    let viewport = output.inner_rect;
    let at_bottom = offset + viewport.height() >= output.content_size.y - BOTTOM_SLACK;
    let (last_offset, was_at_bottom, mut moved_at) = ctx
        .data(|data| data.get_temp::<(f32, bool, f64)>(id))
        .unwrap_or((offset, at_bottom, f64::NEG_INFINITY));
    if (offset - last_offset).abs() > 0.5 && !(at_bottom && was_at_bottom) {
        moved_at = now;
    }
    ctx.data_mut(|data| data.insert_temp(id, (offset, at_bottom, moved_at)));
    let since = now - moved_at;
    let scrolling = since < STICKY_DATE_HOLD;
    if scrolling {
        // One wake-up for the moment the fade begins; the fade itself
        // repaints through `animate_bool` and stops once it is done.
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(STICKY_DATE_HOLD - since));
    }
    // It appears at once when scrolling starts and fades only on the way out.
    let fade = if scrolling { 0.0 } else { STICKY_DATE_FADE };
    let opacity = ctx.animate_bool_with_time(id, scrolling, theme::motion_time(&ctx, fade));
    let Some((timestamp, separator_top)) = visible_day else {
        return;
    };
    // Below the header a vibrant window lays over the list, not under its blur.
    let top = viewport.top() + under;
    if opacity <= 0.0 || separator_top >= top {
        return;
    }
    // Paint after the scroll contents, inside their clip, without changing
    // their height or taking clicks away from the messages underneath.
    let mut overlay = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .max_rect(viewport.with_min_y(top).shrink2(vec2(0.0, 8.0)))
            .layout(Layout::top_down(Align::Center)),
    );
    overlay.set_clip_rect(viewport);
    overlay.multiply_opacity(opacity);
    widgets::date_chip(
        &mut overlay,
        palette,
        &crate::util::day_label(locale, timestamp),
    );
}

fn messages(app: &mut App, ui: &mut egui::Ui, chat: &Chat, under: f32, over: f32, pane: Pane) {
    let palette = app.palette;
    // A scroll gesture stays with the pane it began over; the other pane of
    // a split is one of its own.
    let scroll_pane = if matches!(pane, Pane::Passive | Pane::PopOut | Pane::Bubble) {
        crate::app::ScrollPane::OtherMessages
    } else {
        crate::app::ScrollPane::Messages
    };
    // Taken up front: `names_or` below borrows the rest of `app` for the
    // whole function, so a pending scroll must come out before that.
    let pending_scroll = app.scroll_page.take();
    // A scroll gesture that began over the messages stays with them when
    // the pointer drifts off (#274), taken here for the same reason.
    let carried = app.scroll_route.take(scroll_pane);
    // An explicit jump (Ctrl+End, or the return-to-bottom button) must reach
    // the bottom even while a message bubble retains keyboard focus.
    let scroll_forced = std::mem::take(&mut app.scroll_to_bottom_forced);
    // Check out the conversation while drawing rows and collecting actions.
    let mut conversation = app.conversations.remove(&chat.id).unwrap_or_default();
    let typing = app.typing_in(&chat.id);
    let uploads: Vec<crate::model::Upload> = app
        .uploads
        .iter()
        .filter(|upload| upload.chat == chat.id)
        .cloned()
        .collect();
    note_live_flights(ui.ctx(), &chat.id, &uploads);
    // An album's members already in the archive stay in its grid of
    // uploads until the last has arrived, and not in the transcript: the
    // album takes the grid's place whole.
    let held = held_album_messages(&conversation.messages, &uploads);
    let mut avatars = HashMap::new();
    if shows_sender_pictures(chat) {
        let mut senders: HashSet<String> = conversation
            .messages
            .iter()
            .filter(|message| !message.from_me)
            .map(|message| message.sender.clone())
            .collect();
        // A typing participant may not have a visible message.
        senders.extend(typing.iter().map(|(id, _)| id.clone()));
        for sender in senders {
            let picture = app.avatar(&sender);
            avatars.insert(sender, picture);
        }
    }
    let names_or = |id: &str, hint: Option<&str>| app.display_name_or(id, hint);
    let mention_names = |id: &str| app.mention_name(id);
    let keyboard_navigation = std::cell::Cell::new(false);
    let row_tops = std::cell::RefCell::new(Vec::new());
    let now = crate::util::now();
    // The same presence that draws the typing bubble. While anyone is
    // composing, or while an upload is on its way at the end of the chat, the
    // older status word stays hidden so it gives way at once instead of after
    // the upload lands.
    let composing = !typing.is_empty() || !uploads.is_empty();
    let status_rows = status_rows(
        &conversation.messages,
        chat.kind,
        app.account_receipts_off,
        now,
        composing,
    );
    // One repaint when a held word is due. Not a frame timer.
    if let Some(due) = status_wake(
        &conversation.messages,
        chat.kind,
        app.account_receipts_off,
        now,
        composing,
    ) {
        let wait = due.saturating_sub(now);
        if wait > 0 {
            ui.ctx()
                .request_repaint_after(Duration::from_secs(wait as u64));
        }
    }
    let view = View {
        palette,
        chat_palette: palette,
        locale: app.locale,
        chat,
        messages: &conversation.messages,
        me: app.me.as_deref(),
        auto_download: app.account().settings.auto_download,
        connected: app.link.is_connected(),
        account_receipts_off: app.account_receipts_off,
        poll_voting: &app.poll_voting,
        interactive_pending: &app.interactive_sending,
        status_rows: Some(&status_rows),
        selecting: app
            .selection
            .as_ref()
            .is_some_and(|(selected_chat, _)| *selected_chat == chat.id),
        selected: app
            .selection
            .as_ref()
            .filter(|(selected_chat, _)| *selected_chat == chat.id)
            .map_or(&[][..], |(_, ids)| ids.as_slice()),
        anchor: if conversation.loading_older || conversation.fetching_phone {
            None
        } else {
            app.scroll_anchor.as_deref()
        },
        open_menu: app.open_message_menu.as_deref(),
        starred: app.stars.get(&chat.id),
        pins: app.pins.get(&chat.id),
        pin_notices: app
            .chat_pins
            .get(&chat.id)
            .map_or(&[][..], |rows| rows.as_slice()),
        reaction: app
            .reaction_target
            .as_ref()
            .filter(|(id, _)| id == &chat.id)
            .map(|(_, message)| message.as_str()),
        reaction_menu: app.reaction_beside_menu,
        reaction_emoji: &app.settings.reaction_emoji,
        keyboard_navigation: &keyboard_navigation,
        names_or: &names_or,
        mention_names: &mention_names,
        avatars: &avatars,
        contacts: &app.contacts,
        now: crate::util::now(),
        animate: app.window_focused,
        motion_playing: app
            .motion_playing
            .as_ref()
            .filter(|(playing, _)| *playing == chat.id)
            .map(|(_, message)| message.as_str()),
        player: &app.player,
        voice_speed: app.voice_speed_in(Some(&chat.id)),
        // Times sit in each bubble only when asked for; otherwise under the
        // newest message, in a line where a pause ends, and on hover.
        time_inside: app.settings.always_show_time,
        own_left: app.settings.own_messages_left_in_groups && chat.is_group(),
        video: &app.video,
        // Whole-message exports are already formatted. Do not let the
        // text-selection annotator reinterpret them as drawn body text.
        copy_rows: (!app.selection.as_ref().is_some_and(|(id, _)| *id == chat.id))
            .then_some(app.copy_rows.as_ref()),
        swipes: app.settings.swipes,
        rows: Some(&row_tops),
    };
    let mut actions = Vec::new();
    let mut anchored = false;
    // The first unread message is the count-th incoming one from the end.
    let divider = app
        .unread_divider
        .as_ref()
        .filter(|divider| divider.chat == chat.id)
        .and_then(|divider| {
            let first = divider.first.clone().or_else(|| {
                conversation
                    .messages
                    .iter()
                    .rev()
                    .filter(|message| !message.from_me && !message.content.is_group_notice())
                    .nth(divider.count.saturating_sub(1) as usize)
                    .map(|message| message.id.clone())
            })?;
            Some((first, divider.count, divider.placed))
        });
    let divider_first = divider.as_ref().map(|(first, ..)| first.clone());
    let mut divider_placed = false;
    let selection: Option<Vec<String>> = app
        .selection
        .as_ref()
        .filter(|(selected_chat, _)| *selected_chat == chat.id)
        .map(|(_, ids)| ids.clone());
    // How far the check column and the selected rows' bands have come in,
    // or gone on their way out once the selection has ended.
    let select_motion = selection_motion(
        ui.ctx(),
        &chat.id,
        selection.as_deref(),
        selection_calm(ui.ctx(), view.animate),
    );
    let selection_leaving = selection.is_none() && select_motion.leaving();
    // A sweep over messages (#246) follows the pointer while the button is
    // held, whichever row took the press, and ends on release.
    let sweep = app
        .sweep
        .as_ref()
        .filter(|sweep| sweep.chat == chat.id)
        .map(|sweep| (sweep.anchor.clone(), sweep.to.clone()));
    if app.sweep.is_some() && (sweep.is_none() || !ui.input(|input| input.pointer.primary_down())) {
        actions.push(Action::EndSweep);
    }
    let sweep = sweep.filter(|_| ui.input(|input| input.pointer.primary_down()));
    let sweep_pointer = ui.input(|input| input.pointer.latest_pos());
    // The row under the pointer: the last laid-out row whose top it is
    // below, or the first one when it is above them all.
    let mut swept_to: Option<&str> = None;
    let mut first_row: Option<&str> = None;
    let scroll_to_bottom =
        app.scroll_to_bottom && divider.as_ref().is_none_or(|(.., placed)| *placed);
    // The message a quote or search result jumped to flashes once in view.
    let jump = app
        .jump_highlight
        .clone()
        .filter(|jump| jump.chat == chat.id);
    let jump_since = std::cell::Cell::new(jump.as_ref().and_then(|jump| jump.since));
    let time = ui.input(|input| input.time);
    // When the transcript was first drawn: messages already there appear in
    // place, and only later ones arrive with motion. Marked here rather
    // than at the first new message, or that one would never pop in.
    ui.ctx().data_mut(|data| {
        data.get_temp_mut_or(chat_shown_id(&chat.id), time);
    });
    // A jump to a message glides there instead of cutting, and its flash
    // starts once the glide settles. Reduced motion and a scroll that keeps
    // the reader's place (older history loading in) stay instant.
    let jump_glides = jump.as_ref().is_some_and(|jump| {
        jump.glide
            && jump.since.is_none()
            && app.scroll_anchor.as_deref() == Some(jump.message.as_str())
            && view.animate
            && !crate::motion::reduced(ui.ctx())
    });
    let jump_moving = std::cell::Cell::new(false);
    let jump_scroll_id = ui
        .make_persistent_id(egui::IdSalt::new(("messages", &chat.id)))
        .with("jump-scroll");
    // Do not animate programmatic scrolling. Pending animations can delay a
    // later request to reach the end. Keyboard page, Home, and End scrolls
    // ease by applying small instant steps each frame instead (`KeyScroll`).
    let mut edge_scrolled_up = false;
    // Rows far from the viewport are skipped rather than laid out, keeping the
    // height they last took (or an estimate), so a long history costs the rows
    // near the screen instead of every loaded one. A jump to a message and
    // the unread divider's first placement lay out every row: a jump needs
    // exact positions. A text selection keeps the rows that hold its ends
    // laid out (`TextEnds`). Rows near the viewport are measured again each
    // frame, so a width change or an image that loads corrects them before
    // they come into view.
    //
    // A glide lays out every row on its first frame only. That frame measures
    // each row it passes, so the frames after it know every height exactly
    // and lay out just the rows near the screen and the message itself.
    // Laying out a long group's whole loaded day on every frame of the glide
    // froze the window on a jump from the pinned line.
    let layout_width = ui.available_width();
    let jump_in_flight = ui
        .ctx()
        .data(|data| data.get_temp::<(f64, f32)>(jump_scroll_id))
        .is_some();
    let lay_out_all = (view.anchor.is_some() && !jump_in_flight)
        || divider.as_ref().is_some_and(|(.., placed)| !placed);
    let mut text_ends = TextEnds::begin(
        ui,
        std::mem::take(&mut conversation.text_ends),
        &conversation.messages,
    );
    let redo = ui.ctx().current_pass_index() > 0;
    let mut rows = std::mem::take(&mut conversation.rows);
    // Forget rows that left the conversation, such as deleted messages.
    if rows.len() > conversation.messages.len() * 2 + 64 {
        let ids: HashSet<&str> = conversation
            .messages
            .iter()
            .map(|message| message.id.as_str())
            .collect();
        rows.retain(|id, _| ids.contains(id.as_str()));
    }
    // The row the reader's view started at last frame, and where its top lay
    // in the transcript. Wherever it lies now, the offset follows by the
    // difference, so what the reader looks at stays put while rows above it
    // change: rows scrolled past measured for the first time, a page of older
    // history arriving at the top as the reader scrolls up, or a picture
    // above the view taking its height.
    let last_top_row = conversation.top_row.take();
    let mut top_row: Option<(String, f32)> = None;
    let mut grew_above = 0.0;
    // The offset the message list is about to load, the distance a Home
    // scroll still has to cover: the same id the `ScrollArea` below loads.
    // `.id_salt()` hashes its salt into an `IdSalt` before combining it with
    // the `Ui`'s id, so the salt must go through the same `IdSalt::new` here
    // to land on the same id.
    let scroll_id = ui.make_persistent_id(egui::IdSalt::new(("messages", &chat.id)));
    // The composer's foot covers the list's end from below: a reply, edit or
    // link strip opening over the field, or the field growing. The offset
    // follows it by what it grew or shrank since the last pass, so the rows
    // above it rise and sink with it wherever the reader is, instead of
    // being covered. Only between consecutive passes: a chat shown again
    // starts from where it is.
    let over_id = scroll_id.with("composer-over");
    let pass = ui.ctx().cumulative_pass_nr();
    let over_before = ui.ctx().data_mut(|data| {
        let before = data.get_temp::<(f32, u64)>(over_id);
        data.insert_temp(over_id, (over, pass));
        before
    });
    if let Some((before, seen)) = over_before
        && seen + 1 >= pass
        && (over - before).abs() >= 0.01
        && let Some(mut state) = egui::scroll_area::State::load(ui.ctx(), scroll_id)
    {
        state.offset.y = (state.offset.y + over - before).max(0.0);
        state.store(ui.ctx(), scroll_id);
    }
    let scroll_state = egui::scroll_area::State::load(ui.ctx(), scroll_id);
    // The list has not been shown before, or showed no rows yet while its
    // messages were on their way: it starts at the top.
    let first_show = scroll_state.is_none() || rows.is_empty();
    let redo_scroll_id = scroll_id.with("redo-scroll");
    let offset = scroll_state.map_or(0.0, |state| state.offset.y);
    // A keyboard scroll under way stops for a jump to a message, for the
    // reaction bar, which holds the view still, and for a wheel or trackpad
    // turn over the message list, before it takes another step.
    let mut key_scroll = conversation.key_scroll.take();
    let list = ui.available_rect_before_wrap();
    let wheel_over_list = super::overscroll::takes_wheel(ui, list)
        && ui.input(|input| {
            input.smooth_scroll_delta.y != 0.0
                || input
                    .raw
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::MouseWheel { .. }))
        });
    // The reaction bar holds the view still.
    let carried = if view.reaction.is_some() {
        0.0
    } else {
        carried
    };
    if view.anchor.is_some() || view.reaction.is_some() || wheel_over_list || carried != 0.0 {
        key_scroll = None;
    }
    let key_duration = ui.style().scroll_animation.duration.max;
    // A key scroll starts one frame back, so it moves on its first frame and
    // a held key's repeats, which restart it, never stall it.
    let key_start = time - f64::from(ui.input(|input| input.stable_dt.min(0.1)));
    let mut pinned = false;
    let mut visible_day = None;
    let reduce_motion = crate::motion::reduced(ui.ctx());
    // Deleted messages still leaving go at once without motion.
    let leaving_now = std::time::Instant::now();
    if reduce_motion || !view.animate {
        conversation.leaving.clear();
    } else {
        super::leaving::settle(&mut conversation.leaving, leaving_now);
    }
    if !conversation.leaving.is_empty() {
        ui.ctx().request_repaint();
    }
    // The rows hang on springs while the reader scrolls, as in iOS
    // Messages. They go to their places at once while motion is reduced (as
    // with a screen reader), in a resting window, for a jump, and while
    // something is held or dragged in the list: a sweep, a text selection, a
    // swipe or a carried message.
    let springs_calm = super::scroll_springs::Calm {
        screen_reader: reduce_motion,
        resting: !view.animate || crate::motion::window_resting(ui.ctx()),
        jumping: lay_out_all || jump_glides || jump_in_flight,
        holding: app.sweep.is_some()
            || super::carry::lifted()
            || super::carry::carrying(ui.ctx())
            || super::swipe::over(ui.ctx(), list).is_some()
            || ui.input(|input| {
                input.pointer.primary_down()
                    && input.pointer.is_decidedly_dragging()
                    && input.pointer.press_origin().is_some_and(|origin| {
                        list.contains(origin) && origin.x < list.right() - 16.0
                    })
            }),
    };
    let mut springs = super::scroll_springs::Springs::load(ui.ctx(), &chat.id);
    if springs_calm.allows_springs() {
        springs.advance(time);
    } else {
        springs.clear();
    }
    let row_shifts = springs.shifts();
    // A touchpad swipe past either end of the chat stretches the rows and
    // lets them spring back (`overscroll`); a mouse wheel never does.
    let mut overscroll = super::overscroll::Overscroll::load(ui.ctx(), &chat.id);
    if reduce_motion || !view.animate || view.reaction.is_some() {
        overscroll.clear();
    } else {
        let wheel = super::overscroll::read_wheel(ui, list);
        overscroll.advance(time, wheel);
    }
    let stretch = overscroll.position();
    let mut laid_rows = Vec::new();
    let mut content_top_drawn = None;
    let layer = ui.layer_id();
    // The message edited in its bubble, whose row goes on a layer above the
    // scrim the rest of the chat recedes under (`paint_edit_focus`).
    let edited = edit_focus(ui.ctx(), &chat.id).map(|(id, _)| id);
    let (_, lifted_layer) = edit_focus_layers(&chat.id);
    let first_shape = ui.ctx().graphics(|graphics| {
        graphics
            .get(layer)
            .map_or(egui::layers::ShapeIdx(0), |list| list.next_idx())
    });
    // Uploads and the typing bubble count as newest rows of their own: when
    // any of them appears, the list glides up for it as for a text message
    // instead of claiming space in one frame.
    let newest = glide_newest(&conversation.messages, &uploads, !typing.is_empty());
    let typing_start = std::cell::Cell::new(None);
    // The messages scroll on under the frosted header and composer; the
    // scroll bar keeps to the clear stretch between them.
    let clear = ui.available_rect_before_wrap();
    let bar_rect = Rect::from_x_y_ranges(
        clear.x_range(),
        (clear.top() + under)..=(clear.bottom() - over).max(clear.top() + under),
    );
    // The scroll bar's handle has a colour of its own, as the chat list's
    // does; the rows put the plain colours back for their own widgets.
    let handle = palette.scroll_handle();
    let plain = handle_colors(ui.visuals_mut()).map(|color| std::mem::replace(color, handle));
    // Placeholder bubbles while the chat's newest page is on its way, so a
    // slow read never leaves the panel blank; the messages fade in under
    // them as they fade out.
    let placeholders = transcript_placeholders(ui.ctx(), &chat.id, &conversation);
    let output = egui::ScrollArea::vertical()
        .id_salt(("messages", &chat.id))
        .scroll_bar_rect(bar_rect)
        .auto_shrink([false, false])
        .stick_to_bottom(view.reaction.is_none())
        .scroll_source(if view.reaction.is_some() {
            egui::scroll_area::ScrollSource::NONE
        } else {
            Default::default()
        })
        .animated(false)
        .show(ui, |ui| {
            if placeholders > 0.0 {
                ui.multiply_opacity(1.0 - placeholders);
            }
            for (color, plain) in handle_colors(ui.visuals_mut()).into_iter().zip(plain) {
                *color = plain;
            }
            // Scroll while selecting near an edge. `scroll_with_delta` also
            // releases stick-to-bottom; setting the offset directly does not.
            let viewport = ui.clip_rect();
            ui.ctx().data_mut(|data| {
                data.insert_temp(transcript_span_id(&chat.id), viewport.y_range());
            });
            // A row lifted over the edit scrim keeps to the clear stretch
            // between the header and the composer, which sit under the scrim.
            let between = Rect::from_x_y_ranges(viewport.x_range(), bar_rect.y_range());
            let lifted_clip = viewport.intersect(between);
            // Where the transcript starts, so a row's place in it does not
            // depend on the offset.
            let content_top = ui.max_rect().top();
            content_top_drawn = Some(content_top);
            *app.selection_view.lock().unwrap_or_else(|p| p.into_inner()) = Some(viewport);
            if carried != 0.0 {
                ui.scroll_with_delta_animation(
                    vec2(0.0, carried),
                    egui::style::ScrollAnimation::none(),
                );
            }
            // What the pass before this redo scrolled, once it is painted.
            if let Some(scrolled) = ui
                .ctx()
                .data_mut(|data| data.remove_temp::<f32>(redo_scroll_id))
                .filter(|_| redo)
            {
                ui.scroll_with_delta_animation(
                    vec2(0.0, -scrolled),
                    egui::style::ScrollAnimation::none(),
                );
            }
            // Keep ordinary conversation-space clicks useful: after reading,
            // the next keystroke should go straight to the composer. Register
            // this before the message controls so text, links, media, and
            // selection interactions remain in front of the background.
            let background = ui.interact(
                viewport,
                ui.id().with(("message-background", &chat.id)),
                Sense::click(),
            );
            // Only a drag that has moved past a click, such as selecting
            // text, scrolls; a click near an edge does not.
            let held_inside = ui.input(|input| {
                input.pointer.primary_down()
                    && input.pointer.is_decidedly_dragging()
                    && input.pointer.press_origin().is_some_and(|origin| {
                        viewport.contains(origin) && origin.x < viewport.right() - 16.0
                    })
            });
            // A pass redone after rows above the view were first measured
            // has had this frame's step already, in the pass before it.
            if view.reaction.is_none()
                && held_inside
                && !redo
                && let Some(pointer) = ui.input(|input| input.pointer.latest_pos())
            {
                let delta = edge_scroll(pointer.y, viewport.top(), viewport.bottom());
                if delta != 0.0 {
                    if delta < 0.0 {
                        edge_scrolled_up = true;
                    }
                    key_scroll = None;
                    ui.scroll_with_delta_animation(
                        vec2(0.0, -delta),
                        egui::style::ScrollAnimation::none(),
                    );
                    ui.ctx().request_repaint();
                }
            }
            // A chat shorter than the view sits at its bottom, next to the
            // composer, as on WhatsApp: the space above it is what the
            // messages left free last frame.
            let natural_id = scroll_id.with("natural-height");
            let natural = ui.ctx().data(|data| data.get_temp::<f32>(natural_id));
            // The spacing after the filler is part of the space it takes.
            let filler = bottom_filler(viewport.height(), natural, ui.spacing().item_spacing.y);
            // While a button is held (a sweep, a text selection, a click),
            // the rows stay where the pointer found them: a sweep turns the
            // composer into the selection bar, and the view's new height
            // would otherwise move every row under the pointer.
            let filler_id = scroll_id.with("filler");
            // Named apart from `held` above, the album members still drawn
            // among their uploads. This one is only whether a button is down.
            let pointer_down = ui.input(|input| input.pointer.any_down());
            let filler = match ui.ctx().data(|data| data.get_temp::<f32>(filler_id)) {
                Some(kept) if pointer_down => kept,
                _ => filler,
            };
            ui.ctx()
                .data_mut(|data| data.insert_temp(filler_id, filler));
            if filler > 0.0 {
                ui.add_space(filler);
            }
            let side = if palette.bubbles == theme::BubbleStyle::Messages {
                MESSAGES_SIDE_MARGIN
            } else {
                WHATSAPP_SIDE_MARGIN
            };
            let measured = Frame::new()
                .inner_margin(Margin::symmetric(side, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y =
                        if palette.bubbles == theme::BubbleStyle::Nothing {
                            2.0
                        } else {
                            3.0
                        };
                    if under > 0.0 {
                        ui.add_space(under);
                    }
                    top_of_history(ui, &palette, &conversation, chat, &mut actions);
                    let mut previous: Option<&Message> = None;
                    let mut day_separator_top = f32::NEG_INFINITY;
                    // The pin notices still to place, in time order. Each one
                    // sits above the first message that came after it, so the
                    // row it belongs to carries its height.
                    let notices = pin_notices_in_time_order(view.pin_notices);
                    let mut placed = 0;
                    // Rows within a few viewports of the screen are laid out
                    // and their height remembered, so scrolling finds them
                    // measured before they show.
                    let margin = if matches!(pane, Pane::Passive | Pane::PopOut | Pane::Bubble) {
                        // Beside the chat being read, which asks the frames.
                        (viewport.height() * 1.5).max(400.0)
                    } else {
                        (viewport.height() * 3.0).max(600.0)
                    };
                    let last_outgoing = conversation.messages.iter().rposition(|message| {
                        message.from_me
                            && !held.contains(&message.id)
                            && !message.content.is_notice()
                            && !matches!(message.content, Content::Revoked)
                    });
                    for (message_index, message) in conversation.messages.iter().enumerate() {
                        let index = message_index;
                        let above = message_index
                            .checked_sub(1)
                            .map(|before| conversation.messages[before].id.as_str());
                        leaving_rows(ui, &view, &conversation.leaving, above, leaving_now);
                        // Drawn among its album's uploads for now.
                        if held.contains(&message.id) {
                            rows.insert(
                                message.id.clone(),
                                RowHeight {
                                    height: 0.0,
                                    pass: Some(pass),
                                },
                            );
                            continue;
                        }
                        // WhatsApp marks every item in a media album with the
                        // same parent id. Only its first item owns a row; the
                        // remaining consecutive items are painted in that row.
                        if selection.is_none()
                            && message_index > 0
                            && album_id(message).is_some()
                            && album_id(&conversation.messages[message_index - 1])
                                == album_id(message)
                            && conversation.messages[message_index - 1].from_me == message.from_me
                            && conversation.messages[message_index - 1].sender == message.sender
                            && crate::util::day_key(
                                conversation.messages[message_index - 1].timestamp,
                            ) == crate::util::day_key(message.timestamp)
                        {
                            rows.insert(
                                message.id.clone(),
                                RowHeight {
                                    height: 0.0,
                                    pass: Some(pass),
                                },
                            );
                            previous = Some(message);
                            continue;
                        }
                        let album = selection
                            .is_none()
                            .then(|| album_run(&conversation.messages, message_index))
                            .flatten();
                        let row_contains = |id: &str| {
                            message.id == id
                                || album.is_some_and(|items| items.iter().any(|item| item.id == id))
                        };
                        let row_is_anchor = view.anchor.is_some_and(row_contains);
                        let before = ui.cursor().top();
                        let new_day = previous.is_none_or(|previous| {
                            crate::util::day_key(previous.timestamp)
                                != crate::util::day_key(message.timestamp)
                        });
                        if new_day {
                            day_separator_top = before + 8.0;
                        }
                        // Where a pause ends, a line in the middle says when
                        // the messages under it began.
                        let time_line = !view.time_inside
                            && time_line_above(
                                previous.map(|previous| previous.timestamp),
                                message.timestamp,
                            );
                        if top_row.is_none() && before >= viewport.top() - 0.5 {
                            top_row = Some((message.id.clone(), before - content_top));
                        }
                        if let Some((id, was)) = &last_top_row
                            && *id == message.id
                        {
                            grew_above = before - content_top - was;
                        }
                        let here = notices_above(&notices[placed..], message.timestamp);
                        let known = rows.get(&message.id).copied();
                        let height = known.map_or_else(
                            || estimated_height(message, layout_width, new_day, time_line, here),
                            |row| row.height,
                        );
                        // A pass redone after the offset followed rows that
                        // grew keeps to the rows it laid out before (and any
                        // now on screen): measuring rows the shift brought
                        // into range would move the view once more.
                        let reach = if redo
                            && known
                                .and_then(|row| row.pass)
                                .is_none_or(|last| last + 1 != pass)
                        {
                            0.0
                        } else {
                            margin
                        };
                        let near = before + height >= viewport.top() - reach
                            && before <= viewport.bottom() + reach;
                        let members = album.unwrap_or(std::slice::from_ref(message));
                        if !lay_out_all
                            && !near
                            && !row_is_anchor
                            && !text_ends.holds(message_index, members)
                        {
                            // The body rect of a row that just left the
                            // layout marks where it last was, not where it is.
                            if known
                                .is_some_and(|row| row.pass.is_some_and(|last| last + 1 == pass))
                            {
                                let id = bubble_id(&chat.id, &message.id).with("body");
                                ui.ctx().data_mut(|data| data.remove::<Rect>(id));
                                for member in album.unwrap_or(std::slice::from_ref(message)) {
                                    forget_bubble(ui.ctx(), &chat.id, &member.id);
                                }
                            }
                            ui.add_space(height);
                            if known.is_none() {
                                rows.insert(message.id.clone(), RowHeight { height, pass: None });
                            }
                            previous = Some(message);
                            continue;
                        }
                        // A row laid out again after a skip still has the
                        // rect it last had on screen, where other rows are
                        // now. The bubble registers its click targets from
                        // it, so drop it rather than let it take their clicks.
                        if known.is_none_or(|row| row.pass.is_none_or(|last| last + 1 < pass)) {
                            let id = bubble_id(&chat.id, &message.id).with("rect");
                            ui.ctx().data_mut(|data| data.remove::<Rect>(id));
                        }
                        if sweep.is_some() {
                            first_row.get_or_insert(message.id.as_str());
                            if sweep_pointer.is_some_and(|pointer| pointer.y >= before) {
                                swept_to = Some(message.id.as_str());
                            }
                        }
                        // The row is laid out where its spring has it, its
                        // slot where it belongs, so clicks land on what is
                        // drawn. Always in a row of its own, so its widgets
                        // keep their ids whether it springs or not.
                        let row_shift =
                            row_shifts.get(&message.id).copied().unwrap_or(0.0) + stretch;
                        // The message edited in its bubble goes on the layer
                        // above the scrim the rest of the chat recedes under.
                        let lifted = edited.as_ref().is_some_and(|id| *id == message.id);
                        let outer = &mut *ui;
                        let mut row_ui = outer.new_child(
                            egui::UiBuilder::new()
                                .max_rect(
                                    outer
                                        .available_rect_before_wrap()
                                        .translate(vec2(0.0, row_shift)),
                                )
                                .layout(*outer.layout())
                                .layer_id(if lifted {
                                    lifted_layer
                                } else {
                                    outer.layer_id()
                                }),
                        );
                        if lifted {
                            row_ui.set_clip_rect(lifted_clip);
                        }
                        let ui = &mut row_ui;
                        if new_day && palette.bubbles == theme::BubbleStyle::Messages {
                            separator(
                                ui,
                                &palette,
                                app.locale,
                                message.timestamp,
                                !view.time_inside,
                            );
                        } else if new_day {
                            // The day and the time its first message came,
                            // on one line. With every bubble saying its own
                            // time, the day alone.
                            let label = if view.time_inside {
                                crate::util::day_label(app.locale, message.timestamp)
                            } else {
                                crate::util::separator_stamp(app.locale, message.timestamp)
                            };
                            ui.add_space(crate::theme::SPACE_S);
                            ui.vertical_centered(|ui| {
                                widgets::date_chip(ui, &palette, &label);
                            });
                            ui.add_space(crate::theme::SPACE_S);
                        }
                        for _ in 0..here {
                            let Some(notice) = notices.get(placed) else {
                                break;
                            };
                            pin_notice(ui, &palette, view.locale, view.names_or, notice);
                            placed += 1;
                        }
                        if let Some((id, count, placed)) = &divider
                            && row_contains(id)
                        {
                            ui.add_space(8.0);
                            let label = crate::i18n::ngettext(
                                app.locale,
                                "{} unread message",
                                "{} unread messages",
                                *count,
                            )
                            .replace("{}", &count.to_string());
                            let response = ui
                                .vertical_centered(|ui| widgets::chip(ui, &palette, &label))
                                .inner;
                            if !placed && view.anchor.is_none() {
                                // Clear of the header that may lie over the top.
                                ui.scroll_to_rect(
                                    response.rect.with_min_y(response.rect.top() - under),
                                    Some(Align::Min),
                                );
                                divider_placed = true;
                            }
                            ui.add_space(crate::theme::SPACE_XS);
                        }
                        let show_sender = shows_sender_pictures(chat)
                            && !message.from_me
                            && (new_day
                                || previous.is_none_or(|previous| {
                                    previous.sender != message.sender
                                        || previous.from_me
                                        || apart_for_a_quote(&palette, previous, message)
                                }));
                        // The first message of a run from one side, as the
                        // phone draws it: a little apart, with a tail.
                        let first_in_run = new_day
                            || previous
                                .is_none_or(|previous| !same_run(&palette, previous, message));
                        let last_in_run = last_of_run(&palette, &conversation.messages, index);
                        let last_outgoing_row = last_outgoing.is_some_and(|last| {
                            last == message_index
                                || album.is_some_and(|members| {
                                    members.iter().any(|member| {
                                        conversation
                                            .messages
                                            .get(last)
                                            .is_some_and(|latest| latest.id == member.id)
                                    })
                                })
                        });
                        // Messages hangs its tail under a run's last bubble.
                        // The sender's picture: beside the first message of a
                        // run in WhatsApp's style, beside the last in Messages
                        // and Nothing.
                        let show_avatar = if matches!(
                            palette.bubbles,
                            theme::BubbleStyle::Messages | theme::BubbleStyle::Nothing
                        ) {
                            shows_sender_pictures(chat) && !message.from_me && last_in_run
                        } else {
                            show_sender
                        };
                        let tailed = if palette.bubbles == theme::BubbleStyle::Messages {
                            last_in_run
                        } else {
                            first_in_run
                        };
                        if time_line && !new_day {
                            time_line_row(ui, &palette, app.locale, message.timestamp);
                        } else if first_in_run && !new_day && previous.is_some() {
                            ui.add_space(run_gap(&palette));
                        }
                        let shows_time = uploads.is_empty()
                            && message_says_time(
                                &conversation.messages,
                                message_index,
                                members.len(),
                                previous.map(|previous| previous.timestamp),
                            );
                        let flash = jump
                            .as_ref()
                            .filter(|jump| row_contains(&jump.message))
                            .map(|_| (ui.painter().add(egui::Shape::Noop), ui.cursor().top()));
                        // While selecting, every row gains a check box in a
                        // column on the left and a band behind it, as in
                        // WhatsApp Web, painted under the row once its height
                        // is known. They stay a moment as a selection ends,
                        // on their way out.
                        let band = (selection.is_some() || selection_leaving)
                            .then(|| (ui.painter().add(egui::Shape::Noop), ui.cursor().top()));
                        let row_start = super::swipe::mark(ui);
                        let response = if selection.is_some() {
                            ui.horizontal_top(|ui| {
                                ui.add_space(SELECT_GUTTER);
                                ui.vertical(|ui| {
                                    bubble(
                                        ui,
                                        &view,
                                        message,
                                        album,
                                        RunPlace {
                                            show_sender,
                                            show_avatar,
                                            tailed,
                                            first_in_run,
                                            last_in_run,
                                            last_outgoing: last_outgoing_row,
                                            shows_time,
                                        },
                                        reduce_motion,
                                        &mut actions,
                                    )
                                })
                                .inner
                            })
                            .inner
                        } else {
                            bubble(
                                ui,
                                &view,
                                message,
                                album,
                                RunPlace {
                                    show_sender,
                                    show_avatar,
                                    tailed,
                                    first_in_run,
                                    last_in_run,
                                    last_outgoing: last_outgoing_row,
                                    shows_time,
                                },
                                reduce_motion,
                                &mut actions,
                            )
                        };
                        // As the check column comes in or leaves, a row it
                        // moves is laid out at once where it goes and drawn
                        // sliding there from where it was, so no text is laid
                        // out again at a width that changes every frame.
                        let column_shift = select_motion.row_shift(view.on_right(message));
                        if column_shift != 0.0 {
                            let layer = ui.layer_id();
                            ui.ctx().graphics_mut(|graphics| {
                                let list = graphics.entry(layer);
                                for index in row_start.0..list.next_idx().0 {
                                    list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                                        clipped.shape.translate(vec2(column_shift, 0.0));
                                    });
                                }
                            });
                        }
                        if let Some((slot, top)) = flash {
                            if row_is_anchor && response.is_some() && !jump_glides {
                                jump_since.set(Some(time));
                            }
                            let strength = jump_since
                                .get()
                                .map_or(0.0, |since| JumpHighlight::strength(time - since));
                            if strength > 0.0 {
                                // Behind the row, across the whole message
                                // view, like WhatsApp's.
                                let band = Rect::from_x_y_ranges(
                                    viewport.x_range(),
                                    top - 3.0..=ui.min_rect().bottom() + 3.0,
                                );
                                ui.painter().set(
                                    slot,
                                    egui::Shape::rect_filled(
                                        band,
                                        0.0,
                                        palette.accent.gamma_multiply(0.22 * strength),
                                    ),
                                );
                            }
                            if jump_since.get().is_some() {
                                crate::motion::request_frame(ui.ctx());
                            }
                        }
                        if let (Some(selected), Some(response), Some((slot, top))) =
                            (&selection, &response, band)
                        {
                            let checked = selected.contains(&message.id);
                            let selectable = crate::app::can_select(&message.content);
                            // While selecting, a click anywhere on the row picks
                            // the message: its check box, text, links and media,
                            // and the strip beside it, from one edge of the view
                            // to the other (#241). Registered after the row, so
                            // it takes those clicks, and drags, which sweep
                            // messages rather than text (#246).
                            // Half the gap to each neighbour, so the space
                            // between rows picks one of them too.
                            let row = Rect::from_x_y_ranges(
                                viewport.x_range(),
                                top..=ui.min_rect().bottom(),
                            )
                            .expand2(vec2(0.0, ui.spacing().item_spacing.y / 2.0));
                            let pick = ui.interact(
                                row,
                                bubble_id(&chat.id, &message.id).with("pick"),
                                if selectable {
                                    Sense::click_and_drag()
                                } else {
                                    Sense::hover()
                                },
                            );
                            // The band fades in as the row joins the
                            // selection and out as it leaves.
                            let tick = select_motion.tick(&message.id, checked, time);
                            let opacity = select_motion.opacity;
                            let fill = if tick > 0.0 {
                                palette.accent.gamma_multiply(0.16 * tick * opacity)
                            } else if pick.hovered() {
                                palette.text.gamma_multiply(0.05 * opacity)
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter()
                                .set(slot, egui::Shape::rect_filled(row, 0.0, fill));
                            // Beside the bubble as drawn this frame: the
                            // response carries the rect it had the frame before.
                            let drawn = ui
                                .ctx()
                                .data(|data| {
                                    data.get_temp::<Rect>(
                                        bubble_id(&chat.id, &message.id).with("rect"),
                                    )
                                })
                                .unwrap_or(response.rect);
                            // In from the left edge as the selection starts.
                            let left = ui.max_rect().left();
                            let check = select_motion.check_rect(left, drawn.center().y);
                            // Only forwardable messages get a box.
                            if selectable {
                                select_box(
                                    ui,
                                    &palette,
                                    check,
                                    tick,
                                    select_motion.pop(&message.id, time),
                                    select_motion.opacity,
                                );
                                if pick.has_focus()
                                    && ui.ctx().data(|data| {
                                        data.get_temp::<bool>(theme::keyboard_focus_id())
                                            .unwrap_or(false)
                                    })
                                {
                                    keyboard_navigation.set(true);
                                }
                                theme::reveal_focus(&pick);
                                theme::focus_outline(ui, pick.id, check.expand(3.0), 4.0);
                                pick.widget_info(|| {
                                    let sender = if message.from_me {
                                        crate::i18n::gettext(view.locale, "You").into_owned()
                                    } else {
                                        (view.names_or)(
                                            &message.sender,
                                            message.sender_name.as_deref(),
                                        )
                                    };
                                    let summary: String = message
                                        .content
                                        .summary_in(view.locale)
                                        .chars()
                                        .take(120)
                                        .collect();
                                    let label = crate::i18n::gettext(
                                        view.locale,
                                        "Select message from {sender}, {time}: {summary}",
                                    )
                                    .replace("{sender}", &sender)
                                    .replace(
                                        "{time}",
                                        &crate::util::moment_stamp(view.locale, message.timestamp),
                                    )
                                    .replace("{summary}", &summary);
                                    egui::WidgetInfo::selected(
                                        egui::WidgetType::Checkbox,
                                        pick.enabled(),
                                        checked,
                                        label,
                                    )
                                });
                                #[cfg(any(test, feature = "demo"))]
                                ui.ctx().data_mut(|data| {
                                    data.insert_temp(
                                        bubble_id(&chat.id, &message.id).with("check"),
                                        check,
                                    );
                                });
                            }
                            if pick.drag_started() {
                                actions.push(Action::SweepMessages {
                                    anchor: message.id.clone(),
                                    to: message.id.clone(),
                                });
                            }
                            let keyboard_clicked = (pick.clicked() && pick.has_focus()
                                || response.clicked() && response.has_focus())
                                && ui.input(|input| {
                                    input.raw.events.iter().any(|event| {
                                        matches!(
                                            event,
                                            egui::Event::Key {
                                                key: egui::Key::Enter,
                                                pressed: true,
                                                ..
                                            }
                                        )
                                    })
                                });
                            theme::focus_outline(ui, response.id, check.expand(3.0), 4.0);
                            let popup = egui::Popup::menu(&pick)
                                .open_memory(if pick.secondary_clicked() || keyboard_clicked {
                                    Some(egui::SetOpenCommand::Bool(true))
                                } else {
                                    None
                                })
                                .frame(widgets::menu_frame(&palette));
                            let popup = if keyboard_clicked {
                                popup.at_position(row.left_top() + vec2(12.0, 8.0))
                            } else {
                                popup.at_pointer_fixed()
                            };
                            popup.show_frosted(ui.ctx(), |ui| {
                                selection_menu(
                                    ui,
                                    &view,
                                    &conversation.messages,
                                    selected,
                                    &mut actions,
                                );
                            });
                            if selectable
                                && !keyboard_clicked
                                && (response.clicked() || pick.clicked())
                            {
                                let shift = ui.input(|input| input.modifiers.shift);
                                actions.push(if shift {
                                    Action::SelectRange(message.id.clone())
                                } else {
                                    Action::ToggleSelected(message.id.clone())
                                });
                            }
                        } else if let Some(response) = &response
                            && response.clicked()
                            && ui.input(|input| input.modifiers.command)
                            && crate::app::can_select(&message.content)
                        {
                            // Ctrl-click (Command-click on macOS) starts a selection.
                            actions.push(Action::SelectMessage(message.id.clone()));
                        }
                        // A selection just ended: its bands and check boxes
                        // fade and slide out the way they came. Only paint,
                        // so the rows take clicks as they do at rest.
                        if selection.is_none()
                            && let (Some(response), Some((slot, top))) = (&response, band)
                        {
                            let ticked = select_motion.ticked.contains(&message.id);
                            let tick = select_motion.tick(&message.id, ticked, time);
                            if tick > 0.0 {
                                let row = Rect::from_x_y_ranges(
                                    viewport.x_range(),
                                    top..=ui.min_rect().bottom(),
                                )
                                .expand2(vec2(0.0, ui.spacing().item_spacing.y / 2.0));
                                let alpha = 0.16 * tick * select_motion.opacity;
                                let fill = palette.accent.gamma_multiply(alpha);
                                ui.painter()
                                    .set(slot, egui::Shape::rect_filled(row, 0.0, fill));
                            }
                            if crate::app::can_select(&message.content) {
                                let drawn = ui
                                    .ctx()
                                    .data(|data| {
                                        data.get_temp::<Rect>(
                                            bubble_id(&chat.id, &message.id).with("rect"),
                                        )
                                    })
                                    .unwrap_or(response.rect);
                                let left = ui.max_rect().left();
                                let check = select_motion.check_rect(left, drawn.center().y);
                                select_box(
                                    ui,
                                    &palette,
                                    check,
                                    tick,
                                    select_motion.pop(&message.id, time),
                                    select_motion.opacity,
                                );
                            }
                        }
                        if let Some(response) = response
                            && row_is_anchor
                        {
                            if jump_glides {
                                let state = ui
                                    .ctx()
                                    .data(|data| data.get_temp::<(f64, f32)>(jump_scroll_id));
                                // Rows are laid out in full while the anchor
                                // is set, so the distance is exact.
                                let distance = response.rect.center().y - viewport.center().y;
                                let interrupted = wheel_over_list
                                    || carried != 0.0
                                    || ui.input(|input| {
                                        (input.pointer.is_decidedly_dragging()
                                            && input
                                                .pointer
                                                .press_origin()
                                                .is_some_and(|origin| viewport.contains(origin)))
                                            || input.events.iter().any(|event| {
                                                matches!(
                                                    event,
                                                    egui::Event::Key { pressed: true, .. }
                                                )
                                            })
                                    });
                                match state {
                                    None => {
                                        let (instant, _) = jump_plan(distance, viewport.height());
                                        if instant != 0.0 {
                                            ui.scroll_with_delta_animation(
                                                vec2(0.0, -instant),
                                                egui::style::ScrollAnimation::none(),
                                            );
                                        }
                                        ui.ctx().data_mut(|data| {
                                            data.insert_temp(jump_scroll_id, (time, 0.0_f32))
                                        });
                                        jump_moving.set(true);
                                        ui.ctx().request_repaint();
                                    }
                                    Some(_) if interrupted => {
                                        ui.ctx().data_mut(|data| {
                                            data.remove_temp::<(f64, f32)>(jump_scroll_id)
                                        });
                                        jump_since.set(Some(time));
                                        anchored = true;
                                    }
                                    Some((start, done)) => {
                                        let raw = ((time - start) as f32 / JUMP_SCROLL_SECONDS)
                                            .clamp(0.0, 1.0);
                                        let eased = ease_out_strong(raw);
                                        let share = if eased >= 1.0 {
                                            1.0
                                        } else {
                                            ((eased - done) / (1.0 - done)).clamp(0.0, 1.0)
                                        };
                                        ui.scroll_with_delta_animation(
                                            vec2(0.0, -distance * share),
                                            egui::style::ScrollAnimation::none(),
                                        );
                                        if raw >= 1.0 {
                                            ui.ctx().data_mut(|data| {
                                                data.remove_temp::<(f64, f32)>(jump_scroll_id)
                                            });
                                            jump_since.set(Some(time));
                                            anchored = true;
                                        } else {
                                            ui.ctx().data_mut(|data| {
                                                data.insert_temp(
                                                    jump_scroll_id,
                                                    (start, eased.max(done)),
                                                )
                                            });
                                            jump_moving.set(true);
                                            ui.ctx().request_repaint();
                                        }
                                    }
                                }
                            } else {
                                response.scroll_to_me(Some(Align::Center));
                                anchored = true;
                            }
                        }
                        let drawn_bottom = ui.min_rect().bottom() - row_shift;
                        let row_end = ui.cursor().top() - row_shift;
                        let ui = outer;
                        ui.add_space((row_end - ui.cursor().top()).max(0.0));
                        let measured = ui.cursor().top() - before;
                        if springs_calm.allows_springs()
                            && before + measured >= viewport.top() - viewport.height()
                            && before <= viewport.bottom() + viewport.height()
                        {
                            laid_rows.push(super::scroll_springs::Laid {
                                id: message.id.clone(),
                                top: before - content_top,
                                bottom: drawn_bottom - content_top,
                            });
                        }
                        if visible_day.is_none()
                            && before + measured > viewport.top()
                            && before < viewport.bottom()
                        {
                            visible_day = Some((message.timestamp, day_separator_top));
                        }
                        text_ends.laid_out(
                            members,
                            before + measured >= viewport.top() - margin
                                && before <= viewport.bottom() + margin,
                        );
                        rows.insert(
                            message.id.clone(),
                            RowHeight {
                                height: measured,
                                pass: Some(pass),
                            },
                        );
                        previous = Some(message);
                    }
                    let newest = conversation
                        .messages
                        .last()
                        .map(|message| message.id.as_str());
                    leaving_rows(ui, &view, &conversation.leaving, newest, leaving_now);
                    if let Some((anchor, to)) = &sweep
                        && let Some(row) = swept_to.or(first_row)
                        && row != to
                    {
                        actions.push(Action::SweepMessages {
                            anchor: anchor.clone(),
                            to: row.to_owned(),
                        });
                    }
                    // A pin made after the newest message keeps its notice at
                    // the end of the transcript.
                    for notice in &notices[placed..] {
                        pin_notice(ui, &palette, view.locale, view.names_or, notice);
                    }
                    // A chat bubble's card is narrower than the chat, and
                    // sends nothing from the composer's strip.
                    if pane != Pane::Bubble {
                        note_own_bubble_width(ui, &palette, &chat.id);
                    }
                    // Each flies only in the window it was sent from, while
                    // that window is in front: a bubble's card is a window
                    // of its own.
                    let front = if pane == Pane::Bubble {
                        ui.input(|input| input.viewport().focused.unwrap_or(false))
                    } else {
                        view.animate
                    };
                    let fly = front && !reduce_motion;
                    let names = view.mention_names;
                    let inside = view.time_inside;
                    let last_visible = conversation
                        .messages
                        .iter()
                        .rev()
                        .find(|message| !held.contains(&message.id));
                    let lead_gap = last_visible.is_some_and(|message| {
                        !(message.from_me && !message.content.is_notice())
                            && crate::util::day_key(message.timestamp) == crate::util::day_key(now)
                            && (inside || !time_line_above(Some(message.timestamp), now))
                    });
                    let reserve_under_time = !inside
                        && !time_line_above(last_visible.map(|message| message.timestamp), now);
                    if let Some(upload) = upload_rows(
                        ui,
                        &uploads,
                        UploadRows {
                            palette: &palette,
                            names,
                            footer: inside,
                            fly,
                            locale: view.locale,
                            rows: Some(&row_tops),
                            lead_gap,
                            reserve_under_time,
                        },
                    ) {
                        actions.push(Action::CancelUpload {
                            chat: chat.id.clone(),
                            upload,
                        });
                    }
                    if !typing.is_empty() {
                        typing_start.set(Some(super::swipe::mark(ui)));
                        typing_indicator(ui, &view, &typing);
                    }
                    // Room to scroll the last message clear of a composer
                    // that floats over the list's end.
                    ui.add_space((over - 4.0).max(0.0));
                    // An explicit jump (Ctrl+End, or the return-to-bottom
                    // button) wins over a message bubble's retained keyboard
                    // focus; other triggers still defer to it, so an
                    // automatic pin does not pull the view away from what a
                    // keyboard-navigating reader is looking at.
                    if scroll_to_bottom
                        && (scroll_forced || !keyboard_navigation.get())
                        && view.reaction.is_none()
                    {
                        ui.scroll_to_rect_animation(
                            Rect::from_min_size(ui.cursor().min, Vec2::ZERO),
                            None,
                            egui::style::ScrollAnimation::none(),
                        );
                        pinned = true;
                    }
                })
                .response
                .rect
                .height();
            if natural.is_none_or(|natural| (natural - measured).abs() > 0.5) {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(natural_id, measured));
                ui.ctx().request_repaint();
            }
            if background.clicked() {
                actions.push(Action::FocusComposer);
            }
            // A keyboard PgUp/PgDn/Home/End scroll moves by the next slice of
            // its eased distance each frame, as an instant scroll: relative
            // steps compose with the row-height compensation below, and
            // `scroll_with_delta` releases stick-to-bottom like edge-scroll
            // above. An instant jump to the end this frame wins over it.
            if pinned {
                key_scroll = None;
            } else if let Some(kind) = pending_scroll
                && view.reaction.is_none()
            {
                // A repeated page key adds a page to the distance left, so a
                // held key keeps moving; anything else starts over.
                let page = match kind {
                    Scroll::PageUp => viewport.height() * 0.9,
                    Scroll::PageDown => -(viewport.height() * 0.9),
                    Scroll::Top | Scroll::Bottom => 0.0,
                };
                let left = key_scroll
                    .filter(|scroll| scroll.kind == kind)
                    .map_or(0.0, |scroll| scroll.remaining);
                key_scroll = Some(KeyScroll::new(kind, left + page, key_start, key_duration));
            }
            if let Some(scroll) = &mut key_scroll {
                let fraction = scroll.advance(time);
                let step = match scroll.kind {
                    Scroll::PageUp | Scroll::PageDown => {
                        let step = scroll.remaining * fraction;
                        scroll.remaining -= step;
                        step
                    }
                    Scroll::Top => offset * fraction,
                    // Measured again every frame, so messages that arrive
                    // on the way are included.
                    Scroll::Bottom => {
                        -(ui.min_rect().bottom() - viewport.bottom()).max(0.0) * fraction
                    }
                };
                ui.scroll_with_delta_animation(
                    vec2(0.0, step),
                    egui::style::ScrollAnimation::none(),
                );
                ui.ctx().request_repaint();
            }
        });
    for (color, plain) in handle_colors(ui.visuals_mut()).into_iter().zip(plain) {
        *color = plain;
    }
    // A row lifted over the edit scrim rises with the rows around it.
    let mut glided = vec![(layer, first_shape)];
    if edited.is_some() {
        glided.push((lifted_layer, egui::layers::ShapeIdx(0)));
    }
    glide_new_message(
        ui,
        &chat.id,
        newest,
        &output,
        &glided,
        &row_tops.borrow(),
        typing_start.get(),
    );
    app.scroll_route.place(scroll_pane, output.inner_rect);
    sticky_date(ui, &palette, app.locale, chat, &output, visible_day, under);
    let at_bottom =
        output.state.offset.y + output.inner_rect.height() >= output.content_size.y - BOTTOM_SLACK;
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            scroll_metrics_id(&chat.id),
            (output.state.offset.y, output.inner_rect.height()),
        );
    });
    // Keep the view at the end while initial content expands, until the user
    // scrolls with the wheel, trackpad, or scrollbar.
    let bar = Rect::from_min_max(
        pos2(output.inner_rect.right() - 16.0, output.inner_rect.top()),
        output.inner_rect.right_bottom(),
    );
    let reader_scrolled = wheel_over_list
        || carried != 0.0
        || ui.input(|input| {
            input.pointer.primary_down()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| bar.contains(pos))
        });
    // The reader's own scroll this frame pushes the rows when the next frame
    // draws them at the new offset, against the scroll and more the further
    // they are from the pointer. A redone pass already had this frame's.
    // Off (`RIPPLE_ON_SCROLL`): messages stay put while scrolling, and only
    // the list's bottom-out stretch moves them (`overscroll`).
    if super::scroll_springs::RIPPLE_ON_SCROLL && springs_calm.allows_springs() {
        let moved = super::scroll_springs::Moved {
            by_reader: reader_scrolled,
            by_app: pinned
                || key_scroll.is_some()
                || jump_moving.get()
                || first_show
                || divider_placed,
        };
        let delta = moved.push(output.state.offset.y - offset);
        if !redo
            && delta != 0.0
            && let Some(content_top) = content_top_drawn
        {
            let viewport = output.inner_rect;
            let pointer = ui
                .input(|input| input.pointer.latest_pos())
                .map_or(viewport.center().y, |pointer| {
                    pointer.y.clamp(viewport.top(), viewport.bottom())
                });
            springs.scrolled(delta, pointer - content_top);
        }
        springs.finish(laid_rows);
        if springs.moving() {
            crate::motion::request_frame(ui.ctx());
        }
    }
    springs.store(ui.ctx(), &chat.id);
    overscroll.set_edges(super::overscroll::Edges::of(
        output.state.offset.y,
        output.inner_rect.height(),
        output.content_size.y,
    ));
    if overscroll.moving() {
        crate::motion::request_frame(ui.ctx());
    }
    overscroll.store(ui.ctx(), &chat.id);
    let complete = conversation.complete;
    let loading = conversation.loading_older;
    let fetching = conversation.fetching_phone;
    let fetching_explicit = conversation.phone_explicit;
    let exhausted = conversation.phone_exhausted;
    conversation.rows = rows;
    conversation.top_row = top_row;
    conversation.text_ends = text_ends.finish(ui.ctx());
    // Keep the rows on screen where they were when rows above them changed
    // height or arrived, unless this frame scrolled on purpose (to the end, a
    // jump, or the divider) or sticks to the end, where egui keeps the offset
    // anyway.
    // Home targets an absolute offset (0), so it is skipped while Home
    // scrolls, rather than pushing the offset away from the top; PgUp/PgDn
    // steps are relative and still get it. The pass is redone at the new
    // offset, so the shift never shows.
    if grew_above.abs() >= 0.5
        && !lay_out_all
        && !jump_in_flight
        && !scroll_to_bottom
        && !at_bottom
        && key_scroll.is_none_or(|scroll| scroll.kind != Scroll::Top)
    {
        ui.ctx()
            .request_discard("transcript rows above the viewport changed height");
        let mut state = output.state;
        if ui.ctx().will_discard() {
            // The redo paints where this pass did, moved by the shift alone,
            // and scrolls by what this pass scrolled only after painting, as
            // every frame does. Started from the scrolled offset, it would
            // paint this frame's scroll at once and the next frame's not at
            // all: a stutter each time a row was measured mid-scroll.
            let scrolled = state.offset.y - offset;
            state.offset.y = (offset + grew_above).max(0.0);
            ui.ctx()
                .data_mut(|data| data.insert_temp(redo_scroll_id, scrolled));
        } else {
            state.offset.y = (state.offset.y + grew_above).max(0.0);
        }
        state.store(ui.ctx(), output.id);
    }
    // A jump to the end moves the offset only after the rows were painted at
    // the old one. On a chat's first showing that is the top of its first
    // page, which would flash for a frame before the end; redo the pass at
    // the end instead.
    if first_show && pinned && !redo && (output.state.offset.y - offset).abs() >= 0.5 {
        ui.ctx().request_discard("scrolled to the end");
    }
    if reader_scrolled {
        key_scroll = None;
    }
    if let Some(scroll) = key_scroll
        && scroll.done()
    {
        key_scroll = None;
        if scroll.kind == Scroll::Bottom {
            // Keep later messages pinned, as Ctrl+End already does.
            app.scroll_to_bottom = true;
        }
    }
    conversation.key_scroll = key_scroll;
    app.conversations
        .insert(chat.id.clone(), std::mem::take(&mut conversation));
    // Fixed to the message it first found, whatever arrives after it.
    if let Some(divider) = app
        .unread_divider
        .as_mut()
        .filter(|divider| divider.chat == chat.id && divider.first.is_none())
    {
        divider.first = divider_first;
    }
    // Scrolling down to the end reads what the divider marked.
    if at_bottom
        && !app.at_bottom
        && app
            .unread_divider
            .as_ref()
            .is_some_and(|divider| divider.chat == chat.id && divider.placed)
    {
        app.unread_divider = None;
    }
    app.at_bottom = at_bottom;
    if app.scroll_to_bottom && (reader_scrolled || (keyboard_navigation.get() && !scroll_forced)) {
        app.scroll_to_bottom = false;
    }
    if divider_placed {
        if let Some(divider) = app
            .unread_divider
            .as_mut()
            .filter(|divider| divider.chat == chat.id)
        {
            divider.placed = true;
        }
        app.scroll_to_bottom = false;
    }
    if let Some(jump) = &mut app.jump_highlight
        && jump.chat == chat.id
    {
        jump.since = jump_since.get();
        if jump
            .since
            .is_some_and(|since| time - since > JumpHighlight::DURATION)
        {
            app.jump_highlight = None;
        }
    }
    if jump_moving.get()
        && let Some(divider) = app
            .unread_divider
            .as_mut()
            .filter(|divider| divider.chat == chat.id)
    {
        divider.placed = true;
    }
    if anchored {
        app.scroll_anchor = None;
        // The message the reader jumped to wins over the unread divider,
        // which would otherwise scroll away from it on the next frame.
        if let Some(divider) = app
            .unread_divider
            .as_mut()
            .filter(|divider| divider.chat == chat.id)
        {
            divider.placed = true;
        }
    } else if let Some(anchor) = app.scroll_anchor.clone()
        && !loading
        && !fetching
        && !app
            .conversations
            .get(&chat.id)
            .is_some_and(|c| c.message(&anchor).is_some())
        && app
            .conversations
            .get(&chat.id)
            .is_none_or(|c| c.complete || !c.messages.is_empty())
    {
        // Keep the anchor when the first page is still loading. Event::Messages
        // will request it again.
        app.scroll_anchor = None;
    }
    // At the top, load more from the archive and then the phone. Short chats
    // request more immediately.
    let fits = output.content_size.y <= output.inner_rect.height() + 1.0;
    let near_top = output.state.offset.y < 80.0;
    // Only a transcript the reader scrolled up through is their ask; a short
    // chat, or one still on its way to the end, is not.
    let explicit = near_top && !fits && !scroll_to_bottom;
    // A reader reaching the top while an automatic request waits claims it.
    let claim = fetching && explicit && !fetching_explicit;
    if (near_top || fits)
        && ((!complete && !loading) || (complete && (!fetching || claim) && !exhausted))
    {
        actions.push(Action::LoadOlder {
            chat: chat.id.clone(),
            explicit,
        });
    }
    super::skeleton::transcript(
        ui.ctx(),
        &ui.painter_at(bar_rect),
        &palette,
        bar_rect,
        placeholders,
    );
    swipe_chat(app, ui, chat, output.inner_rect, &mut actions);
    app.actions.extend(actions);
    if edge_scrolled_up {
        // Scrolling up releases stick-to-bottom.
        app.scroll_to_bottom = false;
    }
    // Show a return-to-bottom button while reading older messages.
    // It scales and fades in and out, as the other floating controls do.
    let appear = theme::animate(
        ui.ctx(),
        ui.id().with("to-bottom"),
        !at_bottom,
        theme::MOTION_QUICK,
    );
    if appear > 0.0 {
        let rect = output.inner_rect;
        let center = pos2(rect.right() - 34.0, rect.bottom() - over - 34.0);
        let button = Rect::from_center_size(center, Vec2::splat(40.0 * (0.7 + 0.3 * appear)));
        // On a layer above the messages, as the header and composer are,
        // so its glass joins theirs on the sheet (see [`super::glass`]).
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .layer_id(egui::LayerId::new(
                    egui::Order::Middle,
                    ui.id().with("to-bottom-layer"),
                ))
                .max_rect(button)
                .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
        );
        child.multiply_opacity(appear);
        let unread = app.chat(&chat.id).map_or(0, |chat| chat.unread);
        // Frosted over the messages it floats on; solid while Blur is off.
        child
            .painter()
            .add(super::glass::sheet_rounded(button, 20.0));
        if theme::circle_button(
            &mut child,
            Icon::ArrowDown,
            button.width(),
            palette.frosted(palette.overlay),
            palette.surface_hover,
            palette.text,
            "Newest message",
        )
        .clicked()
        {
            app.actions.push(Action::ScrollToBottom);
        }
        // On the button's layer, so the button does not cover it.
        if unread > 0 {
            widgets::badge(
                &child,
                &palette,
                pos2(center.x + 14.0, center.y - 16.0),
                unread,
                false,
            );
        }
    }
}

/// The disc behind a message's react or reply button: opaque, so the chat's
/// wallpaper does not show through, and flat like a bubble.
fn floating_circle(ui: &egui::Ui, palette: &Palette, rect: Rect, hovered: bool, opacity: f32) {
    // The react disc on a dark WhatsApp chat is this grey, not the menu colour.
    let fill = if palette.whatsapp && palette.dark && !hovered {
        Color32::from_rgb(0x75, 0x77, 0x78)
    } else if hovered {
        palette.surface_hover
    } else {
        palette.overlay
    };
    ui.painter().circle_filled(
        rect.center(),
        rect.width() / 2.0,
        fill.gamma_multiply(opacity),
    );
}

/// How much of the transcript's placeholders shows, 0 to 1: they come in
/// once the chat's first page has taken longer than
/// [`super::skeleton::TRANSCRIPT_DELAY`] and leave when it lands, on the
/// panel's motion.
fn transcript_placeholders(ctx: &egui::Context, chat: &str, conversation: &Conversation) -> f32 {
    let waiting = conversation.messages.is_empty() && !conversation.complete;
    let since = egui::Id::new(("transcript-waiting", chat));
    let due = if waiting {
        let now = ctx.input(|input| input.time);
        let started = ctx.data_mut(|data| *data.get_temp_mut_or(since, now));
        let left = super::skeleton::TRANSCRIPT_DELAY - (now - started);
        if left > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(left));
        }
        left <= 0.0
    } else {
        ctx.data_mut(|data| data.remove::<f64>(since));
        false
    };
    theme::animate(
        ctx,
        egui::Id::new(("transcript-placeholders", chat)),
        due,
        theme::MOTION_PANEL,
    )
}

/// Loading state above the oldest visible message.
fn top_of_history(
    ui: &mut egui::Ui,
    palette: &Palette,
    conversation: &Conversation,
    _chat: &Chat,
    _actions: &mut [Action],
) {
    ui.vertical_centered(|ui| {
        if !conversation.complete {
            if conversation.loading_older {
                theme::spinner(ui, 18.0, palette.accent);
            } else {
                ui.add_space(16.0);
            }
        } else if conversation.fetching_phone {
            ui.horizontal(|ui| {
                let width = 260.0;
                ui.add_space((ui.available_width() - width).max(0.0) / 2.0);
                theme::spinner(ui, 16.0, palette.accent);
                theme::text(
                    ui,
                    "Loading older messages from your phone…",
                    theme::regular(theme::TEXT_CAPTION),
                    palette.secondary,
                );
            });
        } else if conversation.messages.is_empty() {
            ui.add_space(crate::theme::SPACE_XXL);
            if conversation.fetching_phone {
                widgets::chip(ui, palette, "Loading messages from your phone…");
            } else {
                widgets::chip(ui, palette, "No messages here yet");
            }
        } else {
            ui.add_space(8.0);
        }
    });
}

/// The dots inside an incoming bubble, with the theme's fill and corners.
fn typing_bubble(ui: &mut egui::Ui, view: &View<'_>) {
    let palette = view.palette;
    let fill = ui.painter().add(egui::Shape::Noop);
    // Exactly as tall as a one-line message, whatever the row around it: a
    // frame in a centred row would stretch to the row's height.
    let (bubble, _) = ui.allocate_exact_size(typing_bubble_size(ui, &palette), Sense::hover());
    let mut dots = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_center_size(
                bubble.center(),
                typing_dots_size(&palette),
            ))
            .layout(Layout::left_to_right(Align::Min)),
    );
    typing_dots(&mut dots, &palette);
    let shape = match palette.bubbles {
        theme::BubbleStyle::Messages => typing_balloon(bubble, palette.bubble_in),
        style => {
            let corners = if style == theme::BubbleStyle::Nothing {
                widgets::grouped_bubble_corners(false, true, true)
            } else {
                widgets::bubble_corners(Some(widgets::Side::Left))
            };
            egui::epaint::RectShape::filled(bubble, corners, palette.bubble_in).into()
        }
    };
    ui.painter().set(fill, shape);
    // Where and when it was drawn, so the message it announced can grow out
    // of it, and since when it has been up, for its pop and its breath.
    let time = ui.input(|input| input.time);
    let pass = ui.ctx().cumulative_pass_nr();
    let id = typing_bubble_id(&view.chat.id);
    let (seen, shown) = ui.ctx().data_mut(|data| {
        let seen = TypingSeen::after(data.get_temp::<TypingSeen>(id), bubble, time, pass);
        data.insert_temp(id, seen);
        (seen, data.get_temp::<f64>(chat_shown_id(&view.chat.id)))
    });
    // Still while motion is reduced or the window rests.
    if !view.animate || crate::motion::reduced(ui.ctx()) {
        return;
    }
    let elapsed = time - seen.since;
    // It pops out of its tail corner as iMessage's does, unless it was
    // already up when the chat appeared, and breathes while it stays.
    let popping = shown.is_none_or(|shown| seen.since > shown) && !POP.settled(elapsed);
    let (pop, opacity) = if popping {
        (pop_scale(elapsed), pop_opacity(elapsed))
    } else {
        (1.0, 1.0)
    };
    let transform = scale_about(bubble.left_bottom(), pop * breath_scale(elapsed));
    let layer = ui.layer_id();
    ui.ctx().graphics_mut(|graphics| {
        let list = graphics.entry(layer);
        let end = list.next_idx();
        for index in fill.0..end.0 {
            list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                clipped.shape.transform(transform);
                if opacity < 1.0 {
                    egui::epaint::shape_transform::adjust_colors(
                        &mut clipped.shape,
                        move |colour| {
                            if *colour != Color32::PLACEHOLDER {
                                *colour = colour.gamma_multiply(opacity);
                            }
                        },
                    );
                }
            });
        }
    });
    // The dots ask for every frame while they show; the pop needs them even
    // so, and the breath rides on theirs.
    if popping {
        crate::motion::request_frame(ui.ctx());
    }
}

/// The room the typing dots take: three of radius 3, 5 apart, rising 3.
const TYPING_DOTS: Vec2 = vec2(3.0 * 6.0 + 5.0 * 2.0, 3.0 * 2.0 + 3.0);

/// The room the typing dots take in `palette`'s style.
fn typing_dots_size(palette: &Palette) -> Vec2 {
    if palette.bubbles == theme::BubbleStyle::Messages {
        TYPING_BALLOON_DOTS
    } else {
        TYPING_DOTS
    }
}

/// How large the typing bubble is in `palette`'s style, as tall as the
/// one-line message it turns into.
fn typing_bubble_size(ui: &egui::Ui, palette: &Palette) -> Vec2 {
    let height = one_line_bubble_height(ui, palette);
    if palette.bubbles == theme::BubbleStyle::Messages {
        typing_balloon_size(height)
    } else {
        vec2(TYPING_DOTS.x + TYPING_BUBBLE_PAD_X * 2.0, height)
    }
}

fn typing_dots(ui: &mut egui::Ui, palette: &Palette) {
    let radius = 3.0;
    let gap = 5.0;
    let lift = 3.0;
    let (rect, _) = ui.allocate_exact_size(typing_dots_size(palette), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    // About 30 frames a second whatever the display's rate (#1149); drawn
    // only while visible, and a hidden window gets no frames at all.
    // Stepped while a screen reader is attached: see `motion`.
    crate::motion::request_loop_frame(ui.ctx());
    let time = ui.input(|input| input.time);
    if palette.bubbles == theme::BubbleStyle::Messages {
        typing_balloon_dots(ui, palette, rect, time);
        return;
    }
    for index in 0..3 {
        let phase = (time * std::f64::consts::TAU / 1.05 - f64::from(index) * 0.9).sin() as f32;
        let rise = 0.5 + 0.5 * phase;
        let center = pos2(
            rect.left() + radius + (radius * 2.0 + gap) * index as f32,
            rect.bottom() - radius - rise * lift,
        );
        ui.painter().circle_filled(
            center,
            radius,
            palette.secondary.gamma_multiply(0.45 + 0.55 * rise),
        );
    }
}

const REACTION_AFFORDANCE_SIZE: f32 = 26.0;
const REACTION_AFFORDANCE_GAP: f32 = 6.0;

/// Places the hover reaction control beside the bubble, swapping sides near an edge.
pub fn reaction_affordance_rect(bubble: Rect, bounds: Rect, own: bool) -> Rect {
    let size = Vec2::splat(REACTION_AFFORDANCE_SIZE);
    let before = bubble.left() - REACTION_AFFORDANCE_GAP - size.x;
    let after = bubble.right() + REACTION_AFFORDANCE_GAP;
    let (preferred, fallback) = if own {
        (before, after)
    } else {
        (after, before)
    };
    let fits = |x: f32| x >= bounds.left() && x + size.x <= bounds.right();
    let x = if fits(preferred) {
        preferred
    } else if fits(fallback) {
        fallback
    } else {
        preferred.clamp(bounds.left(), (bounds.right() - size.x).max(bounds.left()))
    };
    // Centred on the whole bubble, quote and footer included.
    let y = (bubble.center().y - size.y / 2.0)
        .clamp(bounds.top(), (bounds.bottom() - size.y).max(bounds.top()));
    Rect::from_min_size(pos2(x, y), size)
}

/// Includes the small gap so moving from the bubble to the control does not hide it.
fn reaction_affordance_visible(pointer: Option<egui::Pos2>, bubble: Rect, button: Rect) -> bool {
    pointer.is_some_and(|pointer| bubble.union(button).contains(pointer))
}

fn open_reaction_picker_action(chat: &str, message: &str) -> Action {
    Action::OpenReactionPicker {
        chat: chat.to_owned(),
        message: message.to_owned(),
        beside_menu: false,
    }
}

/// The screen-reader label names whose message the hover control reacts to, so
/// a user can tell the controls apart. The visual tooltip stays a short "React".
fn reaction_button_label(from_me: bool, sender: &str) -> String {
    if from_me {
        "React to your message".to_owned()
    } else {
        format!("React to {sender}'s message")
    }
}

/// Draws a Smile control beside a hovered message and opens the existing picker.
fn reaction_affordance(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    bubble: &egui::Response,
    actions: &mut Vec<Action>,
) {
    let bounds = ui.clip_rect().shrink(2.0);
    if bounds.width() < REACTION_AFFORDANCE_SIZE || bounds.height() < REACTION_AFFORDANCE_SIZE {
        return;
    }
    // Only the part of the bubble on screen can be hovered. Anchoring to it
    // keeps a bubble scrolled mostly out of view from parking its controls,
    // and catching the pointer, at the edge of the transcript.
    let shown = bubble.rect.intersect(bounds);
    if shown.height() < REACTION_AFFORDANCE_SIZE || shown.width() <= 0.0 {
        return;
    }
    // A call in the chat is a record, as in WhatsApp: no reactions, no replies.
    // Nobody else has a message still to be sent, so it takes neither either.
    if matches!(
        message.content,
        Content::Call { .. } | Content::Scheduled { .. }
    ) {
        return;
    }
    let rect = reaction_affordance_rect(shown, bounds, view.on_right(message));
    let pointer = ui.input(|input| input.pointer.interact_pos());
    // Stay hidden under any floating layer, as the context menu does. The
    // affordance sits beside the bubble, so test the bubble itself rather than
    // the pointer, which may already be over the button, outside the bubble's
    // layer.
    let uncovered = ui
        .ctx()
        .layer_id_at(bubble.rect.center())
        .is_none_or(|layer| layer == bubble.layer_id);

    // Publish where the control actually landed, the same way the bubble rect is
    // published, so tests can act on the real rect instead of guessing it.
    ui.ctx()
        .data_mut(|data| data.insert_temp(bubble.id.with("react-rect"), rect));

    // Acquire under the same layer as the bubble so the row strip keeps clicks.
    let response = ui.interact(rect, bubble.id.with("react"), Sense::click());
    let sender = (view.names_or)(&message.sender, message.sender_name.as_deref());
    let label = reaction_button_label(message.from_me, &sender);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &label)
    });
    theme::reveal_focus(&response);
    // Reply sits one step further out, where the chat accepts messages.
    // View-once media can be replied to, as on the phone; the quote names its
    // kind and carries none of it.
    let can_reply = view.chat.can_send()
        && !matches!(
            message.content,
            Content::Revoked
                | Content::PhoneOnly {
                    view_once: false,
                    ..
                }
        );
    let step = REACTION_AFFORDANCE_SIZE + 4.0;
    let outward = if rect.center().x < bubble.rect.center().x {
        -step
    } else {
        step
    };
    let reply_rect = rect.translate(vec2(outward, 0.0));
    let reply_fits = can_reply && bounds.contains_rect(reply_rect);
    let reach = if reply_fits {
        rect.union(reply_rect)
    } else {
        rect
    };
    // Not while the row slides for a swipe.
    let swiping = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(bubble_id(&view.chat.id, &message.id).with("swiping")));
    let swiping = swiping.unwrap_or(false);
    let revealed = !swiping && reaction_affordance_visible(pointer, shown, reach);
    // The buttons ease in and out with the pointer, so they do not snap back
    // beside a row that just settled from a swipe; a swipe starting takes
    // them at once, before they ride along. They only paint: nothing about
    // them takes room, so the transcript never moves for them.
    let fade = theme::animate(
        ui.ctx(),
        bubble.id.with("affordance"),
        uncovered && revealed,
        if swiping { 0.0 } else { theme::MOTION_QUICK },
    );
    let opacity = |focused: bool| if focused { 1.0 } else { fade };
    if ui.is_rect_visible(rect) && opacity(response.has_focus()) > 0.0 {
        let opacity = opacity(response.has_focus());
        floating_circle(ui, &view.chat_palette, rect, response.hovered(), opacity);
        theme::paint_icon(
            ui,
            Icon::Smile,
            rect.shrink(5.0),
            15.0,
            if response.hovered() {
                view.chat_palette.text
            } else if view.chat_palette.whatsapp && view.chat_palette.dark {
                Color32::from_rgb(0xe3, 0xe4, 0xe4)
            } else {
                view.chat_palette.secondary
            }
            .gamma_multiply(opacity),
        );
    }
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("React")
        .clicked()
    {
        actions.push(open_reaction_picker_action(&view.chat.id, &message.id));
    }
    if !reply_fits {
        return;
    }
    let reply = ui.interact(reply_rect, bubble.id.with("reply"), Sense::click());
    // An invisible control is not announced: while the affordance is faded
    // out, this is only a hit target, and a reader listing the open message
    // menu would otherwise find a Reply row that is not drawn.
    if opacity(reply.has_focus()) > 0.0 {
        reply.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "Reply")
        });
    }
    theme::reveal_focus(&reply);
    if ui.is_rect_visible(reply_rect) && opacity(reply.has_focus()) > 0.0 {
        let opacity = opacity(reply.has_focus());
        floating_circle(ui, &view.chat_palette, reply_rect, reply.hovered(), opacity);
        theme::paint_icon(
            ui,
            Icon::Reply,
            reply_rect.shrink(5.0),
            15.0,
            if reply.hovered() {
                view.chat_palette.text
            } else {
                view.chat_palette.secondary
            }
            .gamma_multiply(opacity),
        );
    }
    if reply
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Reply")
        .clicked()
    {
        actions.push(Action::Reply(message.id.clone()));
    }
}

/// Where a message sits in its sender's run: whether it names the sender,
/// shows their picture, and carries the bubble's tail.
#[derive(Clone, Copy)]
struct RunPlace {
    show_sender: bool,
    show_avatar: bool,
    tailed: bool,
    first_in_run: bool,
    last_in_run: bool,
    last_outgoing: bool,
    /// Whether the time goes under the bubble: the newest message, after a
    /// pause.
    shows_time: bool,
}

/// The system row a disappearing-message timer change leaves in the
/// transcript: a centred chip naming who changed it and to what, as the
/// phone shows it. It is not a message, so nothing selects or copies it.
fn timer_notice(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    seconds: u32,
) -> egui::Response {
    let name = if message.from_me {
        crate::i18n::gettext(view.locale, "You").into_owned()
    } else {
        (view.names_or)(&message.sender, message.sender_name.as_deref())
    };
    let text = crate::util::disappearing_change(view.locale, &name, seconds);
    ui.vertical_centered(|ui| widgets::chip(ui, &view.palette, &text))
        .inner
}

/// The system row for people joining, leaving or being shown a group's
/// recent messages, drawn like [`timer_notice`].
fn group_notice(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    event: crate::model::GroupEvent,
    people: &[String],
) -> egui::Response {
    let name = |id: &str| (view.me != Some(id)).then(|| (view.names_or)(id, None));
    let actor = (!message.from_me).then(|| (view.names_or)(&message.sender, None));
    let people: Vec<Option<String>> = people.iter().map(|id| name(id)).collect();
    let text = crate::util::group_change(view.locale, event, actor.as_deref(), &people);
    ui.vertical_centered(|ui| widgets::chip(ui, &view.palette, &text))
        .inner
}

/// Draws a message row and returns its bubble response for scrolling. A
/// bubble whose card is being carried to another chat stays behind faintly,
/// and a press on one may pick it up (`carry`).
fn bubble(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    album: Option<&[Message]>,
    place: RunPlace,
    reduce_motion: bool,
    actions: &mut Vec<Action>,
) -> Option<egui::Response> {
    // A timer change is a system row, not a message: a centred chip naming
    // who changed it and to what, with no bubble, avatar, or selection.
    if let Content::DisappearingTimer { seconds } = &message.content {
        return Some(timer_notice(ui, view, message, *seconds));
    }
    if let Content::GroupNotice { event, people } = &message.content {
        return Some(group_notice(ui, view, message, *event, people));
    }
    let layer = ui.layer_id();
    let start = ui.ctx().graphics(|graphics| {
        graphics
            .get(layer)
            .map_or(egui::layers::ShapeIdx(0), |list| list.next_idx())
    });
    // Where the row starts, for its place in the list's wave.
    if let Some(rows) = view.rows {
        rows.borrow_mut().push(ui.cursor().top());
    }
    let response = match super::carry::ghost(ui.ctx(), &view.chat.id, &message.id) {
        Some(opacity) => {
            ui.scope(|ui| {
                ui.multiply_opacity(opacity);
                bubble_arriving(ui, view, message, album, place, reduce_motion, actions)
            })
            .inner
        }
        None => bubble_arriving(ui, view, message, album, place, reduce_motion, actions),
    };
    let rect = ui
        .ctx()
        .data(|data| data.get_temp::<Rect>(bubble_id(&view.chat.id, &message.id).with("rect")));
    if let Some(rect) = rect
        && !view.selecting
        && !matches!(
            message.content,
            Content::Revoked | Content::Call { .. } | Content::Scheduled { .. }
        )
    {
        swipe_to_reply(ui, view, message, start, rect, actions);
    }
    if (!view.selecting || view.selected.contains(&message.id))
        && let Some(rect) = rect
    {
        let fill = if message.from_me {
            view.palette.bubble_out
        } else {
            view.palette.bubble_in
        };
        super::carry::watch(
            ui,
            &view.chat.id,
            album.unwrap_or(std::slice::from_ref(message)),
            view.selected,
            start,
            rect,
            fill,
        );
    }
    response
}

/// The word for a delivery state that is drawn as a word rather than a glyph.
/// A voice or video note that was played says so; everything else read says
/// "Read".
fn status_word(locale: crate::i18n::Locale, status: Delivery) -> Option<String> {
    let word = match status {
        // Sent is what every message is once it leaves: it says nothing a
        // reader needs, so it has no word.
        Delivery::Sent => return None,
        Delivery::Delivered => "Delivered",
        Delivery::Read => "Read",
        Delivery::Played => "Played",
        Delivery::None | Delivery::Pending | Delivery::Failed => return None,
    };
    Some(crate::i18n::gettext(locale, word).into_owned())
}

/// Clamps message-selection drags to the view while the pointer is outside it.
/// This keeps a row under the pointer during edge scrolling. The input hook
/// adjusts positions before egui processes them, using the previous frame's
/// view rectangle.
pub struct SelectionLeash {
    pub view: std::sync::Arc<std::sync::Mutex<Option<Rect>>>,
    holding: bool,
}

impl SelectionLeash {
    pub fn new(view: std::sync::Arc<std::sync::Mutex<Option<Rect>>>) -> Self {
        Self {
            view,
            holding: false,
        }
    }
}

impl egui::plugin::Plugin for SelectionLeash {
    fn debug_name(&self) -> &'static str {
        "zapfast-selection-leash"
    }

    fn input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        // A message carried to another chat, or out of the window, goes
        // wherever the pointer does; leaving the window does not drop it.
        if super::carry::lifted() {
            self.holding = false;
            input
                .events
                .retain(|event| !matches!(event, egui::Event::PointerGone));
            return;
        }
        let Some(view) = *self.view.lock().unwrap_or_else(|p| p.into_inner()) else {
            self.holding = false;
            return;
        };
        // The chat list's resize handle reaches into the view from its left
        // edge, as the scroll bar does on the right. Leashing a drag of the
        // handle pinned the pointer, and the list's edge, just inside the
        // view: stuck at its widest, or growing while dragged left (#239).
        let handle = ctx.global_style().interaction.resize_grab_radius_side;
        let inside = |pos: &egui::Pos2| {
            view.contains(*pos) && pos.x >= view.left() + handle && pos.x < view.right() - 16.0
        };
        let mut gone = Vec::new();
        for (index, event) in input.events.iter_mut().enumerate() {
            match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    ..
                } => {
                    if *pressed {
                        self.holding = inside(pos);
                    } else {
                        if self.holding && !view.contains(*pos) {
                            *pos = clamp_into(*pos, view);
                        }
                        self.holding = false;
                    }
                }
                egui::Event::PointerMoved(pos) if self.holding && !view.contains(*pos) => {
                    *pos = clamp_into(*pos, view);
                }
                // Ignore PointerGone during a drag so selection continues.
                egui::Event::PointerGone if self.holding => gone.push(index),
                _ => {}
            }
        }
        for index in gone.into_iter().rev() {
            input.events.remove(index);
        }
    }
}

fn clamp_into(pos: egui::Pos2, view: Rect) -> egui::Pos2 {
    egui::pos2(
        pos.x.clamp(view.left() + 2.0, view.right() - 18.0),
        pos.y.clamp(view.top() + 2.0, view.bottom() - 2.0),
    )
}

/// Builds the transcript row used when copying across messages.
fn transcript_row(
    view: &View<'_>,
    message: &Message,
    body: String,
    placements: Vec<String>,
) -> crate::transcript::Row {
    message_copy_row(message, body, placements, view.names_or, view.mention_names)
}

/// Copies whole selected messages, including rows outside the viewport, in
/// conversation order rather than the order in which they were selected.
pub(super) fn selected_text(app: &App) -> Option<String> {
    let (chat, selected) = app.selection.as_ref()?;
    if app.open_chat.as_ref() != Some(chat) {
        return None;
    }
    let conversation = app.conversations.get(chat)?;
    let selected: HashSet<&str> = selected.iter().map(String::as_str).collect();
    let names_or = |id: &str, hint: Option<&str>| app.display_name_or(id, hint);
    let mention_names = |id: &str| app.mention_name(id);
    let lines: Vec<String> = conversation
        .messages
        .iter()
        .filter(|message| selected.contains(message.id.as_str()))
        .map(|message| {
            let text = match &message.content {
                Content::Text { text, .. } | Content::Interactive { text, .. } => text.as_str(),
                Content::Image { caption, .. }
                | Content::Video { caption, .. }
                | Content::Document { caption, .. }
                | Content::StickerPack { caption, .. } => caption.as_deref().unwrap_or_default(),
                _ => "",
            };
            let mentions: Vec<markup::Mention> = message
                .mentions
                .iter()
                .map(|mention| markup::Mention {
                    user: mention.user.clone(),
                    name: mention_names(&mention.id),
                })
                .collect();
            let body = markup::plain(text, &mentions);
            let mut row = message_copy_row(message, body, Vec::new(), &names_or, &mention_names);
            // Content without a transcript marker still needs a useful label.
            if row.body.is_empty() && row.marker.is_none() {
                row.body = message.content.full_summary();
            }
            row.line(&row.body)
        })
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Builds shared transcript metadata for drawn text and whole-message exports.
fn message_copy_row(
    message: &Message,
    body: String,
    placements: Vec<String>,
    names_or: &dyn Fn(&str, Option<&str>) -> String,
    mention_names: &dyn Fn(&str) -> String,
) -> crate::transcript::Row {
    let who = if message.from_me {
        mention_names(&message.sender)
    } else {
        names_or(&message.sender, message.sender_name.as_deref())
    };
    let marker = match &message.content {
        Content::Image { .. } => Some("[photo]".to_owned()),
        Content::Video { gif: true, .. } => Some("[GIF]".to_owned()),
        Content::Video { .. } => Some("[video]".to_owned()),
        Content::Audio {
            voice_note: true,
            seconds,
            ..
        } => Some(match seconds {
            Some(seconds) => format!("[voice message, {}]", crate::util::duration(*seconds)),
            None => "[voice message]".to_owned(),
        }),
        Content::Audio { .. } => Some("[audio]".to_owned()),
        Content::Document { file_name, .. } => Some(format!("[document: {file_name}]")),
        Content::Sticker { .. } => Some("[sticker]".to_owned()),
        Content::Location { .. } => Some("[location]".to_owned()),
        Content::LiveLocation { ended, .. } => Some(
            if *ended {
                "[live location ended]"
            } else {
                "[live location]"
            }
            .to_owned(),
        ),
        Content::Contact { display_name, .. } => Some(format!("[contact: {display_name}]")),
        Content::StickerPack { name, .. } => Some(format!("[sticker pack: {name}]")),
        Content::Poll { question, .. } => Some(format!("[poll: {question}]")),
        Content::Interactive {
            card: Some(card), ..
        } if card.image.is_some() || card.carousel.iter().any(|card| card.image.is_some()) => {
            Some("[photo]".to_owned())
        }
        _ => None,
    };
    let reactions = if message.reactions.is_empty() {
        String::new()
    } else {
        let listed: Vec<String> = message
            .reactions
            .iter()
            .map(|reaction| format!("{} {}", reaction.emoji, names_or(&reaction.sender, None)))
            .collect();
        format!(" ({})", listed.join(", "))
    };
    let quote = message.quoted.as_ref().map(|quoted| {
        let name = quoted
            .sender_name
            .clone()
            .unwrap_or_else(|| names_or(&quoted.sender, None));
        let mentions: Vec<markup::Mention> = quoted
            .mentions
            .iter()
            .map(|mention| markup::Mention {
                user: mention.user.clone(),
                name: mention_names(&mention.id),
            })
            .collect();
        let summary = markup::plain(&quoted.summary, &mentions);
        let short: String = summary.chars().take(48).collect();
        let cut = if summary.chars().count() > 48 {
            "…"
        } else {
            ""
        };
        format!("(replying to {name}: \"{short}{cut}\")")
    });
    crate::transcript::Row {
        header: format!("[{}] {}: ", crate::util::copy_stamp(message.timestamp), who),
        body,
        placements,
        marker,
        reactions,
        quote,
    }
}

/// Selection-scroll distance based on pointer proximity to the view edge.
pub fn edge_scroll(pointer: f32, top: f32, bottom: f32) -> f32 {
    const EDGE: f32 = 36.0;
    const PACE: f32 = 0.3;
    if pointer < top + EDGE {
        -(top + EDGE - pointer).min(EDGE * 1.5) * PACE
    } else if pointer > bottom - EDGE {
        (pointer - (bottom - EDGE)).min(EDGE * 1.5) * PACE
    } else {
        0.0
    }
}

/// Whether a chat's header offers to call it: a person's chat calls them, a
/// group's starts a call in the group while group calls are on
/// (`calls::GROUP_CALLS_ENABLED`). Never the chat with ourselves, a channel or
/// a broadcast list.
pub(crate) fn callable(chat: &crate::model::Chat, me: Option<&str>) -> bool {
    match chat.kind {
        crate::model::ChatKind::Direct => me != Some(chat.id.as_str()),
        crate::model::ChatKind::Group => crate::calls::group_calls_enabled(),
        _ => false,
    }
}

/// A call's menu: calling back, in a chat that can take a call. A group's
/// call is called back in its group while group calls are on; a call among
/// several people with no group behind it cannot be started here.
fn call_menu(ui: &mut egui::Ui, view: &View<'_>, group: bool, actions: &mut Vec<Action>) {
    let palette = view.palette;
    let chat = &view.chat.id;
    let back = match view.chat.kind {
        crate::model::ChatKind::Group => crate::calls::group_calls_enabled(),
        crate::model::ChatKind::Direct => !group,
        _ => false,
    };
    if !back {
        ui.add_enabled_ui(false, |ui| {
            widgets::menu_item(
                ui,
                &palette,
                Some(Icon::Phone),
                &crate::i18n::gettext(view.locale, "Group calls happen on the phone"),
            );
        });
        return;
    }
    if widgets::menu_item(
        ui,
        &palette,
        Some(Icon::Phone),
        &crate::i18n::gettext(view.locale, "Voice call"),
    ) {
        actions.push(Action::StartCall(chat.clone()));
    }
    if widgets::menu_item(
        ui,
        &palette,
        Some(Icon::Video),
        &crate::i18n::gettext(view.locale, "Video call"),
    ) {
        actions.push(Action::StartVideoCall(chat.clone()));
    }
}

/// Starts a reply when the response was double-clicked, as the menu's "Reply".
fn reply_on_double_click(
    response: &egui::Response,
    view: &View<'_>,
    message: &Message,
    actions: &mut Vec<Action>,
) {
    if !response.double_clicked() {
        return;
    }
    if can_edit_inline(view, message) {
        start_inline_edit(&response.ctx, view, message);
    } else if !matches!(
        message.content,
        Content::Revoked | Content::Call { .. } | Content::Scheduled { .. }
    ) {
        actions.push(Action::Reply(message.id.clone()));
    }
}

/// Stable message-bubble id used by interaction tests.
pub fn bubble_id(chat: &str, message: &str) -> egui::Id {
    in_window(egui::Id::new(("bubble", chat, message)))
}

thread_local! {
    /// While a transcript is drawn in a window of its own (a bubble, the
    /// pop-out), that window's id, which [`in_window`] mixes into the ids its
    /// rows keep their state under.
    static WINDOW: std::cell::Cell<Option<egui::ViewportId>> = const { std::cell::Cell::new(None) };
}

/// `id`, made the drawing window's own while a transcript is drawn outside
/// the main window: egui's memory is shared by every window, and a chat
/// open in the main window and in a bubble at once would otherwise have each
/// read where the other drew its rows, its scroll metrics and its arrivals.
fn in_window(id: egui::Id) -> egui::Id {
    match WINDOW.get() {
        Some(window) => id.with(window),
        None => id,
    }
}

/// Runs `draw` with the ids of a transcript drawn in `ctx`'s window made its
/// own, when that is not the main window.
fn drawn_in_window<R>(ctx: &egui::Context, draw: impl FnOnce() -> R) -> R {
    let window = ctx.viewport_id();
    if window == egui::ViewportId::ROOT {
        return draw();
    }
    let before = WINDOW.replace(Some(window));
    let out = draw();
    WINDOW.set(before);
    out
}

/// Where a voice message's speed chip was drawn, for interaction tests.
pub fn speed_chip_id(chat: &str, message: &str) -> egui::Id {
    egui::Id::new(("speed-chip", chat, message))
}

/// Where a speed choice in a voice message's menu was drawn, for
/// interaction tests.
pub fn speed_button_id(chat: &str, message: &str, speed: f32) -> egui::Id {
    egui::Id::new(("speed", chat, message, speed.to_bits()))
}

/// Draws a playback speed pill labelled with `speed`, highlighted when
/// `active` and faded while that speed is still `preparing`. `solid` draws
/// the voice player's chip: a grey fill with a white label at rest.
fn speed_pill(
    ui: &mut egui::Ui,
    view: &View<'_>,
    size: Vec2,
    speed: f32,
    active: bool,
    preparing: bool,
    solid: bool,
) -> egui::Response {
    let palette = view.palette;
    let label = crate::audio::speed_label(speed);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            active,
            format!("Playback speed {label}"),
        )
    });
    theme::reveal_focus(&response);
    theme::focus_outline(ui, response.id, rect, rect.height() / 2.0);
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        // The resting fill uses the hover step because incoming bubbles
        // share the resting surface colour.
        let fill = if active {
            palette
                .accent
                .gamma_multiply(if hovered { 0.42 } else { 0.30 })
        } else if solid {
            voice_chip_fill(&palette, hovered)
        } else if hovered {
            palette.surface_active
        } else {
            palette.surface_hover
        };
        ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
        let colour = if active {
            palette.accent
        } else if solid {
            Color32::WHITE
        } else {
            palette.secondary
        };
        let colour = if preparing {
            colour.gamma_multiply(0.5)
        } else {
            colour
        };
        let galley = ui.painter().layout_no_wrap(
            label,
            if solid {
                theme::semibold(theme::TEXT_MICRO)
            } else {
                theme::medium(theme::TEXT_MICRO)
            },
            colour,
        );
        ui.painter()
            .galley(rect.center() - galley.size() / 2.0, galley, colour);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The grey fill of the voice player's speed chip: a mid grey behind its white
/// label, read from the text colour where the text is dark, and a dark wash
/// where it is light (a dark look, or white on your own saturated bubble in
/// light Messages), so the label reads in every look.
fn voice_chip_fill(palette: &Palette, hovered: bool) -> Color32 {
    if palette.text.intensity() > 0.5 {
        Color32::from_black_alpha(if hovered { 110 } else { 80 })
    } else {
        palette
            .text
            .gamma_multiply(if hovered { 0.7 } else { 0.55 })
    }
}

/// The message menu's row of every playback speed for a playable voice
/// message, so 1.25x and 1.75x are reachable without cycling.
/// Choosing `speed` for a voice message of `chat`: a chat with its own speed
/// changes that, and any other changes the speed in Settings.
fn speed_action(chat: &Chat, speed: f32) -> Action {
    if chat.voice_speed.is_some() {
        Action::SetChatVoiceSpeed {
            chat: chat.id.clone(),
            speed: Some(speed),
        }
    } else {
        Action::SetVoiceSpeed(speed)
    }
}

fn speed_menu_row(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    actions: &mut Vec<Action>,
) {
    let speed = view.voice_speed;
    let preparing = view.player.preparing_speed(&message.id);
    widgets::menu_separator(ui, &view.palette);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 28.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(8.0);
            for option in crate::audio::SPEEDS {
                let selected = option == speed;
                let response = speed_pill(
                    ui,
                    view,
                    vec2(44.0, 24.0),
                    option,
                    selected,
                    preparing && selected,
                    false,
                );
                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        speed_button_id(&view.chat.id, &message.id, option),
                        response.rect,
                    );
                });
                if response.clicked() {
                    actions.push(speed_action(view.chat, option));
                    ui.close();
                }
            }
        },
    );
}

/// Whether `message` is up to three emoji and nothing else in the Messages
/// style, which draws them large on the chat without a balloon.
fn bare_emoji(palette: &Palette, message: &Message) -> bool {
    palette.bubbles == theme::BubbleStyle::Messages
        && !message.forwarded
        && matches!(
            &message.content,
            Content::Text { text, preview: None, .. }
                if crate::emoji::only_emoji(text).is_some_and(|count| count <= 3)
        )
}

/// How large `message` is drawn when it is one emoji, and when it is two or
/// three. The Messages sizes are for emoji standing on the chat itself: a
/// caption or a forwarded message keeps its bubble and the size that fits it.
fn emoji_sizes(palette: &Palette, message: &Message) -> [f32; 2] {
    if bare_emoji(palette, message) {
        MESSAGES_EMOJI
    } else {
        markup::emoji_sizes(BODY_SIZE)
    }
}

/// Whether `message` draws without a bubble around it: stickers, round video
/// messages, carousels, and in the Messages style a lone picture or emoji.
fn bubbleless(palette: &Palette, message: &Message) -> bool {
    matches!(
        &message.content,
        Content::Sticker { .. } | Content::Video { note: true, .. }
    ) || matches!(&message.content, Content::Interactive { card: Some(card), .. } if !card.carousel.is_empty())
        || bare_picture(palette, message)
        || bare_emoji(palette, message)
}

/// Whether `messages[index]` ends its run: the next message is from the other
/// side, another sender, or another day.
fn last_of_run(palette: &Palette, messages: &[Message], index: usize) -> bool {
    let message = &messages[index];
    messages.get(index + 1).is_none_or(|next| {
        !same_run(palette, message, next)
            || crate::util::day_key(message.timestamp) != crate::util::day_key(next.timestamp)
    })
}

/// Whether a quote over one of two balloons stands between them: in the
/// Messages style a reply keeps a name, a picture and a tail of its own.
fn apart_for_a_quote(palette: &Palette, message: &Message, next: &Message) -> bool {
    quote_above(palette, message) || quote_above(palette, next)
}

/// The space above a run's first message in `palette`'s style, beyond the
/// list's own between rows.
fn run_gap(palette: &Palette) -> f32 {
    match palette.bubbles {
        theme::BubbleStyle::Nothing => 12.0,
        theme::BubbleStyle::Messages => MESSAGES_RUN_GAP,
        theme::BubbleStyle::WhatsApp => RUN_GAP,
    }
}

/// Whether `next` continues the run `message` belongs to: the same side,
/// in a group the same sender, and nothing drawn between the two.
fn same_run(palette: &Palette, message: &Message, next: &Message) -> bool {
    !message.content.is_notice()
        && !next.content.is_notice()
        && !apart_for_a_quote(palette, message, next)
        && message.from_me == next.from_me
        && (message.from_me || message.sender == next.sender)
}

/// Room around a bubble's contents: none around a picture that stands
/// without one, Messages' insets in its style, WhatsApp's otherwise.
/// A call keeps four points, so its chip sits just inside the bubble.
fn bubble_margin(palette: &Palette, message: &Message, over_picture: bool) -> Margin {
    if matches!(message.content, Content::Call { .. }) {
        return Margin::same(CALL_BUBBLE_PAD);
    }
    if bare_picture(palette, message) || bare_emoji(palette, message) {
        Margin::ZERO
    } else if palette.bubbles == theme::BubbleStyle::Messages {
        if compact_attachment_message(message) {
            Margin::same(ATTACHMENT_RIM)
        } else {
            MESSAGES_BUBBLE_MARGIN
        }
    } else if palette.bubbles == theme::BubbleStyle::Nothing {
        if compact_picture_message(message) {
            Margin::symmetric(6, 6)
        } else if compact_attachment_message(message) {
            Margin::same(ATTACHMENT_RIM)
        } else {
            NOTHING_TEXT_MARGIN
        }
    } else {
        Margin {
            bottom: if over_picture { 6 } else { 5 },
            ..WHATSAPP_TEXT_MARGIN
        }
    }
}

/// Room around a WhatsApp-style bubble's text.
const WHATSAPP_TEXT_MARGIN: Margin = Margin {
    left: 10,
    right: 10,
    top: 6,
    bottom: 5,
};

/// How round a bubble's corners are in `palette`'s style.
pub(super) fn bubble_radius(palette: &Palette) -> u8 {
    match palette.bubbles {
        theme::BubbleStyle::Messages => widgets::MESSAGES_BUBBLE_RADIUS,
        theme::BubbleStyle::Nothing => widgets::NOTHING_BUBBLE_RADIUS,
        theme::BubbleStyle::WhatsApp => widgets::BUBBLE_RADIUS,
    }
}

/// Room around a text bubble's contents in `palette`'s style.
pub(super) fn text_bubble_margin(palette: &Palette) -> Margin {
    match palette.bubbles {
        theme::BubbleStyle::Messages => MESSAGES_BUBBLE_MARGIN,
        theme::BubbleStyle::Nothing => NOTHING_TEXT_MARGIN,
        theme::BubbleStyle::WhatsApp => WHATSAPP_TEXT_MARGIN,
    }
}

/// How tall a bubble holding one line of text is in `palette`'s style: the
/// typing bubble takes this height, so it stands as tall as the message it
/// turns into.
fn one_line_bubble_height(ui: &egui::Ui, palette: &Palette) -> f32 {
    let margin = text_bubble_margin(palette);
    ui.fonts_mut(|fonts| fonts.row_height(&theme::regular(BODY_SIZE)))
        + f32::from(margin.top)
        + f32::from(margin.bottom)
}

/// Draws a message bubble and its menu.
#[allow(clippy::too_many_arguments)]
fn bubble_frame(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    album: Option<&[Message]>,
    show_sender: bool,
    tailed: bool,
    first_in_run: bool,
    last_in_run: bool,
    max_width: f32,
    actions: &mut Vec<Action>,
) -> egui::Response {
    let palette = view.palette;
    let own = message.from_me;
    // The side the bubble's tail and tighter corners face.
    let right = view.on_right(message);
    let fill = if bubbleless(&palette, message) {
        Color32::TRANSPARENT
    } else if own {
        palette.bubble_out
    } else {
        palette.bubble_in
    };
    // Register the bubble from its previous rect before its contents so inner
    // links, quotes, and attachments win clicks. The bubble handles right-click.
    let bubble_id = bubble_id(&view.chat.id, &message.id);
    // Store the final rect separately. Reusing the early response would keep
    // the first frame's rect.
    let rect_id = bubble_id.with("rect");
    let previous = ui.ctx().data(|data| data.get_temp::<Rect>(rect_id));
    let early = previous.map(|rect| ui.interact(rect, bubble_id, Sense::CLICK));
    // Painted once the contents are measured, beneath them.
    let backdrop = ui.painter().add(egui::Shape::Noop);
    let tail = (tailed && fill != Color32::TRANSPARENT).then_some(if right {
        widgets::Side::Right
    } else {
        widgets::Side::Left
    });
    // A picture without a caption carries its time over its corner, so
    // the bubble closes under it as evenly as it opens above it.
    let over_picture = album.is_none() && time_over_media(&palette, message);
    let mut tiles: Vec<(Rect, String)> = Vec::new();
    // Where a photo that carries its time fills the bubble, to darken with
    // the bubble while its menu is open.
    let mut photo: Option<Rect> = None;
    if matches!(message.content, Content::Call { .. }) {
        // The call's chip rounds its corners to follow the bubble's.
        let corners = bubble_outline_corners(
            &palette,
            message,
            fill,
            tail,
            right,
            first_in_run,
            last_in_run,
        );
        ui.ctx()
            .data_mut(|data| data.insert_temp(bubble_id.with("corners"), corners));
    }
    // Messages stands the quote, the name and the reactions over the balloon,
    // on the chat; the other styles draw them in and under the bubble.
    let balloon = palette.bubbles == theme::BubbleStyle::Messages;
    let quoted_above = balloon
        .then(|| {
            let members = album.unwrap_or(std::slice::from_ref(message));
            above_balloon(ui, view, members, show_sender, actions)
        })
        .flatten();
    let inner = Frame::new()
        .inner_margin(bubble_margin(&palette, message, over_picture))
        .show(ui, |ui| {
            ui.set_max_width(max_width);
            ui.spacing_mut().item_spacing.y = 4.0;
            if show_sender && view.chat.is_group() && !balloon {
                let name = (view.names_or)(&message.sender, message.sender_name.as_deref());
                // Over a file card, lined up with the card's contents.
                let room = attachment_text_margin(&palette, message);
                let response = Frame::new()
                    .inner_margin(Margin {
                        bottom: 0,
                        right: 0,
                        ..room
                    })
                    .show(ui, |ui| {
                        widgets::rich_text(
                            ui,
                            &name,
                            theme::semibold(theme::TEXT_CONTROL),
                            palette.sender(crate::util::hue(&message.sender)),
                        )
                    })
                    .inner;
                let response = ui
                    .interact(
                        response.rect,
                        ui.id().with(("sender", &message.id)),
                        Sense::CLICK,
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    actions.push(Action::OpenInfo(message.sender.clone()));
                }
            }
            // Reserve the label's line now and paint it once the contents
            // are measured, at their start: an own bubble lays out from the
            // right, and its width is known only then.
            let forwarded = message.forwarded.then(|| forwarded_label(ui, &palette));
            // Cards share the bubble's settled width: at least CARD_WIDTH and
            // no more than the cap. Text spans that width and stays left-aligned.
            // Bubbles without cards use the natural text width.
            let inset = if matches!(message.content, Content::Call { .. }) {
                f32::from(CALL_BUBBLE_PAD) * 2.0
            } else if !bare_picture(&palette, message)
                && palette.bubbles == theme::BubbleStyle::Messages
            {
                MESSAGES_BUBBLE_MARGIN.sum().x
            } else if !bare_picture(&palette, message)
                && palette.bubbles == theme::BubbleStyle::Nothing
            {
                28.0
            } else {
                20.0
            };
            let cap = ((max_width - inset).min(ui.available_width())).max(0.0);
            let last = album
                .and_then(|messages| messages.last())
                .unwrap_or(message);
            // An album's footer is its last member's, marks included.
            let starred = view.starred.is_some_and(|ids| ids.contains(&last.id));
            let pinned = view.pins.is_some_and(|ids| ids.contains(&last.id));
            let line = status_line(ui.ctx(), view, last);
            let reserve = message_footer_width(
                ui,
                last,
                starred,
                pinned,
                &palette,
                view.time_inside,
                line.as_ref().map(|(text, _, _)| text.as_str()),
            );
            let settled = album
                .map(|_| CARD_WIDTH.min(cap))
                .or_else(|| settled_width(ui, view, message, cap));
            let slot = if let Some(messages) = album {
                for member in messages {
                    if let Some(quoted) = &member.quoted
                        && quote_inside(&palette, member)
                    {
                        quote_block(ui, view, member, quoted, settled.unwrap_or(cap), actions);
                    }
                }
                tiles = album_content(ui, view, messages, settled.unwrap_or(cap), actions);
                None
            } else {
                match settled {
                    Some(width) => {
                        if let Some(quoted) = &message.quoted
                            && quote_inside(&palette, message)
                        {
                            quote_block(ui, view, message, quoted, width, actions);
                        }
                        // The quote keeps to the picture's width; the picture
                        // has the room it has without one.
                        let width = if pictured_reply(&palette, message) {
                            cap
                        } else {
                            width
                        };
                        content(ui, view, message, width, reserve, actions)
                    }
                    None => content(ui, view, message, cap, reserve, actions),
                }
            };
            if over_picture && let Some(picture) = slot {
                photo = Some(picture);
                if view.time_inside {
                    footer_over_picture(ui, view, message, picture, starred, pinned, actions);
                } else {
                    // Its marks (edited, starred, pinned) go on a line under
                    // the picture; the time is not drawn on it.
                    footer(ui, view, last, None, starred, pinned, actions);
                }
            } else {
                footer(ui, view, last, slot, starred, pinned, actions);
            }
            if matches!(message.content, Content::Poll { .. }) {
                super::polls::results_button(
                    ui,
                    &palette,
                    view.locale,
                    message,
                    settled.unwrap_or(cap),
                    actions,
                );
            }
            if let Content::Interactive {
                card: Some(card), ..
            } = &message.content
            {
                interactive_buttons(ui, view, message, card, settled.unwrap_or(cap), actions);
            }
            if let Some((reserved, galley)) = forwarded {
                let at = pos2(ui.min_rect().left(), reserved.top());
                let painted = paint_forwarded_label(ui, &palette, at, galley);
                ui.ctx().data_mut(|data| {
                    data.insert_temp(bubble_id.with("forwarded"), painted);
                });
            }
        });
    if let Some(quoted) = quoted_above {
        thread_line(
            ui,
            &view.chat_palette,
            quoted,
            inner.response.rect,
            tail_drop(&palette, message),
            right,
        );
    }
    // While its menu is open the bubble darkens a little, so it is plain
    // which message the menu acts on. Read from the popup's state as the last
    // frame left it, since the menu shows only after the bubble is drawn.
    let shade = menu_shade(ui.ctx(), &palette, bubble_id);
    // Lifted over the scrim of an edit in place, a bubble still shades down
    // the whole transcript, though its clip keeps to the stretch between the
    // header and the composer.
    let lifted = ui.layer_id() == edit_focus_layers(&view.chat.id).1;
    let span = if lifted {
        ui.ctx()
            .data(|data| data.get_temp::<egui::Rangef>(transcript_span_id(&view.chat.id)))
            .unwrap_or(ui.clip_rect().y_range())
    } else {
        ui.clip_rect().y_range()
    };
    // A Messages tail hangs below the bubble's rect, and shows on its own
    // when the rest has scrolled off the top.
    let drawn = inner
        .response
        .rect
        .with_max_y(inner.response.rect.bottom() + tail_drop(&palette, message));
    if fill != Color32::TRANSPARENT && ui.is_rect_visible(drawn) {
        let mut shape = if palette.bubbles == theme::BubbleStyle::Nothing {
            widgets::grouped_bubble_shape(
                inner.response.rect,
                fill,
                right,
                first_in_run,
                last_in_run,
            )
        } else {
            widgets::bubble_shape(
                &palette,
                inner.response.rect,
                fill,
                tail,
                ui.ctx().pixels_per_point(),
                // The transcript's viewport: own balloons shade down it.
                span,
            )
        };
        // The whole shape, tail, gradient and edges included.
        if shade > 0.0 {
            shade_shape(&mut shape, shade);
        }
        let corners = (palette.bubbles == theme::BubbleStyle::Nothing)
            .then(|| widgets::grouped_bubble_corners(right, first_in_run, last_in_run));
        let shape = widgets::bubble_relief(&palette, inner.response.rect, tail, corners, shape);
        ui.painter().set(backdrop, shape);
    } else if shade > 0.0
        && photo.is_none()
        && tiles.is_empty()
        && ui.is_rect_visible(inner.response.rect)
    {
        // A sticker, a round video or a carousel has no fill to darken: a
        // faint patch behind it marks it instead.
        ui.painter().set(
            backdrop,
            egui::Shape::rect_filled(
                inner.response.rect,
                CornerRadius::from(picture_radius(&palette, message)),
                Color32::from_black_alpha(shade_alpha(shade)),
            ),
        );
    }
    ui.ctx()
        .data_mut(|data| data.insert_temp(rect_id, inner.response.rect));
    let bubble = early.unwrap_or_else(|| ui.interact(inner.response.rect, bubble_id, Sense::CLICK));
    if view.selecting {
        return bubble;
    }
    theme::reveal_focus(&bubble);
    let corners = bubble_outline_corners(
        &palette,
        message,
        fill,
        tail,
        right,
        first_in_run,
        last_in_run,
    );
    theme::focus_outline_corners(ui, bubble.id, inner.response.rect, corners);
    if ui.ctx().data(|data| {
        data.get_temp::<bool>(theme::keyboard_focus_id())
            .unwrap_or(false)
    }) && let Some(focused) = ui
        .memory(|memory| memory.focused())
        .and_then(|id| ui.ctx().read_response(id))
        && (focused.id == bubble.id || inner.response.rect.contains(focused.rect.center()))
    {
        view.keyboard_navigation.set(true);
        if focused.gained_focus() && !ui.clip_rect().contains_rect(focused.rect) {
            ui.scroll_to_rect_animation(
                inner.response.rect.expand(4.0),
                None,
                egui::style::ScrollAnimation::none(),
            );
        }
    }
    // The context menu stays open beside the picker only when the picker came
    // from the menu itself.
    let reacting = view.reaction_menu && view.reaction == Some(message.id.as_str());
    // Inner widgets own their clicks, so this fires only on the bubble's padding
    // and footer. Double-click on the body keeps selecting the word.
    reply_on_double_click(&bubble, view, message, actions);

    reaction_affordance(ui, view, message, &bubble, actions);
    // Read right-click from input because inner widgets own their responses.
    // The whole row counts, the empty strip beside the bubble included, as in
    // other messaging apps (#240). Count only the part inside the transcript's
    // viewport: the chat header shares this layer, and a bubble scrolled under
    // it is hidden there. Open only when no floating layer covers the chat
    // panel.
    let viewport = ui.clip_rect();
    let shown =
        Rect::from_x_y_ranges(viewport.x_range(), bubble.rect.y_range()).intersect(viewport);
    let right_clicked = ui.input(|input| {
        input.pointer.secondary_clicked()
            && input
                .pointer
                .interact_pos()
                .is_some_and(|pos| shown.contains(pos))
    }) && ui
        .input(|input| input.pointer.interact_pos())
        .is_some_and(|pos| {
            ui.ctx()
                .layer_id_at(pos)
                .is_none_or(|layer| layer == bubble.layer_id)
        });
    // In an album the menu belongs to the member under the pointer, so a
    // reply, reaction, forward or deletion reaches that item, not the first.
    let target_id = bubble_id.with("album-target");
    if album.is_some() && right_clicked {
        let pointer = ui.input(|input| input.pointer.interact_pos());
        let hit = tiles
            .iter()
            .find(|(rect, _)| pointer.is_some_and(|pos| rect.contains(pos)))
            .map(|(_, id)| id.clone());
        ui.ctx().data_mut(|data| {
            if let Some(id) = hit {
                data.insert_temp(target_id, id);
            } else {
                data.remove::<String>(target_id);
            }
        });
    }
    if let Some(members) = album
        && let Some(opened) = view.open_menu
        && members.iter().any(|member| member.id == opened)
    {
        ui.ctx()
            .data_mut(|data| data.insert_temp(target_id, opened.to_owned()));
    }
    let menu_target = album
        .and_then(|members| {
            let id = ui.ctx().data(|data| data.get_temp::<String>(target_id))?;
            members.iter().find(|member| member.id == id)
        })
        .unwrap_or(message);
    let force_menu = match album {
        Some(members) => view
            .open_menu
            .is_some_and(|opened| members.iter().any(|member| member.id == opened)),
        None => view.open_menu == Some(message.id.as_str()),
    };
    let reacting = reacting
        || (album.is_some()
            && view.reaction_menu
            && view.reaction == Some(menu_target.id.as_str()));
    let width = menu_width(ui, view.locale, view.reaction_emoji, menu_target);
    let keyboard_clicked =
        bubble.clicked() && bubble.has_focus() && !ui.input(|input| input.pointer.any_click());
    let open = if right_clicked || force_menu || reacting || keyboard_clicked {
        Some(egui::SetOpenCommand::Bool(true))
    } else if bubble.clicked() {
        Some(egui::SetOpenCommand::Bool(false))
    } else {
        None
    };
    let popup = egui::Popup::menu(&bubble)
        .open_memory(open)
        .close_behavior(if reacting {
            egui::PopupCloseBehavior::IgnoreClicks
        } else {
            egui::PopupCloseBehavior::CloseOnClickOutside
        })
        .width(width);
    let popup = if reacting {
        // Keep the menu next to the picker, anchored to this message rather
        // than whichever pointer position happened to open the emoji grid.
        let screen = ui.ctx().content_rect();
        let menu = ui
            .ctx()
            .data(|data| data.get_temp::<Rect>(bubble_id.with("menu-rect")))
            .unwrap_or(bubble.rect);
        let x = menu.left().clamp(
            screen.left() + 8.0,
            (screen.right() - width - 468.0).max(screen.left() + 8.0),
        );
        popup.at_position(pos2(x, menu.top()))
    } else if force_menu || keyboard_clicked {
        popup.at_position(bubble.rect.left_top() + vec2(12.0, 8.0))
    } else {
        popup.at_pointer_fixed()
    };
    // The menu floats over the chat, not the bubble: in the bubble's own
    // colours its text would be white on white glass under ink bubbles.
    let menu_view = View {
        palette: view.chat_palette,
        ..*view
    };
    let menu = popup.show_lifted(ui.ctx(), &view.chat_palette, |ui| {
        context_menu(
            ui,
            &menu_view,
            menu_target,
            album.unwrap_or_default(),
            MenuOrigin::Chat,
            actions,
        );
    });
    if let Some(menu) = menu {
        ui.ctx()
            .data_mut(|data| data.insert_temp(bubble_id.with("menu-rect"), menu.response.rect));
    }
    // A photo hides the fill under it, so it darkens under a veil as dark
    // as the fill's shade, in the message layer so the menu stays above it.
    if shade > 0.0 {
        let veil = Color32::from_black_alpha(shade_alpha(shade));
        if let Some(photo) = photo {
            ui.painter().rect_filled(
                photo,
                CornerRadius::from(picture_radius(&palette, message)),
                veil,
            );
        }
        if let Some(first) = album.and_then(|members| members.first()) {
            // Each tile takes the seams' small radius: at the album's
            // rounder outer corners the veil reaches a hair past the
            // picture, onto the fill that has darkened already.
            let radius = ALBUM_SEAM_RADIUS.min(picture_radius(&palette, first));
            for (tile, _) in &tiles {
                ui.painter()
                    .rect_filled(*tile, CornerRadius::from(radius), veil);
            }
        }
    }
    if reacting && !egui::Popup::is_id_open(ui.ctx(), bubble_id.with("popup")) {
        actions.push(Action::ClosePicker);
    }
    // This frame's final rect, for later scrolling, with the bubble's own
    // clicks: the frame alone only senses hover, so a Ctrl-click to select
    // or a click to add to a selection would never register.
    inner.response.union(bubble)
}

/// Minimum shared width for cards inside message bubbles.
const CARD_WIDTH: f32 = 320.0;
const CAROUSEL_CARD_WIDTH: f32 = 280.0;
/// Location cards: a map preview across the top, then the details.
const LOCATION_CARD_WIDTH: f32 = 300.0;
const CAROUSEL_GAP: f32 = 8.0;

/// Returns the shared card width, bounded by [`CARD_WIDTH`] and `cap`.
fn settled_width(ui: &egui::Ui, view: &View<'_>, message: &Message, cap: f32) -> Option<f32> {
    if matches!(
        message.content,
        Content::Location { .. } | Content::LiveLocation { .. }
    ) {
        return Some(LOCATION_CARD_WIDTH.min(cap));
    }
    if let Content::Interactive {
        card: Some(card), ..
    } = &message.content
        && !card.carousel.is_empty()
    {
        // Keep short carousels, their heading and their timestamp together.
        // Wider strips still occupy the cap and scroll horizontally.
        let count = card.carousel.len();
        let cards = count as f32 * (CAROUSEL_CARD_WIDTH + 20.0);
        let gaps = count.saturating_sub(1) as f32 * CAROUSEL_GAP;
        return Some((cards + gaps).min(cap));
    }
    if let Content::Interactive {
        card: Some(card), ..
    } = &message.content
        && card.image.is_some()
    {
        return Some(CARD_WIDTH.min(cap));
    }
    if pictured_reply(&view.palette, message)
        && let Some(width) = pictured_width(ui, &view.palette, message, cap)
    {
        return Some(width.clamp(QUOTE_MIN_WIDTH.min(cap), cap));
    }
    let quoting = quote_inside(&view.palette, message);
    let card = quoting
        || match &message.content {
            Content::Text { preview, .. } => preview.is_some(),
            Content::Document { .. } | Content::Audio { .. } | Content::Poll { .. } => true,
            Content::Interactive { card, .. } => card.is_some(),
            // Videos without a poster use the file-row layout, except the
            // round ones, which always draw as a circle.
            Content::Video { note, .. } => !note && message.thumbnail.is_none(),
            _ => false,
        };
    // A plain text or caption reply shrinks to its quote and its text, not
    // to a card's fixed floor.
    let quote_only = quoting && matches!(message.content, Content::Text { preview: None, .. });
    if quote_only {
        let quote = message
            .quoted
            .as_ref()
            .map_or(0.0, |quoted| quote_natural_width(ui, view, quoted));
        let text = natural_text_width(ui, view, message, cap).unwrap_or(0.0);
        return Some(quote.max(text).clamp(QUOTE_MIN_WIDTH.min(cap), cap));
    }
    card.then(|| {
        let floor = CARD_WIDTH.min(cap).max(0.0);
        natural_text_width(ui, view, message, cap).map_or(floor, |width| width.clamp(floor, cap))
    })
}

/// Narrowest a reply bubble gets.
const QUOTE_MIN_WIDTH: f32 = 120.0;

/// Whether a message with its quote inside the bubble is a photo, a clip or a
/// sticker, which is as wide as its own shape makes it. The quote keeps to
/// that width: on a card's, a portrait photo stood beside an empty stretch.
fn pictured_reply(palette: &Palette, message: &Message) -> bool {
    quote_inside(palette, message)
        && match &message.content {
            Content::Image { .. } | Content::Sticker { .. } => true,
            Content::Video { .. } => !compact_attachment_message(message),
            _ => false,
        }
}

/// How wide the photo, clip or sticker of a message is drawn in a bubble with
/// `cap` points of room, less what it reaches past the text padding.
fn pictured_width(ui: &egui::Ui, palette: &Palette, message: &Message, cap: f32) -> Option<f32> {
    let bleed = |captioned| picture_bleed(ui, palette, message, captioned).sum().x;
    match &message.content {
        Content::Image { caption, media, .. } => {
            let bleed = bleed(caption.is_some());
            let bounds = photo_bounds(palette, message, cap - bleed);
            Some(photo_size(ui.ctx(), media, bounds).x + bleed)
        }
        Content::Video { note: true, .. } => Some(NOTE_SIDE),
        Content::Video { caption, media, .. } => {
            let bleed = bleed(caption.is_some());
            Some(clip_size(palette, message, media, cap - bleed).x + bleed)
        }
        Content::Sticker { .. } => Some(STICKER_SIDE),
        _ => None,
    }
}

/// Width a quote card wants: its name or summary on one line, whichever is
/// wider, plus the bar, padding, glyph, thumbnail and bleed `quote_block` adds.
fn quote_natural_width(ui: &egui::Ui, view: &View<'_>, quoted: &crate::model::Quoted) -> f32 {
    let who = quoted_name(view, quoted);
    let summary = markup::plain(
        &quoted.summary_in(view.locale),
        &quote_mentions(view, quoted),
    );
    let line = |text: String, font: egui::FontId| {
        ui.painter()
            .layout_no_wrap(text, font, Color32::WHITE)
            .size()
            .x
    };
    let glyph = quoted_icon(quoted).map_or(0.0, |_| QUOTE_ICON + theme::SPACE_XS);
    let text = line(who, theme::semibold(theme::TEXT_CAPTION))
        .max(glyph + line(summary, theme::regular(theme::TEXT_CAPTION)));
    let (bleed, _) = edge_card(ui, &view.palette, QUOTE_RADIUS);
    let right = if quoted_picture(view, quoted).is_some() {
        QUOTE_PICTURE + QUOTE_PICTURE_GAP
    } else {
        f32::from(QUOTE_SIDE)
    };
    text + QUOTE_BAR + f32::from(QUOTE_SIDE) + right + bleed.sum().x
}

/// Widest wrapped text row, including footer space on the last line.
fn natural_text_width(ui: &egui::Ui, view: &View<'_>, message: &Message, cap: f32) -> Option<f32> {
    let palette = view.palette;
    let text = match &message.content {
        Content::Text { text, .. } | Content::Interactive { text, .. } => text,
        Content::Image {
            caption: Some(caption),
            ..
        }
        | Content::Video {
            caption: Some(caption),
            ..
        }
        | Content::Document {
            caption: Some(caption),
            ..
        } => caption,
        _ => return None,
    };
    let style = markup::Style {
        size: BODY_SIZE,
        color: palette.text,
        secondary: palette.secondary,
        link: palette.link,
        mention: palette.accent,
        emoji: emoji_sizes(&palette, message),
    };
    let laid = markup::layout(ui, text, &mentions_of(view, message), &style, cap);
    let widest = laid
        .galley
        .rows
        .iter()
        .map(|row| row.row.size.x)
        .fold(0.0, f32::max);
    let last = laid.galley.rows.last().map_or(0.0, |row| row.row.size.x);
    let starred = view.starred.is_some_and(|ids| ids.contains(&message.id));
    let pinned = view.pins.is_some_and(|ids| ids.contains(&message.id));
    let line = status_line(ui.ctx(), view, message);
    let reserve = message_footer_width(
        ui,
        message,
        starred,
        pinned,
        &palette,
        view.time_inside,
        line.as_ref().map(|(text, _, _)| text.as_str()),
    );
    Some(if last + 8.0 + reserve <= cap {
        widest.max(last + 8.0 + reserve)
    } else {
        widest
    })
}

/// Width of a quote's accent bar.
const QUOTE_BAR: f32 = 4.0;
/// Corner radius of a quote.
const QUOTE_RADIUS: u8 = 12;
/// Room between a quote's text and the picture it quotes.
const QUOTE_PICTURE_GAP: f32 = 8.0;
/// Width of the picture at a quote's right edge: about as wide as the
/// card's two lines of text are tall with their padding.
const QUOTE_PICTURE: f32 = 44.0;
/// Size of the glyph before a quote's words that says what kind of message
/// it quotes.
const QUOTE_ICON: f32 = theme::TEXT_CAPTION;

/// How tall a line of a quote's text is.
fn caption_height(ui: &egui::Ui) -> f32 {
    ui.fonts_mut(|fonts| fonts.row_height(&theme::regular(theme::TEXT_CAPTION)))
}

/// What a quoted message says, on one line after the glyph of its kind.
fn quoted_line(ui: &mut egui::Ui, glyph: Option<Icon>, summary: &str, color: Color32) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), caption_height(ui)),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = theme::SPACE_XS;
            if let Some(glyph) = glyph {
                theme::icon(ui, glyph, QUOTE_ICON, color);
            }
            widgets::rich_text(ui, summary, theme::regular(theme::TEXT_CAPTION), color);
        },
    );
}

/// Who wrote the message a reply quotes.
fn quoted_name(view: &View<'_>, quoted: &crate::model::Quoted) -> String {
    if view.me == Some(quoted.sender.as_str()) {
        crate::i18n::gettext(view.locale, "You").into_owned()
    } else {
        (view.names_or)(&quoted.sender, quoted.sender_name.as_deref())
    }
}

/// The glyph for the kind of message a reply quotes, as the chat list leads
/// its preview with. Text has none.
fn quoted_icon(quoted: &crate::model::Quoted) -> Option<Icon> {
    if quoted.labelled == Some(false) {
        return None;
    }
    let label = crate::model::summary_label_of(&quoted.summary)?;
    super::chats::label_icon(label).map(|(icon, _)| icon)
}

/// The message a quote points at, when it is loaded in this chat.
fn quoted_original<'a>(view: &View<'a>, quoted: &crate::model::Quoted) -> Option<&'a Message> {
    if quoted.chat.is_some() {
        return None;
    }
    view.messages.iter().rev().find(|row| row.id == quoted.id)
}

/// The thumbnail of the photo or video a quote points at, when that message
/// is loaded in this chat, as WhatsApp shows it beside the quoted words.
fn quoted_picture<'a>(view: &View<'a>, quoted: &crate::model::Quoted) -> Option<&'a [u8]> {
    let original = quoted_original(view, quoted)?;
    if !matches!(
        original.content,
        Content::Image { .. } | Content::Video { .. }
    ) {
        return None;
    }
    original
        .thumbnail
        .as_deref()
        .filter(|bytes| !bytes.is_empty())
}

/// Draws the picture a quote points at in `slot`.
fn paint_quoted_picture(
    ui: &egui::Ui,
    view: &View<'_>,
    quoted: &crate::model::Quoted,
    bytes: &[u8],
    slot: Rect,
    corners: CornerRadius,
) {
    let video = quoted_original(view, quoted)
        .is_some_and(|original| matches!(original.content, Content::Video { .. }));
    paint_small_picture(ui, (&view.chat.id, &quoted.id), bytes, slot, corners, video);
}

/// Draws the thumbnail of `message` in `chat`, both by their ids, in `slot`,
/// cropped to its middle. A video's carries a play mark.
fn paint_small_picture(
    ui: &egui::Ui,
    (chat, message): (&str, &str),
    bytes: &[u8],
    slot: Rect,
    corners: CornerRadius,
    video: bool,
) {
    // The same key the photo's own bubble draws with, so both share a texture.
    let uri = thumbnail_uri(ui.ctx(), chat, message, bytes);
    if let Ok(egui::load::TexturePoll::Ready { texture }) =
        egui::Image::new(uri).load_for_size(ui.ctx(), slot.size())
    {
        egui::Image::from_texture(texture)
            .uv(super::bubbles::cover_uv(texture.size, slot.size()))
            .corner_radius(corners)
            .paint_at(ui, slot);
    }
    if video {
        paint_play_mark(ui, slot);
    }
}

/// How dark the disc under a small play mark is.
const PLAY_MARK_SCRIM: u8 = 140;

/// The play mark over a video's small picture, so it is not taken for a
/// photo.
fn paint_play_mark(ui: &egui::Ui, slot: Rect) {
    let side = (slot.size().min_elem() * 0.5).min(theme::SPACE_XL);
    ui.painter().circle_filled(
        slot.center(),
        side / 2.0,
        Color32::from_black_alpha(PLAY_MARK_SCRIM),
    );
    theme::paint_icon(ui, Icon::Play, slot, side * 0.55, Color32::WHITE);
}

/// Goes to the message a quote points at, in this chat or the one it was
/// quoted from.
fn follow_quote(quoted: &crate::model::Quoted, actions: &mut Vec<Action>) {
    if let Some(chat) = &quoted.chat {
        actions.push(Action::OpenMessage {
            chat: chat.clone(),
            message: quoted.id.clone(),
        });
    } else {
        actions.push(Action::ScrollTo(quoted.id.clone()));
    }
}

/// Draws a stored quote and routes navigation to its source conversation.
/// How a quoted reply is coloured inside its bubble.
#[derive(Clone, Copy, Debug, PartialEq)]
struct QuoteColours {
    fill: Color32,
    bar: Color32,
    name: Color32,
    text: Color32,
}

/// The quote's colours, in the styles that keep it inside the bubble. On your
/// own bubble in a strong colour it is all white: a bold white name, its text
/// and the bar at 60% and the fill a 15% white wash. WhatsApp uses the flat
/// fills and blues of the macOS app. Elsewhere the bar and name take `tint`,
/// the quoted sender's colour, over the window's.
fn quote_colours(palette: &Palette, own: bool, tint: impl FnOnce() -> Color32) -> QuoteColours {
    if own && palette.own_bubble_inverted() {
        return QuoteColours {
            fill: Color32::WHITE.gamma_multiply(0.15),
            bar: Color32::WHITE.gamma_multiply(0.6),
            name: Color32::WHITE,
            text: Color32::WHITE.gamma_multiply(0.6),
        };
    }
    // The macOS app's quote block: a flat fill on each bubble, and one blue
    // for the bar and the name (a deeper blue on a light outgoing bubble).
    if palette.whatsapp {
        let (fill, blue) = if palette.dark {
            (
                if own {
                    Color32::from_rgb(0x1e, 0x3d, 0x2e)
                } else {
                    Color32::from_rgb(0x1d, 0x1e, 0x1e)
                },
                Color32::from_rgb(0x70, 0xbb, 0xe6),
            )
        } else if own {
            (
                Color32::from_rgb(0xdc, 0xf3, 0xd3),
                Color32::from_rgb(0x37, 0x7c, 0xb0),
            )
        } else {
            (
                Color32::from_rgb(0xf6, 0xf6, 0xf6),
                Color32::from_rgb(0x02, 0x63, 0xcb),
            )
        };
        return QuoteColours {
            fill,
            bar: blue,
            name: blue,
            text: palette.secondary,
        };
    }
    let tint = tint();
    QuoteColours {
        fill: palette.window.gamma_multiply(0.35),
        bar: tint,
        name: tint,
        text: palette.secondary,
    }
}

fn quote_block(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    quoted: &crate::model::Quoted,
    width: f32,
    actions: &mut Vec<Action>,
) {
    let palette = view.palette;
    let mine = view.me == Some(quoted.sender.as_str());
    let who = quoted_name(view, quoted);
    let summary = markup::plain(
        &quoted.summary_in(view.locale),
        &quote_mentions(view, quoted),
    );
    // As in WhatsApp, the bar and name take the quoted sender's colour, the
    // one their name has in groups, kept readable on this bubble.
    let bubble = if message.from_me {
        palette.bubble_out
    } else {
        palette.bubble_in
    };
    let colours = quote_colours(&palette, message.from_me, || {
        theme::readable_on(
            bubble,
            if mine {
                palette.accent
            } else {
                palette.sender(crate::util::hue(&quoted.sender))
            },
            palette.text,
            3.0,
        )
    });
    let (bleed, radius) = edge_card(ui, &palette, QUOTE_RADIUS);
    // A file card's bubble has only the thin rim around it, which the quote
    // keeps too: reaching past it, its bar stood out of the bubble.
    let bleed = if compact_attachment_message(message) {
        Margin::ZERO
    } else {
        bleed
    };
    let picture = quoted_picture(view, quoted);
    let glyph = quoted_icon(quoted);
    // The same room on both sides of the text: after the bar and before the
    // card's right edge, or the picture.
    let padding = Margin {
        left: QUOTE_BAR as i8 + QUOTE_SIDE,
        right: if picture.is_some() {
            (QUOTE_PICTURE + QUOTE_PICTURE_GAP) as i8
        } else {
            QUOTE_SIDE
        },
        top: 6,
        bottom: 7,
    };
    let response = Frame::new()
        .fill(colours.fill)
        .corner_radius(CornerRadius::same(radius))
        .outer_margin(bleed)
        .inner_margin(padding)
        .show(ui, |ui| {
            // Include frame margins in the settled width. Use a bounded,
            // left-aligned layout because own bubbles inherit right-to-left flow.
            let inner_width = (width - bleed.sum().x - padding.sum().x).max(0.0);
            ui.allocate_ui_with_layout(
                vec2(inner_width, 0.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(inner_width);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    widgets::rich_text(
                        ui,
                        &who,
                        theme::semibold(theme::TEXT_CAPTION),
                        colours.name,
                    );
                    quoted_line(ui, glyph, &summary, colours.text);
                },
            );
        })
        .response;
    let card = response.rect - bleed;
    if let Some(bytes) = picture {
        let slot = card.with_min_x(card.max.x - QUOTE_PICTURE);
        let corners = CornerRadius {
            nw: 0,
            sw: 0,
            ne: radius,
            se: radius,
        };
        paint_quoted_picture(ui, view, quoted, bytes, slot, corners);
    }
    // The bar is the card's own left edge, cut to its rounded corners.
    widgets::quote_bar(
        ui.painter(),
        card,
        f32::from(radius),
        QUOTE_BAR,
        colours.bar,
    );
    ui.ctx().data_mut(|data| {
        data.insert_temp(bubble_id(&view.chat.id, &message.id).with("quote"), card);
    });
    let response = ui
        .interact(
            card,
            ui.id().with(("quote", &message.id, &quoted.id)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        follow_quote(quoted, actions);
    }
}

/// Diameter of the tinted disc behind a call entry's glyph.
const CALL_BADGE: f32 = 36.0;
/// Size of the glyph inside it.
const CALL_GLYPH: f32 = 18.0;
/// Room between the disc and the words.
const CALL_BADGE_GAP: f32 = 10.0;
/// Room between the title and the line under it.
const CALL_LINE_GAP: f32 = 2.0;
/// Height of the time's line, as [`footer`] draws it.
const FOOTER_HEIGHT: f32 = 15.0;
/// A call entry's title, a point under the body text, so it does not
/// tower over the detail beneath it.
const CALL_TITLE: f32 = 13.0;
/// A call entry's detail ("Answered on another device"), half a point over
/// the caption size, so the two lines read as one pair.
const CALL_DETAIL: f32 = 12.5;

/// Draws a call entry: the glyph and the words in a chip, the time on the
/// detail's line when there is one and on the title's line when there is
/// not. A tap calls back the same way, with video when the call carried it.
/// Painted at measured positions inside one allocation, so an own bubble's
/// right-to-left layout cannot reorder or stretch it. Returns the time's
/// slot, or `None` when the time needs a line of its own.
#[expect(clippy::too_many_arguments)]
fn call_entry(
    ui: &mut egui::Ui,
    palette: &Palette,
    entry: &super::calls::Entry,
    locale: crate::i18n::Locale,
    tint: Color32,
    width: f32,
    reserve: f32,
    chat: &str,
    message_id: &str,
    can_call: bool,
    actions: &mut Vec<Action>,
) -> Option<Rect> {
    let title = entry.title(locale);
    let detail = entry.detail(locale);
    let title_galley =
        ui.painter()
            .layout_no_wrap(title.clone(), theme::medium(CALL_TITLE), palette.text);
    let detail_galley = detail.as_ref().map(|detail| {
        ui.painter().layout_no_wrap(
            detail.clone(),
            theme::regular(CALL_DETAIL),
            palette.secondary,
        )
    });
    let title_width = title_galley.size().x;
    let detail_width = detail_galley.as_ref().map_or(0.0, |galley| galley.size().x);
    // The time follows the words on their line, 8 points after them. With a
    // detail that line is the detail's; without one it is the title's, so a
    // missed call's clock lines up with its label.
    let lead = CALL_BADGE + CALL_BADGE_GAP;
    let usable = (width - CALL_CHIP_PAD_X * 2.0).max(0.0);
    let inline = if detail_galley.is_some() {
        lead + detail_width + 8.0 + reserve <= usable
    } else {
        lead + title_width + 8.0 + reserve <= usable
    };
    let text_span = if detail_galley.is_none() {
        if inline {
            title_width + 8.0 + reserve
        } else {
            title_width
        }
    } else if inline {
        title_width.max(detail_width + 8.0 + reserve)
    } else {
        title_width.max(detail_width)
    };
    let second_height = match (&detail_galley, inline) {
        (Some(galley), true) => galley.size().y.max(FOOTER_HEIGHT),
        (Some(galley), false) => galley.size().y,
        (None, _) => 0.0,
    };
    let block_height = title_galley.size().y
        + if second_height > 0.0 {
            CALL_LINE_GAP + second_height
        } else {
            0.0
        };
    let content_width = lead + text_span + CALL_CHIP_PAD_X * 2.0;
    // Span the bubble when a sender's name above made it wider, so the time
    // keeps to the bubble's end as it does under text.
    let row_width = content_width
        .max(ui.min_rect().width())
        .min(width.max(content_width));
    let row_height = block_height.max(CALL_BADGE) + CALL_CHIP_PAD_Y * 2.0;
    let sense = if can_call {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(row_width, row_height), sense);
    response.widget_info(|| {
        let label = match &detail {
            Some(detail) => format!("{title}, {detail}"),
            None => title.clone(),
        };
        egui::WidgetInfo::labeled(egui::WidgetType::Label, true, label)
    });
    if can_call {
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            let chat = chat.to_owned();
            actions.push(if entry.video {
                Action::StartVideoCall(chat)
            } else {
                Action::StartCall(chat)
            });
        }
    }
    ui.ctx().data_mut(|data| {
        data.insert_temp(bubble_id(chat, message_id).with("call-box"), rect);
    });
    let content_left = rect.left() + CALL_CHIP_PAD_X;
    let content_right = rect.right() - CALL_CHIP_PAD_X;
    let badge = Rect::from_center_size(
        pos2(content_left + CALL_BADGE / 2.0, rect.center().y),
        Vec2::splat(CALL_BADGE),
    );
    let text_left = badge.right() + CALL_BADGE_GAP;
    let top = rect.center().y - block_height / 2.0;
    let second_top = top + title_galley.size().y + CALL_LINE_GAP;
    let second_middle = second_top + second_height / 2.0;
    // No detail: the title, the glyph and the time share one centre. A
    // detail keeps the time on its own line.
    let time_middle = if detail_galley.is_some() {
        second_middle
    } else {
        rect.center().y
    };
    if ui.is_rect_visible(rect) {
        // Each corner the bubble's own less the room between them, so the
        // two outlines run parallel.
        let pad = CALL_BUBBLE_PAD.unsigned_abs();
        let bubble = bubble_id(chat, message_id).with("corners");
        let corners = ui
            .ctx()
            .data(|data| data.get_temp::<CornerRadius>(bubble))
            .map_or(CornerRadius::same(CALL_CHIP_RADIUS), |outer| CornerRadius {
                nw: outer.nw.saturating_sub(pad),
                ne: outer.ne.saturating_sub(pad),
                sw: outer.sw.saturating_sub(pad),
                se: outer.se.saturating_sub(pad),
            });
        ui.painter().rect_filled(rect, corners, CALL_CHIP_FILL);
        ui.painter()
            .circle_filled(badge.center(), CALL_BADGE / 2.0, tint.gamma_multiply(0.16));
        theme::paint_icon(
            ui,
            entry.icon(),
            Rect::from_center_size(badge.center(), Vec2::splat(CALL_GLYPH)),
            CALL_GLYPH,
            tint,
        );
        ui.painter()
            .galley(pos2(text_left, top), title_galley, palette.text);
        if let Some(galley) = detail_galley {
            let at = pos2(text_left, second_middle - galley.size().y / 2.0);
            ui.painter().galley(at, galley, palette.secondary);
        }
    }
    inline.then(|| {
        Rect::from_min_size(
            pos2(content_right - reserve, time_middle - FOOTER_HEIGHT / 2.0),
            vec2(reserve, FOOTER_HEIGHT),
        )
    })
}

/// Keeps row contents left-to-right inside right-aligned own bubbles.
fn mirrored_row(
    ui: &mut egui::Ui,
    own: bool,
    first: impl FnOnce(&mut egui::Ui),
    second: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        if own {
            second(ui);
            first(ui);
        } else {
            first(ui);
            second(ui);
        }
    });
}

/// A message we scheduled on the phone, until it goes out: what it says, and
/// under it when WhatsApp sends it.
fn scheduled_row(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    at: i64,
    text: &str,
    width: f32,
    actions: &mut Vec<Action>,
) {
    let palette = view.palette;
    let when = crate::i18n::gettext(view.locale, "Scheduled: {time}")
        .replace("{time}", &crate::util::due_stamp(view.locale, at));
    if !text.is_empty() {
        rich_body(ui, view, message, text, width, None, None, actions);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        theme::icon(ui, Icon::Clock, 13.0, palette.secondary);
        theme::text(
            ui,
            when,
            theme::regular(theme::TEXT_CAPTION),
            palette.secondary,
        );
    });
}

/// Size of the sign before "This message was deleted".
const REVOKED_ICON: f32 = 14.0;

/// "This message was deleted" after its sign, on one line, with the time
/// beside the words when it is drawn in the bubble and fits, as it sits
/// after a line of text: the bubble is no taller than a one-line message.
/// Returns where the time goes, if on this line.
fn revoked(ui: &mut egui::Ui, palette: &Palette, width: f32, reserve: Option<f32>) -> Option<Rect> {
    const LABEL: &str = "This message was deleted";
    let font = theme::regular(theme::TEXT_BODY);
    let words = ui
        .painter()
        .layout_no_wrap(LABEL.to_owned(), font.clone(), palette.secondary);
    let gap = ui.spacing().item_spacing.x;
    let used = REVOKED_ICON + gap + words.size().x;
    let inline = reserve.filter(|reserve| used + 8.0 + reserve <= width);
    let height = ui
        .fonts_mut(|fonts| fonts.row_height(&font))
        .max(REVOKED_ICON);
    let (rect, response) = ui.allocate_exact_size(
        vec2(used + inline.map_or(0.0, |reserve| 8.0 + reserve), height),
        Sense::hover(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, LABEL));
    if ui.is_rect_visible(rect) {
        theme::paint_icon(
            ui,
            Icon::Ban,
            Rect::from_min_size(
                pos2(rect.left(), rect.center().y - REVOKED_ICON / 2.0),
                Vec2::splat(REVOKED_ICON),
            ),
            REVOKED_ICON,
            palette.dim,
        );
        ui.painter().galley(
            pos2(
                rect.left() + REVOKED_ICON + gap,
                rect.center().y - words.size().y / 2.0,
            ),
            words,
            palette.secondary,
        );
    }
    inline.map(|reserve| {
        Rect::from_min_size(
            pos2(
                rect.right() - reserve,
                rect.center().y - FOOTER_HEIGHT / 2.0,
            ),
            vec2(reserve, FOOTER_HEIGHT),
        )
    })
}

/// Size of the forwarded label's arrow.
const FORWARDED_ICON: f32 = 14.0;
/// Gap between the forwarded label's arrow and its word.
const FORWARDED_GAP: f32 = 4.0;
/// Height of the forwarded label's line: its word's height, without the
/// taller line an icon and a label in a row would take.
const FORWARDED_HEIGHT: f32 = 15.0;

/// Reserves the line for a forwarded message's label at the top of its
/// bubble and returns that space with the laid-out word, for
/// [`paint_forwarded_label`] once the bubble's contents are measured.
fn forwarded_label(ui: &mut egui::Ui, palette: &Palette) -> (Rect, std::sync::Arc<egui::Galley>) {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        "Forwarded",
        0.0,
        egui::TextFormat {
            font_id: theme::regular(theme::TEXT_CAPTION),
            color: palette.dim,
            italics: true,
            ..Default::default()
        },
    );
    let galley = ui.painter().layout_job(job);
    let width = FORWARDED_ICON + FORWARDED_GAP + galley.size().x;
    let (reserved, response) =
        ui.allocate_exact_size(vec2(width, FORWARDED_HEIGHT), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, "Forwarded"));
    // Sit closer to what follows than the bubble's usual spacing.
    ui.add_space(-1.0);
    (reserved, galley)
}

/// Paints a forwarded label with its left edge at `at`, as WhatsApp does:
/// at the start of the bubble on either side. Returns where it went.
fn paint_forwarded_label(
    ui: &egui::Ui,
    palette: &Palette,
    at: egui::Pos2,
    galley: std::sync::Arc<egui::Galley>,
) -> Rect {
    let rect = Rect::from_min_size(
        at,
        vec2(
            FORWARDED_ICON + FORWARDED_GAP + galley.size().x,
            FORWARDED_HEIGHT,
        ),
    );
    let icon = Rect::from_min_size(
        pos2(rect.left(), rect.center().y - FORWARDED_ICON / 2.0),
        Vec2::splat(FORWARDED_ICON),
    );
    theme::paint_icon(ui, Icon::Forward, icon, FORWARDED_ICON, palette.dim);
    ui.painter().galley(
        pos2(
            icon.right() + FORWARDED_GAP,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        palette.dim,
    );
    rect
}

/// Painted size of the star mark in the bubble footer.
const FOOTER_MARK: f32 = 13.0;
/// One gap: time to the mark.
const FOOTER_MARK_GAP: f32 = 8.0;
/// Room one visible mark keeps next to the clock.
const FOOTER_MARK_SLOT: f32 = FOOTER_MARK + FOOTER_MARK_GAP;
/// The word beside a pinned message's pin mark, in the accent, so a pin
/// stands out while scrolling a long chat. Unlocalised, as "edited" is.
const PINNED_WORD: &str = "Pinned";
/// Gap between the pin mark and its word.
const PINNED_WORD_GAP: f32 = 3.0;

/// The pin mark's word, laid out at the footer's size.
fn pinned_word(ui: &egui::Ui, colour: Color32) -> std::sync::Arc<egui::Galley> {
    ui.painter().layout_no_wrap(
        PINNED_WORD.to_owned(),
        theme::regular(theme::TEXT_MICRO),
        colour,
    )
}

/// Room a pinned message's mark and word keep next to the clock.
fn pin_mark_slot(ui: &egui::Ui) -> f32 {
    FOOTER_MARK_SLOT + PINNED_WORD_GAP + pinned_word(ui, Color32::WHITE).size().x
}

/// Paints a pinned message's mark and word in the slot that ends at `x`, and
/// returns where the slot starts.
fn paint_pin_mark(ui: &egui::Ui, x: f32, centre_y: f32, colour: Color32) -> f32 {
    let x = x - pin_mark_slot(ui);
    theme::paint_icon(
        ui,
        Icon::Pin,
        Rect::from_center_size(
            pos2(x + FOOTER_MARK / 2.0, centre_y),
            Vec2::splat(FOOTER_MARK),
        ),
        FOOTER_MARK,
        colour,
    );
    let word = pinned_word(ui, colour);
    ui.painter().galley(
        pos2(
            x + FOOTER_MARK + PINNED_WORD_GAP,
            centre_y - word.size().y / 2.0,
        ),
        word,
        colour,
    );
    x
}

/// The clock's own width at the footer's size: the floor a footer starts from,
/// and the one part of it that depends on the reader's clock format.
fn clock_width(ui: &egui::Ui, message: &Message) -> f32 {
    ui.painter()
        .layout_no_wrap(
            crate::util::clock(message.timestamp),
            theme::regular(theme::TEXT_MICRO),
            Color32::WHITE,
        )
        .size()
        .x
}

/// Width of the message footer, including the room its marks take.
#[cfg(test)]
fn footer_width(ui: &egui::Ui, message: &Message, starred: bool, pinned: bool) -> f32 {
    footer_width_with(ui, message, starred, pinned, None)
}

/// Whether the message's time and ticks sit over its picture rather than
/// on a line of their own: a picture without a caption, as in WhatsApp.
fn time_over_picture(message: &Message) -> bool {
    matches!(message.content, Content::Image { caption: None, .. })
}

/// The ticks a message in this view shows (see [`display_delivery`]).
fn shown_delivery(view: &View<'_>, message: &Message) -> Delivery {
    display_delivery(
        message.status,
        message.from_me,
        view.chat.kind,
        view.account_receipts_off,
    )
}

/// A DM read receipt is not visible in WhatsApp when our account has read
/// receipts off. Keep the archived status intact, but match that display here.
pub(super) fn display_delivery(
    status: Delivery,
    from_me: bool,
    chat_kind: crate::model::ChatKind,
    account_receipts_off: bool,
) -> Delivery {
    if account_receipts_off
        && chat_kind == crate::model::ChatKind::Direct
        && from_me
        && status == Delivery::Read
    {
        Delivery::Delivered
    } else {
        status
    }
}

/// Whether a picture or clip stands without a bubble, as Messages and
/// WhatsApp now draw a photo or a video with nothing else in its message: it
/// takes the bubble's round shape itself. A caption, a quote or the
/// forwarded label keeps the bubble around it, in Zeus's thin even ring;
/// Messages stands the quote over the photo, which stays without one.
fn bare_picture(palette: &Palette, message: &Message) -> bool {
    match palette.bubbles {
        theme::BubbleStyle::Nothing => false,
        theme::BubbleStyle::Messages => uncaptioned_picture(message) && !message.forwarded,
        theme::BubbleStyle::WhatsApp => compact_picture_message(message),
    }
}

/// Whether a bubble's time and ticks sit over its picture: a photo without
/// a caption, and a clip that stands without a bubble.
fn time_over_media(palette: &Palette, message: &Message) -> bool {
    time_over_picture(message) || bare_picture(palette, message)
}

/// How round a picture's corners are: a bubble's, when it has none.
fn picture_radius(palette: &Palette, message: &Message) -> f32 {
    if bare_picture(palette, message) {
        f32::from(bubble_radius(palette))
    } else if palette.bubbles == theme::BubbleStyle::Nothing
        && (compact_picture_message(message)
            || message.quoted.is_some()
            || message.forwarded
            || matches!(
                message.content,
                Content::Image {
                    caption: Some(_),
                    ..
                } | Content::Video {
                    caption: Some(_),
                    ..
                }
            ))
    {
        f32::from(widgets::NOTHING_BUBBLE_RADIUS) - f32::from(CARD_RING)
    } else if palette.bubbles == theme::BubbleStyle::Nothing {
        // The few points a sticker or a clip still loading keeps rounded.
        f32::from(widgets::BUBBLE_RADIUS) - 4.0
    } else {
        // The bubble's own corners less Zeus's even ring round the picture.
        f32::from(bubble_radius(palette)) - f32::from(CARD_RING)
    }
}

/// Space between a picture's edges and the time drawn over it: the scrim
/// around the time keeps a few points clear of the rounded corner.
const OVER_PICTURE_INSET: Vec2 = vec2(10.0, 6.0);

/// Paints the time and ticks over the bottom corner of a picture without a
/// caption, in white on a soft dark scrim so they read on any picture.
fn footer_over_picture(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    picture: Rect,
    starred: bool,
    pinned: bool,
    actions: &mut Vec<Action>,
) {
    let font = theme::regular(theme::TEXT_MICRO);
    let line = status_line(ui.ctx(), view, message);
    let presence = line
        .as_ref()
        .map(|(_, _, presence)| *presence)
        .unwrap_or(1.0);
    let shown = line
        .as_ref()
        .map(|(_, delivery, _)| *delivery)
        .unwrap_or_else(|| shown_delivery(view, message));
    let status = line.map(|(text, _, _)| text);
    let time = ui.painter().layout_no_wrap(
        crate::util::clock(message.timestamp),
        font.clone(),
        Color32::WHITE,
    );
    let time_width = status
        .as_deref()
        .map_or(time.size().x, |text| status_span(ui, text, font.size));
    let failed = not_sent(message).then(|| {
        ui.painter().layout_no_wrap(
            NOT_SENT.to_owned(),
            theme::medium(theme::TEXT_MICRO),
            Color32::WHITE,
        )
    });
    let tick_width = if status.is_none() && keeps_glyph(message) {
        19.0
    } else {
        0.0
    };
    let marks =
        if starred { FOOTER_MARK_SLOT } else { 0.0 } + if pinned { pin_mark_slot(ui) } else { 0.0 };
    let width = time_width
        + failed.as_ref().map_or(0.0, |galley| galley.size().x + 6.0)
        + tick_width
        + marks;
    // A narrow picture (a tall sticker, a small photo) cannot hold the whole
    // time and ticks, so the bubble widens until it can.
    let needed = width + OVER_PICTURE_INSET.x * 2.0;
    let narrow = needed > picture.width();
    let picture = Rect::from_min_size(
        picture.min,
        vec2(picture.width().max(needed), picture.height()),
    );
    // Only then: a picture that reaches into the bubble's padding already
    // has the bubble around it.
    if narrow {
        ui.expand_to_include_x(picture.right());
    }
    let row = Rect::from_min_max(
        pos2(
            picture.right() - OVER_PICTURE_INSET.x - width,
            picture.bottom() - OVER_PICTURE_INSET.y - 15.0,
        ),
        picture.right_bottom() - OVER_PICTURE_INSET,
    );
    if ui.is_rect_visible(picture) {
        let scrim = row.expand2(vec2(6.0, 2.0)).intersect(picture);
        ui.painter()
            .rect_filled(scrim, scrim.height() / 2.0, Color32::from_black_alpha(110));
    }
    let mut x = row.right();
    if status.is_none() && keeps_glyph(message) {
        let ticks = Rect::from_center_size(pos2(x - 7.5, row.center().y), Vec2::splat(15.0));
        // Pops as the status advances, like the ticks under a bubble's text.
        tick_motion(ui, view, message, shown, ticks, Color32::WHITE);
        x -= tick_width;
    }
    x -= time_width;
    if let Some(text) = &status {
        // Our own word, easing in as the state moves on.
        paint_status_label(
            ui,
            view,
            message,
            shown,
            text,
            (row.right(), row.center().y),
            &font,
            Color32::WHITE,
            presence,
        );
    } else {
        ui.painter().galley(
            pos2(x, row.center().y - time.size().y / 2.0),
            time,
            Color32::WHITE,
        );
    }
    let status =
        Rect::from_x_y_ranges(x..=row.right(), row.center().y - 7.5..=row.center().y + 7.5);
    status_opens_info(ui, view, message, status, actions);
    if let Some(failed) = failed {
        x -= failed.size().x + 6.0;
        let label = Rect::from_min_size(
            pos2(x, row.center().y - failed.size().y / 2.0),
            failed.size(),
        );
        ui.painter().galley(label.min, failed, Color32::WHITE);
        let status = Rect::from_min_max(label.min, pos2(row.right(), label.max.y));
        let response = ui.interact(
            status,
            ui.id().with(("not-sent", &message.id)),
            Sense::hover(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Label, true, NOT_SENT_HINT)
        });
        response.on_hover_text(NOT_SENT_HINT);
    }
    if pinned {
        x = paint_pin_mark(ui, x, row.center().y, Color32::WHITE);
    }
    if starred {
        x -= FOOTER_MARK_SLOT;
        theme::paint_icon(
            ui,
            Icon::StarFill,
            Rect::from_center_size(
                pos2(x + FOOTER_MARK / 2.0, row.center().y),
                Vec2::splat(FOOTER_MARK),
            ),
            FOOTER_MARK,
            theme::STAR,
        );
    }
    ui.ctx().data_mut(|data| {
        data.insert_temp(footer_id(&message.chat, &message.id), row);
    });
}

/// Where a message's time and ticks were drawn, for layout tests.
pub fn footer_id(chat: &str, message: &str) -> egui::Id {
    bubble_id(chat, message).with("footer")
}

/// Whether "Message info" has receipts to show: our own sent message.
fn has_message_info(message: &Message) -> bool {
    message.from_me
        && !matches!(message.content, Content::Revoked)
        && !matches!(
            message.status,
            Delivery::None | Delivery::Pending | Delivery::Failed
        )
}

/// Clicking our time and ticks opens "Message info", as in WhatsApp.
fn status_opens_info(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    status: Rect,
    actions: &mut Vec<Action>,
) {
    if !has_message_info(message) {
        return;
    }
    let label = crate::i18n::gettext(view.locale, "Message info");
    let response = ui.interact(
        status.expand(2.0),
        ui.id().with(("status", &message.id)),
        Sense::click(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(&*label);
    if response.clicked() {
        actions.push(Action::ShowDialog(Dialog::MessageInfo {
            chat: message.chat.clone(),
            message: message.id.clone(),
        }));
    }
}

fn not_sent(message: &Message) -> bool {
    message.from_me && message.status == Delivery::Failed
}

/// Paints the time and ticks at the bubble's right edge without widening it.
fn footer(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    slot: Option<Rect>,
    starred: bool,
    pinned: bool,
    actions: &mut Vec<Action>,
) {
    let palette = &view.palette;
    if !view.time_inside {
        reference_footer_marks(ui, message, slot, starred, pinned, palette);
        return;
    }
    let font = theme::regular(theme::TEXT_MICRO);
    let line = status_line(ui.ctx(), view, message);
    let presence = line
        .as_ref()
        .map(|(_, _, presence)| *presence)
        .unwrap_or(1.0);
    let shown = line
        .as_ref()
        .map(|(_, delivery, _)| *delivery)
        .unwrap_or_else(|| shown_delivery(view, message));
    let status = line.map(|(text, _, _)| text);
    // The word and time are never the read blue; only the ticks are.
    let time_colour = palette.secondary;
    let time = ui.painter().layout_no_wrap(
        crate::util::clock(message.timestamp),
        font.clone(),
        time_colour,
    );
    let time_width = status
        .as_deref()
        .map_or(time.size().x, |text| status_span(ui, text, font.size));
    let edited = message.edited.then(|| {
        ui.painter()
            .layout_no_wrap("edited".to_owned(), font.clone(), palette.dim)
    });
    // A red dot alone does not say what went wrong or what to do. The word
    // uses the text colour: the danger red on an outgoing bubble is too faint
    // to read, and the red icon beside it already carries the alarm.
    let failed = not_sent(message).then(|| {
        ui.painter().layout_no_wrap(
            NOT_SENT.to_owned(),
            theme::medium(theme::TEXT_MICRO),
            palette.text,
        )
    });
    let tick_width = if status.is_none() && keeps_glyph(message) {
        19.0
    } else {
        0.0
    };
    let width = time_width
        + edited.as_ref().map_or(0.0, |galley| galley.size().x + 4.0)
        + failed.as_ref().map_or(0.0, |galley| galley.size().x + 6.0)
        + tick_width;
    let rect = match slot {
        Some(slot) => slot,
        None => {
            let row_width = ui.min_rect().width().max(width);
            let (rect, _) = ui.allocate_exact_size(vec2(row_width, 15.0), Sense::hover());
            rect
        }
    };
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            footer_id(&message.chat, &message.id),
            Rect::from_min_max(pos2(rect.right() - width, rect.top()), rect.max),
        );
    });
    let mut x = rect.right();
    if status.is_none() && keeps_glyph(message) {
        let ticks = Rect::from_center_size(pos2(x - 7.5, rect.center().y), Vec2::splat(15.0));
        tick_motion(ui, view, message, shown, ticks, view.palette.secondary);
        x -= tick_width;
    }
    x -= time_width;
    if let Some(text) = &status {
        // Our own word, easing in as the state moves on.
        paint_status_label(
            ui,
            view,
            message,
            shown,
            text,
            (rect.right(), rect.center().y),
            &font,
            time_colour,
            presence,
        );
    } else {
        ui.painter().galley(
            pos2(x, rect.center().y - time.size().y / 2.0),
            time,
            palette.secondary,
        );
    }
    let status = Rect::from_x_y_ranges(
        x..=rect.right(),
        rect.center().y - 7.5..=rect.center().y + 7.5,
    );
    status_opens_info(ui, view, message, status, actions);
    if pinned {
        // Left of the clock, in the room `footer_width` counted for it.
        x = paint_pin_mark(ui, x, rect.center().y, palette.accent);
    }
    if let Some(edited) = edited {
        x -= edited.size().x + 4.0;
        ui.painter().galley(
            pos2(x, rect.center().y - edited.size().y / 2.0),
            edited,
            palette.dim,
        );
    }
    if let Some(failed) = failed {
        x -= failed.size().x + 6.0;
        let label = Rect::from_min_size(
            pos2(x, rect.center().y - failed.size().y / 2.0),
            failed.size(),
        );
        ui.painter().galley(label.min, failed, palette.text);
        // Explain on hover and to screen readers; hovering takes no clicks
        // from the bubble.
        let status = Rect::from_min_max(label.min, pos2(rect.right(), label.max.y));
        let response = ui.interact(
            status,
            ui.id().with(("not-sent", &message.id)),
            Sense::hover(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Label, true, NOT_SENT_HINT)
        });
        response.on_hover_text(NOT_SENT_HINT);
    }
    if starred {
        x -= FOOTER_MARK_SLOT;
        theme::paint_icon(
            ui,
            Icon::StarFill,
            Rect::from_center_size(
                pos2(x + FOOTER_MARK / 2.0, rect.center().y),
                Vec2::splat(FOOTER_MARK),
            ),
            FOOTER_MARK,
            theme::STAR,
        );
    }
}

/// The message's reactions: one pill in the row with its four most used
/// emoji, or in the Messages style a disc over the balloon, at `disc`, with
/// the most used one. No counts. Clicking it lists who reacted with what.
fn reactions(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    disc: Option<Rect>,
    actions: &mut Vec<Action>,
) {
    let palette = view.palette;
    let counts = super::reaction_list::tally(message);
    let mine = message.reactions.iter().any(|reaction| reaction.from_me);
    // The pill pops in when a reaction arrives live and pops again when its
    // emoji or counts change. The first sight of a message only records.
    let now = ui.input(|input| input.time);
    let calm = crate::motion::reduced(ui.ctx());
    let tally_id = egui::Id::new(("reaction-tally", &view.chat.id, &message.id));
    let motion_id = egui::Id::new(("reaction-motion", &view.chat.id, &message.id));
    let frame = ui.ctx().cumulative_frame_nr();
    let previous = seen_last_frame(
        ui.ctx()
            .data(|data| data.get_temp::<(u64, Vec<(String, u32)>)>(tally_id)),
        frame,
    );
    let change = reaction_change(previous.as_deref(), &counts);
    ui.ctx().data_mut(|data| {
        // Stamp the frame in place; clone the tally only when it changed.
        let (at, stored) = data.get_temp_mut_or_insert_with(tally_id, || (frame, counts.clone()));
        *at = frame;
        if *stored != counts {
            stored.clone_from(&counts);
        }
        if change != ReactionChange::None && !calm {
            data.insert_temp(motion_id, (now, change == ReactionChange::Arrived));
        }
    });
    let motion: Option<(f64, bool)> = ui.ctx().data(|data| data.get_temp(motion_id));
    let live = motion.filter(|(start, _)| now - start < REACTION_POP_SECONDS && !calm);
    let old_opacity = ui.opacity();
    let first_shape = ui.ctx().graphics(|graphics| {
        graphics
            .get(ui.layer_id())
            .map_or(egui::layers::ShapeIdx(0), |list| list.next_idx())
    });
    let progress = live.map(|(start, arrived)| {
        let (stiffness, damping) = spring_from_duration(350.0, 0.3);
        let spring = spring_unit((now - start) * 1000.0, stiffness, damping) as f32;
        let fade = theme::ease_out(((now - start) as f32 / theme::MOTION_QUICK).clamp(0.0, 1.0));
        (spring, arrived, fade)
    });
    if let Some((_, true, fade)) = progress {
        ui.multiply_opacity(fade);
    }
    let shown: Vec<&str> = counts
        .iter()
        .take(4)
        .map(|(emoji, _)| emoji.as_str())
        .collect();
    let (rect, response) = if let Some(disc) = disc {
        let id = bubble_id(&view.chat.id, &message.id).with("tapback");
        let response = ui.interact(disc, id, Sense::click());
        if ui.is_rect_visible(disc.expand(theme::SPACE_S)) {
            let right = view.on_right(message);
            paint_tapback(ui, &view.chat_palette, disc, right, &shown, mine);
        }
        (disc, response)
    } else {
        let line = widgets::line(
            ui,
            &shown.join(" "),
            theme::regular(theme::TEXT_BODY),
            palette.text,
            240.0,
            1,
        );
        let size = line.size() + vec2(18.0, 10.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        if ui.is_rect_visible(rect) {
            // No outline: a pill holding our own reaction is tinted with the
            // accent.
            ui.painter().rect_filled(
                rect,
                rect.height() / 2.0,
                if mine {
                    palette.overlay.lerp_to_gamma(palette.accent, 0.35)
                } else {
                    palette.overlay
                },
            );
            line.paint(ui, rect.center() - line.size() / 2.0, palette.text);
        }
        (rect, response)
    };
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            bubble_id(&view.chat.id, &message.id).with("pill-rect"),
            rect,
        )
    });
    if let Some((spring, arrived, _)) = progress {
        let from = if arrived { 0.8 } else { 0.92 };
        let scale = from + (1.0 - from) * spring;
        let pivot = if view.on_right(message) {
            rect.right_bottom()
        } else {
            rect.left_bottom()
        };
        let transform = egui::emath::TSTransform::from_translation(pivot.to_vec2())
            * egui::emath::TSTransform::from_scaling(scale)
            * egui::emath::TSTransform::from_translation(-pivot.to_vec2());
        let layer = ui.layer_id();
        ui.ctx().graphics_mut(|graphics| {
            let list = graphics.entry(layer);
            let end = list.next_idx();
            for index in first_shape.0..end.0 {
                list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                    clipped.shape.transform(transform);
                });
            }
        });
        ui.ctx().request_repaint();
    }
    ui.set_opacity(old_opacity);
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_ui(|ui| {
            ui.label(reaction_tooltip(view, message));
        });
    if response.clicked() {
        actions.push(super::reaction_list::open(&view.chat.id, &message.id));
    }
}

const QUICK_REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

/// Our existing reaction to a message.
pub(crate) fn own_reaction(message: &Message) -> Option<&str> {
    message
        .reactions
        .iter()
        .find(|reaction| reaction.from_me)
        .map(|reaction| reaction.emoji.as_str())
}

/// Emoji to send for a reaction choice: empty string removes our current one.
pub(crate) fn reaction_choice(current: Option<&str>, emoji: &str) -> String {
    if current == Some(emoji) {
        String::new()
    } else {
        emoji.to_owned()
    }
}

/// Width a message menu needs: its longest entry, or the quick-reaction row
/// when that is wider. Both the bubble and a starred row use it, so the two
/// menus come out the same size.
pub(crate) fn menu_width(
    ui: &egui::Ui,
    locale: crate::i18n::Locale,
    reaction_emoji: &[(String, u32)],
    message: &Message,
) -> f32 {
    let quick = quick_reactions(message, reaction_emoji).len() as f32 + 1.0;
    let labels = message_menu_labels(locale);
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    widgets::menu_width(ui, &refs, true).max(quick * 36.0 + 12.0)
}

/// Every label the menu of a message other than a call can show, in `locale`.
/// The menu is as wide as the longest one, and which one that is depends on
/// the language: a label left out here is cut when its translation is the
/// longest.
fn message_menu_labels(locale: crate::i18n::Locale) -> Vec<String> {
    use crate::i18n::gettext;
    // Delete's two choices are a submenu's, which is as wide as they are.
    [
        gettext(locale, "Reply privately"),
        gettext(locale, "Reload earlier messages"),
        gettext(locale, "Star"),
        gettext(locale, "Unstar"),
        gettext(locale, "Pin message"),
        gettext(locale, "Unpin message"),
        gettext(locale, "Select"),
        gettext(locale, "Copy text"),
        gettext(locale, "Open in Reader"),
        gettext(locale, "Edit"),
        gettext(locale, "Delete"),
        gettext(locale, "Message info"),
        gettext(locale, "Add to favorites"),
        gettext(locale, "Copy image"),
        gettext(locale, "Copy file"),
        gettext(locale, "Save as…"),
        gettext(locale, "Show in folder"),
        gettext(locale, "Open in new tab"),
        gettext(locale, "Open in new window"),
        gettext(locale, "Open in default app"),
        gettext(locale, "Downloading…"),
        gettext(locale, "Download"),
    ]
    .into_iter()
    .map(|label| label.into_owned())
    .collect()
}

/// Where a message menu was opened from. A starred row has no composer, no
/// selection bar, and no revoke window of its own, so the entries that need one
/// ask for the chat to be opened at the message first.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuOrigin {
    Chat,
    List,
}

/// How a left-list row's message is marked, for the menu's Star label.
#[derive(Clone, Copy)]
pub(crate) struct Marks {
    pub starred: bool,
}

/// The message menu for a row drawn outside the conversation: the starred
/// list. It is the chat's own menu, with the marks the list already knows, so
/// both places offer exactly the same entries.
pub(crate) fn list_menu(
    app: &App,
    ui: &mut egui::Ui,
    chat: &Chat,
    message: &Message,
    marks: Marks,
    actions: &mut Vec<Action>,
) {
    let stars: HashSet<String> = marks
        .starred
        .then(|| message.id.clone())
        .into_iter()
        .collect();
    let names_or = |id: &str, hint: Option<&str>| app.display_name_or(id, hint);
    let mention_names = |id: &str| app.mention_name(id);
    let avatars = HashMap::new();
    let keyboard_navigation = std::cell::Cell::new(false);
    let view = View {
        palette: app.palette,
        chat_palette: app.palette,
        locale: app.locale,
        chat,
        messages: &[],
        me: app.me.as_deref(),
        auto_download: app.settings.auto_download,
        connected: app.link.is_connected(),
        poll_voting: &app.poll_voting,
        interactive_pending: &app.interactive_sending,
        status_rows: None,
        // Nothing scrolls, highlights, or selects in a list row.
        anchor: None,
        open_menu: None,
        reaction: None,
        reaction_menu: false,
        reaction_emoji: &app.settings.reaction_emoji,
        keyboard_navigation: &keyboard_navigation,
        names_or: &names_or,
        mention_names: &mention_names,
        avatars: &avatars,
        contacts: &app.contacts,
        now: crate::util::now(),
        // A row drawn outside the conversation holds still.
        animate: false,
        player: &app.player,
        voice_speed: app.voice_speed_in(Some(&chat.id)),
        time_inside: app.settings.always_show_time,
        own_left: app.settings.own_messages_left_in_groups && chat.is_group(),
        video: &app.video,
        account_receipts_off: app.account_receipts_off,
        copy_rows: Some(app.copy_rows.as_ref()),
        swipes: app.settings.swipes,
        rows: None,
        selecting: false,
        selected: &[],
        motion_playing: None,
        starred: marks.starred.then_some(&stars),
        pins: app.pins.get(&message.chat),
        pin_notices: &[],
    };
    context_menu(ui, &view, message, &[], MenuOrigin::List, actions);
}

/// The chat in Settings > Appearance: `messages` of `chat`, a made-up group,
/// drawn by the transcript's own rows (time line, bubbles, sender names and
/// pictures, quotes, times and states) in the colours and bubble style on
/// screen, as many as fit inside `rect` from the bottom up. `me` is the id
/// our own messages are sent from. The newest row comes in at `arrival`
/// (0 to 1), faded and a little low until it is 1. Nothing in it reacts: no
/// hover controls, menus, swipes or clicks, and what the rows ask for is
/// dropped.
pub(crate) fn still_transcript(
    ui: &mut egui::Ui,
    app: &App,
    rect: Rect,
    chat: &Chat,
    messages: &[Message],
    me: &str,
    arrival: f32,
) {
    let palette = app.palette;
    let now = crate::util::now();
    let names_or = |id: &str, hint: Option<&str>| hint.unwrap_or(id).to_owned();
    let mention_names = |id: &str| id.to_owned();
    let avatars = HashMap::new();
    let keyboard_navigation = std::cell::Cell::new(false);
    let said = status_rows(messages, chat.kind, app.account_receipts_off, now, false);
    let view = View {
        palette,
        chat_palette: palette,
        locale: app.locale,
        chat,
        messages,
        me: Some(me),
        auto_download: false,
        connected: app.link.is_connected(),
        account_receipts_off: app.account_receipts_off,
        poll_voting: &app.poll_voting,
        interactive_pending: &app.interactive_sending,
        status_rows: Some(&said),
        selecting: false,
        selected: &[],
        anchor: None,
        open_menu: None,
        starred: None,
        pins: None,
        pin_notices: &[],
        reaction: None,
        reaction_menu: false,
        reaction_emoji: &app.settings.reaction_emoji,
        keyboard_navigation: &keyboard_navigation,
        names_or: &names_or,
        mention_names: &mention_names,
        avatars: &avatars,
        contacts: &app.contacts,
        now,
        // A sample holds still: no arrival springs, no playing media.
        animate: false,
        motion_playing: None,
        player: &app.player,
        voice_speed: app.settings.voice_speed,
        time_inside: app.settings.always_show_time,
        own_left: app.settings.own_messages_left_in_groups && chat.is_group(),
        video: &app.video,
        copy_rows: None,
        // Two fingers across it slide nothing.
        swipes: crate::settings::Swipes {
            list_left: crate::settings::SwipeAction::None,
            list_right: crate::settings::SwipeAction::None,
            chat_left: crate::settings::SwipeAction::None,
            chat_right: crate::settings::SwipeAction::None,
        },
        rows: None,
    };
    let side = if palette.bubbles == theme::BubbleStyle::Messages {
        MESSAGES_SIDE_MARGIN
    } else {
        WHATSAPP_SIDE_MARGIN
    };
    let inner = rect.shrink2(vec2(f32::from(side), 10.0));
    let clip = rect.intersect(ui.clip_rect());
    // Laid out from the top with room for every row, all of it visible so
    // no bubble skips its paint, then moved down to sit on the bottom.
    let room = Rect::from_min_size(inner.min, vec2(inner.width(), 4096.0));
    let layer = ui.layer_id();
    let next_shape = |ctx: &egui::Context| {
        ctx.graphics(|graphics| {
            graphics
                .get(layer)
                .map_or(egui::layers::ShapeIdx(0), |list| list.next_idx())
        })
    };
    // Hover controls, menus and a picked-up bubble read the pointer from the
    // input itself; it is out of reach while the sample is drawn.
    let pointer = ui
        .ctx()
        .input_mut(|input| std::mem::take(&mut input.pointer));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("still-transcript")
            .max_rect(room)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(Rect::from_x_y_ranges(clip.x_range(), room.y_range()));
    // Disabled, so nothing hovers, clicks, drags or takes focus, at full
    // strength rather than faded as a disabled control would be.
    child.visuals_mut().disabled_alpha = 1.0;
    child.disable();
    child.spacing_mut().item_spacing.y = if palette.bubbles == theme::BubbleStyle::Nothing {
        2.0
    } else {
        3.0
    };
    let last_outgoing = messages.iter().rposition(|message| message.from_me);
    let mut actions = Vec::new();
    let mut previous: Option<&Message> = None;
    // Where each row's shapes start, and its top.
    let mut starts: Vec<(egui::layers::ShapeIdx, f32)> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        starts.push((next_shape(child.ctx()), child.cursor().top()));
        let ui = &mut child;
        // As the transcript places a row in its run (see `messages`).
        let time_line = !view.time_inside
            && time_line_above(
                previous.map(|previous| previous.timestamp),
                message.timestamp,
            );
        let show_sender = shows_sender_pictures(chat)
            && !message.from_me
            && previous.is_none_or(|previous| {
                previous.sender != message.sender
                    || previous.from_me
                    || apart_for_a_quote(&palette, previous, message)
            });
        let first_in_run = previous.is_none_or(|previous| !same_run(&palette, previous, message));
        let last_in_run = last_of_run(&palette, messages, index);
        let show_avatar = if matches!(
            palette.bubbles,
            theme::BubbleStyle::Messages | theme::BubbleStyle::Nothing
        ) {
            shows_sender_pictures(chat) && !message.from_me && last_in_run
        } else {
            show_sender
        };
        let tailed = if palette.bubbles == theme::BubbleStyle::Messages {
            last_in_run
        } else {
            first_in_run
        };
        if time_line {
            time_line_row(ui, &palette, view.locale, message.timestamp);
        } else if first_in_run && previous.is_some() {
            ui.add_space(run_gap(&palette));
        }
        let shows_time = message_says_time(
            messages,
            index,
            1,
            previous.map(|previous| previous.timestamp),
        );
        let place = RunPlace {
            show_sender,
            show_avatar,
            tailed,
            first_in_run,
            last_in_run,
            last_outgoing: last_outgoing == Some(index),
            shows_time,
        };
        if index + 1 == messages.len() {
            ui.scope(|ui| {
                ui.multiply_opacity(arrival.clamp(0.0, 1.0));
                let _ = bubble(ui, &view, message, None, place, true, &mut actions);
            });
        } else {
            let _ = bubble(ui, &view, message, None, place, true, &mut actions);
        }
        previous = Some(message);
    }
    let bottom = child.min_rect().bottom();
    drop(child);
    ui.ctx().input_mut(|input| input.pointer = pointer);
    // Down onto the bottom; rows that would rise past the top are dropped
    // whole, the oldest first.
    let shift = inner.bottom() - bottom;
    let end = next_shape(ui.ctx());
    let lift = (1.0 - arrival.clamp(0.0, 1.0)) * 18.0;
    ui.ctx().graphics_mut(|graphics| {
        let list = graphics.entry(layer);
        for (row, (start, top)) in starts.iter().enumerate() {
            let stop = starts.get(row + 1).map_or(end, |(next, _)| *next);
            let hidden = top + shift < inner.top() - 0.5;
            let by = shift + if row + 1 == starts.len() { lift } else { 0.0 };
            for index in start.0..stop.0 {
                let index = egui::layers::ShapeIdx(index);
                if hidden {
                    list.reset_shape(index);
                } else {
                    list.mutate_shape(index, |clipped| {
                        clipped.shape.translate(vec2(0.0, by));
                        clipped.clip_rect = clip;
                    });
                }
            }
        }
    });
}

/// Quick reactions plus our current reaction when needed.
fn quick_reactions<'a>(message: &'a Message, preferred: &'a [(String, u32)]) -> Vec<&'a str> {
    let mut list = Vec::new();
    for emoji in preferred
        .iter()
        .map(|(emoji, _)| emoji.as_str())
        .chain(QUICK_REACTIONS.iter().copied())
    {
        if crate::emoji::lookup(emoji).is_some() && !list.contains(&emoji) {
            list.push(emoji);
        }
        if list.len() == QUICK_REACTIONS.len() {
            break;
        }
    }
    if let Some(mine) = own_reaction(message)
        && !list.contains(&mine)
    {
        list.push(mine);
    }
    list
}

/// Checks every selected message's revoke eligibility with one scan of loaded history.
fn selection_can_revoke(messages: &[Message], selected: &[String], now: i64) -> bool {
    if selected.is_empty() {
        return false;
    }
    let mut remaining: std::collections::HashSet<&str> =
        selected.iter().map(String::as_str).collect();
    for message in messages {
        if remaining.remove(message.id.as_str()) {
            if !message.from_me
                || matches!(message.content, Content::Revoked)
                || now - message.timestamp > crate::app::REVOKE_WINDOW.as_secs() as i64
            {
                return false;
            }
            if remaining.is_empty() {
                return true;
            }
        }
    }
    false
}

/// Draws batch actions for the selected messages, including separate deletion choices.
fn selection_menu(
    ui: &mut egui::Ui,
    view: &View<'_>,
    messages: &[Message],
    selected: &[String],
    actions: &mut Vec<Action>,
) {
    let (documents, waiting) = selected_documents(messages, selected);
    if documents.len() + waiting > 1 {
        if widgets::menu_item_enabled(
            ui,
            &view.palette,
            Some(Icon::FileText),
            &crate::i18n::gettext(view.locale, "Open together"),
            waiting == 0,
        ) {
            open_together(ui, &view.chat.id, documents, actions);
        }
        widgets::menu_separator(ui, &view.palette);
    }
    selection_delete_items(
        ui,
        &view.palette,
        view.locale,
        &view.chat.id,
        selection_can_revoke(messages, selected, view.now),
        selected,
        actions,
    );
}

/// Opens the selected documents as tabs of one pop-out window, or with Shift
/// held of a new one, and ends the selection.
fn open_together(
    ui: &egui::Ui,
    chat: &str,
    documents: Vec<crate::model::ChatDocument>,
    actions: &mut Vec<Action>,
) {
    actions.push(Action::OpenDocumentsTogether {
        chat: chat.to_owned(),
        documents,
        new_window: ui.input(|input| input.modifiers.shift),
    });
    actions.push(Action::CancelSelection);
}

/// The two ways to delete a selection, shared by the selection's context
/// menu and the selection bar's Delete menu. Each opens the confirmation.
fn selection_delete_items(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: crate::i18n::Locale,
    chat: &str,
    can_revoke: bool,
    selected: &[String],
    actions: &mut Vec<Action>,
) {
    for (label, for_everyone, enabled) in [
        (
            crate::i18n::gettext(locale, "Delete for everyone"),
            true,
            can_revoke,
        ),
        (
            crate::i18n::gettext(locale, "Delete for me"),
            false,
            !selected.is_empty(),
        ),
    ] {
        if widgets::menu_item_enabled(ui, palette, Some(Icon::Trash), &label, enabled) {
            actions.push(Action::ShowDialog(Dialog::ConfirmDeleteSelection {
                chat: chat.to_owned(),
                messages: selected.to_vec(),
                for_everyone,
            }));
        }
    }
}

/// Offers actions supported by the selected message, including private replies for eligible group senders.
fn context_menu(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    album: &[Message],
    origin: MenuOrigin,
    actions: &mut Vec<Action>,
) {
    let palette = view.palette;
    let chat = &view.chat.id;
    if let Content::Call { group, .. } = message.content {
        call_menu(ui, view, group, actions);
        return;
    }
    if let Content::Scheduled { text, .. } = &message.content {
        // It is on nobody else's screen yet, and only the phone can change it.
        if widgets::menu_item(
            ui,
            &palette,
            Some(Icon::Copy),
            &crate::i18n::gettext(view.locale, "Copy text"),
        ) {
            actions.push(Action::CopyText(text.clone()));
        }
        ui.add_enabled_ui(false, |ui| {
            widgets::menu_item(
                ui,
                &palette,
                Some(Icon::Smartphone),
                &crate::i18n::gettext(view.locale, "Change it on your phone"),
            );
        });
        return;
    }
    let mine = own_reaction(message);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 34.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let calm = crate::motion::reduced(ui.ctx());
            let opened = quick_reactions_opened(ui, calm);
            for (index, emoji) in quick_reactions(message, view.reaction_emoji)
                .into_iter()
                .enumerate()
            {
                let chosen = mine == Some(emoji);
                let line = widgets::line(
                    ui,
                    emoji,
                    theme::regular(theme::TEXT_TITLE),
                    palette.text,
                    40.0,
                    1,
                );
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                let first_shape = super::swipe::mark(ui);
                let old_opacity = ui.opacity();
                let entry = if calm {
                    1.0
                } else {
                    quick_reaction_progress(opened, index)
                };
                let target = if response.is_pointer_button_down_on() {
                    QUICK_PRESS_SCALE
                } else if response.hovered() {
                    QUICK_HOVER_SCALE
                } else {
                    1.0
                };
                let lift = quick_reaction_lift(ui.ctx(), response.id, target, calm);
                ui.set_opacity(old_opacity * entry.clamp(0.0, 1.0));
                theme::focus_outline(ui, response.id, rect, 17.0);
                if chosen {
                    ui.painter()
                        .circle_filled(rect.center(), 17.0, palette.surface_active);
                    ui.painter().circle_stroke(
                        rect.center(),
                        16.0,
                        Stroke::new(1.5, palette.accent),
                    );
                } else if response.hovered() {
                    ui.painter()
                        .circle_filled(rect.center(), 17.0, palette.surface_hover);
                }
                line.paint(ui, rect.center() - line.size() / 2.0, palette.text);
                ui.set_opacity(old_opacity);
                let scale = (0.4 + 0.6 * entry) * lift;
                if (scale - 1.0).abs() > f32::EPSILON {
                    let centre = rect.center().to_vec2();
                    let transform = egui::emath::TSTransform::new(centre * (1.0 - scale), scale);
                    let layer = ui.layer_id();
                    ui.ctx().graphics_mut(|graphics| {
                        let list = graphics.entry(layer);
                        for shape in first_shape.0..list.next_idx().0 {
                            list.mutate_shape(egui::layers::ShapeIdx(shape), |clipped| {
                                clipped.shape.transform(transform);
                            });
                        }
                    });
                }
                let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                let response = if chosen {
                    response.on_hover_text(
                        crate::i18n::gettext(view.locale, "Remove your reaction").into_owned(),
                    )
                } else {
                    response
                };
                if response.clicked() {
                    crate::haptics::tap(crate::haptics::Feel::Alignment);
                    // Selecting our current reaction removes it.
                    actions.push(Action::React {
                        chat: chat.clone(),
                        message: message.id.clone(),
                        emoji: reaction_choice(mine, emoji),
                    });
                    ui.close();
                }
            }
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
            theme::focus_outline(ui, response.id, rect, 17.0);
            if ui.is_rect_visible(rect) {
                let hovered = response.hovered();
                ui.painter().circle_filled(
                    rect.center(),
                    17.0,
                    if hovered {
                        palette.surface_hover
                    } else {
                        palette.surface
                    },
                );
                ui.painter()
                    .circle_stroke(rect.center(), 16.0, Stroke::new(1.0, palette.outline));
                theme::paint_icon(ui, Icon::Plus, rect, 16.0, palette.secondary);
            }
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(
                    crate::i18n::gettext(view.locale, "React with any emoji").into_owned(),
                )
                .clicked()
            {
                actions.push(Action::OpenReactionPicker {
                    chat: chat.clone(),
                    message: message.id.clone(),
                    beside_menu: true,
                });
            }
        },
    );
    widgets::menu_separator(ui, &palette);
    // Answering first: a private reply and Edit. Then what to do with its
    // contents, keeping it, and its media, with deleting it set apart below.
    // Replying, forwarding and selecting have their own ways in (a double
    // click or a swipe, the selection bar, a Ctrl-click), and the details
    // open from the message's time.
    let actions_from = ui.cursor().min.y;
    let age = view.now - message.timestamp;
    let can_edit = message.from_me
        && matches!(message.content, Content::Text { .. })
        && age <= crate::app::EDIT_WINDOW.as_secs() as i64;
    let can_revoke = message.from_me
        && !matches!(message.content, Content::Revoked)
        && age <= crate::app::REVOKE_WINDOW.as_secs() as i64;
    // From the starred list the source chat is not on screen, and the
    // private reply starts from the group the reader is looking at.
    if !matches!(origin, MenuOrigin::List)
        && message.private_reply_recipient().is_some()
        && widgets::menu_item(
            ui,
            &palette,
            Some(Icon::Reply),
            &crate::i18n::gettext(view.locale, "Reply privately"),
        )
    {
        actions.push(Action::ReplyPrivately {
            chat: chat.clone(),
            message: message.id.clone(),
        });
    }
    if can_edit
        && widgets::menu_item(
            ui,
            &palette,
            Some(Icon::Pencil),
            &crate::i18n::gettext(view.locale, "Edit"),
        )
    {
        if matches!(origin, MenuOrigin::List) {
            actions.push(Action::OpenMessage {
                chat: chat.clone(),
                message: message.id.clone(),
            });
        }
        actions.push(Action::Edit(message.id.clone()));
    }
    let text = match &message.content {
        Content::Text { text, .. } | Content::Interactive { text, .. } => Some(text.clone()),
        Content::Image { caption, .. }
        | Content::Video { caption, .. }
        | Content::Document { caption, .. } => caption.clone(),
        Content::Location {
            latitude,
            longitude,
            ..
        }
        | Content::LiveLocation {
            latitude,
            longitude,
            ..
        } => Some(format!("{latitude},{longitude}")),
        Content::Contact { vcard, .. } => Some(vcard.clone()),
        _ => None,
    };
    // The message's web links, each a way into the link reader.
    let web_links: Vec<String> = text
        .as_deref()
        .map(markup::links)
        .unwrap_or_default()
        .into_iter()
        .filter(|link| crate::reader::readable(link))
        .collect();
    if let Some(text) = text
        && widgets::menu_item(
            ui,
            &palette,
            Some(Icon::Copy),
            &crate::i18n::gettext(view.locale, "Copy text"),
        )
    {
        let mentions = mentions_of(view, message);
        actions.push(Action::CopyText(markup::plain(&text, &mentions)));
    }
    if let Some(link) = web_links.first()
        && widgets::menu_item_inset(
            ui,
            &palette,
            &crate::i18n::gettext(view.locale, "Open in Reader"),
        )
    {
        actions.push(Action::OpenInReader(link.clone()));
    }
    if crate::app::can_select(&message.content)
        && widgets::menu_item_inset(ui, &palette, &crate::i18n::gettext(view.locale, "Select"))
    {
        if matches!(origin, MenuOrigin::List) {
            actions.push(Action::OpenMessage {
                chat: chat.clone(),
                message: message.id.clone(),
            });
        }
        actions.push(Action::SelectMessage(message.id.clone()));
    }
    let starred = view.starred.is_some_and(|ids| ids.contains(&message.id));
    let star_label = if starred {
        crate::i18n::gettext(view.locale, "Unstar")
    } else {
        crate::i18n::gettext(view.locale, "Star")
    };
    if !matches!(message.content, Content::Revoked)
        && widgets::menu_item(ui, &palette, Some(Icon::Star), &star_label)
    {
        actions.push(Action::SetStar {
            chat: chat.clone(),
            message: message.id.clone(),
            starred: !starred,
        });
        ui.close();
    }
    let pinned = view.pins.is_some_and(|ids| ids.contains(&message.id));
    // A deleted message has nothing left to pin.
    let revoked = matches!(message.content, Content::Revoked);
    if !revoked && pinned {
        if widgets::menu_item_inset(
            ui,
            &palette,
            &crate::i18n::gettext(view.locale, "Unpin message"),
        ) {
            actions.push(Action::SetMessagePinned {
                chat: chat.clone(),
                message: message.id.clone(),
                pinned: false,
                duration: PinFor::default(),
            });
        }
    } else if !revoked {
        // How long, as the phone asks: 24 hours, 7 days or 30 days.
        let labels = PinFor::ALL.map(|choice| crate::i18n::gettext(view.locale, choice.label()));
        let items: Vec<&str> = labels.iter().map(|label| label.as_ref()).collect();
        widgets::submenu_inset(
            ui,
            &palette,
            &crate::i18n::gettext(view.locale, "Pin message"),
            &items,
            |ui| {
                for (choice, label) in PinFor::ALL.into_iter().zip(&items) {
                    if widgets::menu_item(ui, &palette, None, label) {
                        actions.push(Action::SetMessagePinned {
                            chat: chat.clone(),
                            message: message.id.clone(),
                            pinned: true,
                            duration: choice,
                        });
                    }
                }
            },
        );
    }
    if let Some(media) = message.content.media() {
        match &media.path {
            Some(path) => {
                // A document reads in Zeus on a click; the menu also opens it
                // in a pop-out window (a tab of the one that is open, or a
                // window of its own), or in the system's app for it.
                if let Content::Document { file_name, .. } = &message.content {
                    let readable = reads_in_zeus(file_name, &media.mime);
                    let mut open = |new_window| {
                        actions.push(Action::OpenDocumentWindow {
                            path: path.clone(),
                            title: attachment_name(&message.content, path),
                            mime: media.mime.clone(),
                            chat: chat.clone(),
                            message: message.id.clone(),
                            new_window,
                        });
                    };
                    if readable
                        && super::documents::any_open(ui.ctx())
                        && widgets::menu_item(
                            ui,
                            &palette,
                            Some(Icon::FileText),
                            &crate::i18n::gettext(view.locale, "Open in new tab"),
                        )
                    {
                        open(false);
                    }
                    if readable
                        && widgets::menu_item_inset(
                            ui,
                            &palette,
                            &crate::i18n::gettext(view.locale, "Open in new window"),
                        )
                    {
                        open(true);
                    }
                    if widgets::menu_item_inset(
                        ui,
                        &palette,
                        &crate::i18n::gettext(view.locale, "Open in default app"),
                    ) {
                        actions.push(Action::OpenFile(path.clone()));
                    }
                }
                if matches!(message.content, Content::Image { .. }) {
                    if widgets::menu_item(
                        ui,
                        &palette,
                        Some(Icon::Copy),
                        &crate::i18n::gettext(view.locale, "Copy image"),
                    ) {
                        actions.push(Action::CopyImage(path.clone()));
                    }
                } else if !(view.selecting && view.selected.len() > 1)
                    && widgets::menu_item(
                        ui,
                        &palette,
                        Some(Icon::Copy),
                        &crate::i18n::gettext(view.locale, "Copy file"),
                    )
                {
                    actions.push(Action::CopyFile(path.clone()));
                }
                // In an album the same menu saves the one under the pointer or
                // every member fetched so far.
                let files: Vec<(PathBuf, String)> = album
                    .iter()
                    .filter_map(|member| {
                        let path = member.content.media()?.path.as_ref()?;
                        Some((path.clone(), attachment_name(&member.content, path)))
                    })
                    .collect();
                let in_album = album.len() > 1;
                let save = if !in_album {
                    crate::i18n::gettext(view.locale, "Save as…")
                } else if matches!(message.content, Content::Image { .. }) {
                    crate::i18n::gettext(view.locale, "Save this image")
                } else {
                    crate::i18n::gettext(view.locale, "Save this item")
                };
                if widgets::menu_item(ui, &palette, Some(Icon::Download), &save) {
                    actions.push(Action::SaveAttachmentAs {
                        path: path.clone(),
                        name: attachment_name(&message.content, path),
                    });
                }
                if in_album
                    && files.len() > 1
                    && widgets::menu_item_inset(
                        ui,
                        &palette,
                        &crate::i18n::gettext(
                            view.locale,
                            if album
                                .iter()
                                .all(|member| matches!(member.content, Content::Image { .. }))
                            {
                                "Save all images"
                            } else {
                                "Save all items"
                            },
                        ),
                    )
                {
                    actions.push(Action::SaveAttachments { files });
                }
                if let Some(folder) = path.parent()
                    && widgets::menu_item_inset(
                        ui,
                        &palette,
                        &crate::i18n::gettext(view.locale, "Show in folder"),
                    )
                {
                    actions.push(Action::OpenFolder(folder.to_path_buf()));
                }
            }
            None => {
                let downloading = matches!(media.state, MediaState::Downloading);
                if widgets::menu_item_enabled(
                    ui,
                    &palette,
                    Some(Icon::Download),
                    &if downloading {
                        crate::i18n::gettext(view.locale, "Downloading…")
                    } else {
                        crate::i18n::gettext(view.locale, "Download")
                    },
                    !downloading,
                ) {
                    actions.push(Action::Download {
                        manual: true,
                        card: None,
                        chat: chat.clone(),
                        message: message.id.clone(),
                    });
                }
            }
        }
    }
    if let Content::Audio { media, .. } = &message.content
        && media.path.is_some()
    {
        speed_menu_row(ui, view, message, actions);
    }
    if let Content::Sticker { media, .. } = &message.content
        && let Some(path) = &media.path
        && widgets::menu_item(
            ui,
            &palette,
            Some(Icon::Heart),
            &crate::i18n::gettext(view.locale, "Add to favorites"),
        )
    {
        actions.push(Action::SaveSticker(path.clone()));
    }
    if origin == MenuOrigin::Chat
        && message.content.is_waiting_for_phone()
        && widgets::menu_item_enabled(
            ui,
            &palette,
            Some(Icon::Download),
            &crate::i18n::gettext(view.locale, "Reload earlier messages"),
            view.connected,
        )
    {
        actions.push(Action::ReloadHistory {
            chat: chat.clone(),
            message: message.id.clone(),
        });
    }
    // A message with nothing above, such as a deleted one, keeps a single
    // line between its reactions and Delete.
    if ui.cursor().min.y > actions_from {
        widgets::menu_separator(ui, &palette);
    }
    if has_message_info(message) {
        if widgets::menu_item_inset(
            ui,
            &palette,
            &crate::i18n::gettext(view.locale, "Message info"),
        ) {
            actions.push(Action::ShowDialog(Dialog::MessageInfo {
                chat: chat.clone(),
                message: message.id.clone(),
            }));
        }
        widgets::menu_separator(ui, &palette);
    }
    delete_submenu(ui, view, message, can_revoke, actions);
}

fn mentions_of(view: &View<'_>, message: &Message) -> Vec<markup::Mention> {
    message
        .mentions
        .iter()
        .map(|mention| markup::Mention {
            user: mention.user.clone(),
            name: (view.mention_names)(&mention.id),
        })
        .collect()
}

fn quote_mentions(view: &View<'_>, quoted: &crate::model::Quoted) -> Vec<markup::Mention> {
    quoted
        .mentions
        .iter()
        .map(|mention| markup::Mention {
            user: mention.user.clone(),
            name: (view.mention_names)(&mention.id),
        })
        .collect()
}

fn vcard_tel_preference(property: &str) -> Option<u8> {
    let mut best = None;
    for parameter in property.split(';').skip(1) {
        let (name, value) = parameter.split_once('=').unwrap_or(("TYPE", parameter));
        let value = value.trim_matches('"');
        let rank = if name.eq_ignore_ascii_case("PREF") {
            value
                .parse::<u8>()
                .ok()
                .filter(|rank| (1..=100).contains(rank))
        } else if name.eq_ignore_ascii_case("TYPE")
            && value
                .split(',')
                .any(|value| value.eq_ignore_ascii_case("PREF"))
        {
            Some(1)
        } else {
            None
        };
        if let Some(rank) = rank {
            best = Some(best.map_or(rank, |current: u8| current.min(rank)));
        }
    }
    best
}

/// The first card of a shared contact, as the bubble uses it.
#[derive(Debug, PartialEq)]
struct SharedContact {
    name: String,
    /// The telephone number as the card writes it.
    number: String,
    /// The WhatsApp account behind the number, in digits: the `waid`
    /// parameter WhatsApp adds, or a number written in international form.
    /// A local number without a country code cannot name one.
    account: Option<String>,
    /// The first name from the card's structured `N` property, middle names
    /// included, for the contact editor; none when the card has none.
    first_name: Option<String>,
}

/// The first name in a vCard `N` value
/// (`family;given;additional;prefix;suffix`), middle names included.
/// Components are split at unescaped semicolons only.
fn vcard_first_name(value: &str) -> Option<String> {
    let mut parts = vec![String::new()];
    let mut chars = value.chars();
    while let Some(character) = chars.next() {
        match character {
            '\\' => match chars.next() {
                Some('n' | 'N') => parts.last_mut()?.push(' '),
                Some(escaped) => parts.last_mut()?.push(escaped),
                None => {}
            },
            ';' => parts.push(String::new()),
            _ => parts.last_mut()?.push(character),
        }
    }
    let part = |index: usize| parts.get(index).map_or("", |part| part.trim());
    let first = [part(1), part(2)]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (!first.is_empty()).then_some(first)
}

fn vcard_tel_account(property: &str, value: &str) -> Option<String> {
    let digits = |text: &str| {
        text.chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
    };
    let waid = property.split(';').skip(1).find_map(|parameter| {
        let (name, value) = parameter.split_once('=')?;
        name.eq_ignore_ascii_case("WAID")
            .then(|| digits(value.trim_matches('"')))
    });
    waid.or_else(|| value.trim().starts_with('+').then(|| digits(value)))
        .filter(|account| account.len() >= 7)
}

/// The number a contact card shows under its name: the WhatsApp account that
/// **Chat** and **Add** act on when there is one, even where the card's own
/// telephone number differs, so the name cannot stand in for someone else.
fn shared_contact_number(contact: &SharedContact) -> String {
    contact
        .account
        .as_deref()
        .map_or_else(|| contact.number.clone(), crate::util::phone)
}

fn shared_contact_details(vcard: &str, fallback_name: &str) -> Option<SharedContact> {
    let mut name = None;
    let mut first_name = None;
    let mut first_phone = None;
    let mut preferred_phone: Option<(u8, (String, Option<String>))> = None;
    let mut first_card: Vec<String> = Vec::new();
    for line in vcard.lines() {
        let line = line.trim_end_matches('\r');
        if line.starts_with([' ', '\t']) {
            if let Some(previous) = first_card.last_mut() {
                previous.push_str(line.trim_start());
            }
            continue;
        }
        if line.eq_ignore_ascii_case("END:VCARD") && !first_card.is_empty() {
            break;
        }
        if line.eq_ignore_ascii_case("BEGIN:VCARD") {
            if first_card.is_empty() {
                first_card.push(line.to_owned());
            }
            continue;
        }
        if !first_card.is_empty() {
            first_card.push(line.to_owned());
        }
    }
    if first_card.is_empty() {
        first_card.extend(vcard.lines().map(str::to_owned));
    }
    for line in first_card {
        let Some((property, value)) = line.split_once(':') else {
            continue;
        };
        let raw_name = property.split(';').next().unwrap_or(property);
        let property_name = raw_name.rsplit('.').next().unwrap_or(raw_name);
        if property_name.eq_ignore_ascii_case("FN") {
            name = Some(value.trim().to_owned());
        } else if property_name.eq_ignore_ascii_case("N") {
            first_name = vcard_first_name(value);
        } else if property_name.eq_ignore_ascii_case("TEL") {
            let number = value.trim().to_owned();
            if number.chars().filter(char::is_ascii_digit).count() < 7 {
                continue;
            }
            let phone = (number, vcard_tel_account(property, value));
            if let Some(rank) = vcard_tel_preference(property) {
                let replace = preferred_phone
                    .as_ref()
                    .is_none_or(|(best_rank, _)| rank < *best_rank);
                if replace {
                    preferred_phone = Some((rank, phone));
                }
            } else if first_phone.is_none() {
                first_phone = Some(phone);
            }
        }
    }
    let (number, account) = preferred_phone.map(|(_, phone)| phone).or(first_phone)?;
    let name = name
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| fallback_name.to_owned());
    Some(SharedContact {
        name,
        number,
        account,
        first_name,
    })
}

/// Draws a message body and returns optional footer space on its last line.
fn content(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    width: f32,
    reserve: f32,
    actions: &mut Vec<Action>,
) -> Option<Rect> {
    let palette = view.palette;
    let own = message.from_me;
    // Nothing-style metadata lives below/on hover, so the text galley must
    // not reserve the usual inline timestamp gap on its final row.
    let footer_reserve = view.time_inside.then_some(reserve);
    // Add non-text messages to cross-message transcript copies.
    let has_body = match &message.content {
        Content::Text { .. } => true,
        // Image-only cards and carousels without a body draw no text.
        Content::Interactive { card, .. } => card.as_ref().is_none_or(|card| {
            !card.body.is_empty() || (card.image.is_none() && card.carousel.is_empty())
        }),
        Content::Image { caption, .. }
        | Content::Video { caption, .. }
        | Content::Document { caption, .. } => caption.is_some(),
        _ => false,
    };
    if !has_body && let Some(copy_rows) = view.copy_rows {
        copy_rows
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(transcript_row(view, message, String::new(), Vec::new()));
    }
    match &message.content {
        Content::Interactive { text, card } => {
            let Some(card) = card else {
                let span = quote_inside(&view.palette, message).then_some(width);
                return rich_body(
                    ui,
                    view,
                    message,
                    text,
                    width,
                    footer_reserve,
                    span,
                    actions,
                );
            };
            if !card.carousel.is_empty() {
                carousel(ui, view, message, card, width, actions);
                return None;
            }
            if let Some(image) = &card.image {
                picture(ui, view, message, image, width, None, actions);
                ui.add_space(crate::theme::SPACE_XS);
                if card.body.is_empty() {
                    return None;
                }
            }
            let body = if card.body.is_empty() {
                "Interactive message"
            } else {
                &card.body
            };
            rich_body(
                ui,
                view,
                message,
                body,
                width,
                footer_reserve,
                Some(width),
                actions,
            )
        }
        Content::Text { text, preview } => {
            if let Some(preview) = preview {
                preview_card(ui, view, message, preview, width, actions);
            }
            if let Some(footer) = inline_editor(ui, view, message, width, footer_reserve, actions) {
                return footer;
            }
            let span = (quote_inside(&view.palette, message) || preview.is_some()).then_some(width);
            rich_body(
                ui,
                view,
                message,
                text,
                width,
                footer_reserve,
                span,
                actions,
            )
        }
        Content::Image {
            caption,
            media,
            motion,
        } => {
            // A photo with a caption, a quote or a label reaches the
            // bubble's ring, as a quote does.
            let bleed = picture_bleed(ui, &palette, message, caption.is_some());
            let opacity = hide_source(ui, message);
            let drawn = Frame::new()
                .outer_margin(bleed)
                .show(ui, |ui| {
                    picture(
                        ui,
                        view,
                        message,
                        media,
                        width - bleed.sum().x,
                        None,
                        actions,
                    )
                })
                .inner;
            show_source(ui, opacity);
            if let Some(motion) = motion {
                motion_clip(ui, view, message, motion, drawn, actions);
            }
            ui.ctx().data_mut(|data| {
                data.insert_temp(bubble_id(&view.chat.id, &message.id).with("picture"), drawn);
            });
            let Some(caption) = caption else {
                // The time and ticks go over the picture's corner.
                return Some(drawn);
            };
            // The caption keeps the bubble's text padding inside the ring.
            let wrap = drawn.width() + bleed.sum().x;
            rich_body(
                ui,
                view,
                message,
                caption,
                wrap,
                footer_reserve,
                Some(wrap),
                actions,
            )
        }
        Content::Sticker {
            media,
            animated,
            audio,
        } => {
            let before = actions.len();
            let drawn = picture(ui, view, message, media, width, Some(*animated), actions);
            if let Some(sound) = audio {
                // As on the phone, a click on a sound sticker plays its sound
                // rather than showing it large.
                for action in &mut actions[before..] {
                    if matches!(action, Action::PreviewSticker(_)) {
                        *action = Action::ToggleStickerSound {
                            chat: view.chat.id.clone(),
                            message: message.id.clone(),
                        };
                    }
                }
                sticker_sound_badge(ui, view, message, sound, drawn, actions);
            }
            ui.ctx().data_mut(|data| {
                data.insert_temp(bubble_id(&view.chat.id, &message.id).with("picture"), drawn);
            });
            None
        }
        Content::Video {
            caption,
            media,
            seconds,
            gif,
            note,
        } => {
            let bleed = if *note || compact_attachment_message(message) {
                Margin::ZERO
            } else {
                picture_bleed(ui, &palette, message, caption.is_some())
            };
            let opacity = hide_source(ui, message);
            let shown = Frame::new().outer_margin(bleed).show(ui, |ui| {
                if *note {
                    video_note(ui, view, message, media, *seconds, actions)
                } else {
                    let width = width - bleed.sum().x;
                    video(ui, view, message, media, *seconds, *gif, width, actions)
                }
            });
            show_source(ui, opacity);
            // The frame answers with the room it took, which leaves out what
            // the clip reaches past the text padding.
            let drawn = shown.response.rect - bleed;
            // Its click plays it; the bubble's own click must not count it.
            ui.ctx().data_mut(|data| {
                data.insert_temp(bubble_id(&view.chat.id, &message.id).with("picture"), drawn);
            });
            // A clip standing without a bubble carries its time over its
            // corner, as a photo does.
            if caption.is_none() && !*note && bare_picture(&palette, message) {
                return Some(drawn);
            }
            // The caption keeps to the text padding the video reaches past.
            let wrap = shown.inner + bleed.sum().x;
            caption.as_ref().and_then(|caption| {
                rich_body(
                    ui,
                    view,
                    message,
                    caption,
                    wrap,
                    footer_reserve,
                    Some(wrap),
                    actions,
                )
            })
        }
        Content::Audio {
            media,
            seconds,
            waveform,
            ..
        } => voice_player(
            ui, view, message, media, *seconds, waveform, width, reserve, actions,
        ),
        Content::Document {
            media,
            file_name,
            caption,
            pages,
        } => {
            let mut detail = Vec::new();
            if let Some(pages) = pages {
                detail.push(format!(
                    "{pages} page{}",
                    if *pages == 1 { "" } else { "s" }
                ));
            }
            detail.push(crate::util::bytes(media.size));
            attachment(
                ui,
                view,
                message,
                media,
                Icon::FileText,
                file_name,
                &detail.join(" · "),
                width,
                actions,
            );
            caption.as_ref().and_then(|caption| {
                // Under the card, lined up with its icon and with the words
                // of the text bubbles around it, with a text bubble's room
                // below.
                let room = attachment_text_margin(&view.palette, message);
                let width = (width - room.sum().x).max(0.0);
                Frame::new()
                    .inner_margin(Margin { top: 0, ..room })
                    .show(ui, |ui| {
                        rich_body(
                            ui,
                            view,
                            message,
                            caption,
                            width,
                            footer_reserve,
                            Some(width),
                            actions,
                        )
                    })
                    .inner
            })
        }
        Content::Location {
            latitude,
            longitude,
            name,
            address,
        } => {
            let title = name
                .clone()
                .unwrap_or_else(|| crate::i18n::gettext(view.locale, "Location").into_owned());
            // A spot sent from here names no place, so the coordinates take the
            // line an address would.
            let detail = address.clone().or_else(|| {
                Some(
                    Spot {
                        latitude: *latitude,
                        longitude: *longitude,
                    }
                    .text(),
                )
            });
            location_card(
                ui,
                view,
                message,
                &message.id,
                &title,
                detail,
                None,
                (*latitude, *longitude),
                actions,
            );
            None
        }
        Content::LiveLocation {
            latitude,
            longitude,
            accuracy_m,
            speed_mps,
            sequence,
            updated,
            newer_on_phone,
            ..
        } => {
            let over = message
                .content
                .live_location_over(message.timestamp, view.now);
            if !over {
                let until_expiry =
                    (message.timestamp + crate::model::LIVE_LOCATION_LIMIT - view.now).max(1);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(until_expiry as u64));
            }
            let title = if over {
                crate::i18n::gettext(view.locale, "Live location ended")
            } else {
                crate::i18n::gettext(view.locale, "Live location")
            };
            let detail = (!over).then(|| {
                // An absolute time stays true without repainting.
                let at = if *updated > 0 {
                    *updated
                } else {
                    message.timestamp
                };
                let mut meta = vec![
                    crate::i18n::gettext(view.locale, "Updated {time}")
                        .replace("{time}", &crate::util::clock(at)),
                ];
                if let Some(speed) = speed_mps.filter(|speed| *speed >= 0.5) {
                    meta.push(format!("{:.0} km/h", speed * 3.6));
                }
                if let Some(accuracy) = accuracy_m {
                    meta.push(format!("±{accuracy} m"));
                }
                meta.join(" · ")
            });
            // The phone holds the positions that follow this one: WhatsApp
            // keeps live locations off linked devices, so say where the rest
            // of the share is instead of letting the pin look live.
            let note = (!over && *newer_on_phone).then(|| {
                crate::i18n::gettext(view.locale, "Open WhatsApp on your phone to follow it.")
                    .into_owned()
            });
            // Each position gets its own preview, as a later one replaces the first.
            let key = format!("{}-{sequence}-{updated}", message.id);
            location_card(
                ui,
                view,
                message,
                &key,
                &title,
                detail,
                note,
                (*latitude, *longitude),
                actions,
            );
            None
        }
        Content::Contact {
            display_name,
            vcard,
        } => {
            let icon = |ui: &mut egui::Ui| {
                theme::icon(ui, Icon::Contact, 18.0, palette.accent);
            };
            let details = shared_contact_details(vcard, display_name);
            mirrored_row(ui, view.on_right(message), icon, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    let name = details
                        .as_ref()
                        .map_or(display_name.as_str(), |contact| contact.name.as_str());
                    widgets::rich_text(ui, name, theme::medium(theme::TEXT_BODY), palette.text);
                    if let Some(contact) = details.as_ref() {
                        theme::text(
                            ui,
                            shared_contact_number(contact),
                            theme::regular(theme::TEXT_CAPTION),
                            palette.secondary,
                        );
                    }
                    if let Some(SharedContact {
                        account: Some(account),
                        first_name,
                        ..
                    }) = details.as_ref()
                    {
                        let id = format!("{account}@s.whatsapp.net");
                        ui.horizontal(|ui| {
                            if theme::pill_button(
                                ui,
                                &palette,
                                crate::i18n::gettext(view.locale, "Chat").as_ref(),
                                true,
                            )
                            .clicked()
                            {
                                actions.push(Action::StartChat {
                                    id: id.clone(),
                                    name: name.to_owned(),
                                    dismiss_dialog: true,
                                });
                            }
                            if !view.contacts.contains_key(&id)
                                && theme::pill_button(
                                    ui,
                                    &palette,
                                    crate::i18n::gettext(view.locale, "Add").as_ref(),
                                    false,
                                )
                                .clicked()
                            {
                                // Split where the card's first name ends, so a
                                // first name of several words stays whole.
                                let (first, last) =
                                    crate::util::editor_names(name, first_name.as_deref());
                                actions.push(Action::NewContact {
                                    phone: account.clone(),
                                    first,
                                    last,
                                    to_phone: None,
                                });
                            }
                        });
                    }
                });
            });
            None
        }
        Content::StickerPack {
            name,
            publisher,
            count,
            caption,
        } => {
            let icon = |ui: &mut egui::Ui| {
                theme::icon(ui, Icon::Sticker, 20.0, palette.accent);
            };
            mirrored_row(ui, view.on_right(message), icon, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    widgets::rich_text(ui, name, theme::medium(theme::TEXT_BODY), palette.text);
                    let stickers =
                        crate::i18n::ngettext(view.locale, "{} sticker", "{} stickers", *count)
                            .replace("{}", &count.to_string());
                    let detail = if publisher.trim().is_empty() {
                        stickers
                    } else {
                        format!("{publisher} · {stickers}")
                    };
                    widgets::rich_text(
                        ui,
                        &detail,
                        theme::regular(theme::TEXT_CAPTION),
                        palette.secondary,
                    );
                    if let Some(caption) = caption {
                        widgets::rich_text(
                            ui,
                            caption,
                            theme::regular(theme::TEXT_BODY),
                            palette.text,
                        );
                    }
                    if theme::link(
                        ui,
                        crate::i18n::gettext(view.locale, "View stickers"),
                        theme::regular(theme::TEXT_CAPTION),
                        palette.link,
                    )
                    .clicked()
                    {
                        actions.push(Action::ViewStickerPack(message.id.clone()));
                    }
                });
            });
            None
        }
        Content::Poll { .. } => {
            super::polls::ballot(
                ui,
                &palette,
                view.locale,
                message,
                width,
                view.connected,
                view.poll_voting
                    .contains(&(message.chat.clone(), message.id.clone())),
                actions,
            );
            None
        }
        Content::Call {
            video,
            status,
            duration,
            group,
        } => {
            let entry = super::calls::Entry {
                from_me: own,
                video: *video,
                status: *status,
                duration: *duration,
                group: *group,
            };
            let tint = if status.is_bad() {
                palette.danger
            } else {
                palette.accent
            };
            // Same gate as the call's menu: a group's call while group calls
            // are on, a person's call, never one among several people with
            // no group behind it. Selecting keeps the click for the row.
            let can_call = !view.selecting
                && match view.chat.kind {
                    crate::model::ChatKind::Group => crate::calls::group_calls_enabled(),
                    crate::model::ChatKind::Direct => !group,
                    _ => false,
                };
            call_entry(
                ui,
                &palette,
                &entry,
                view.locale,
                tint,
                width,
                reserve,
                &view.chat.id,
                &message.id,
                can_call,
                actions,
            )
        }
        Content::DisappearingTimer { .. } | Content::GroupNotice { .. } => {
            // Drawn as a centred system row by `bubble`, which returns before
            // the bubble is built. This arm only keeps the match exhaustive.
            None
        }
        Content::Scheduled { at, text } => {
            scheduled_row(ui, view, message, *at, text, width, actions);
            None
        }
        Content::Revoked => revoked(ui, &palette, width, footer_reserve),
        Content::PhoneOnly {
            live_location: true,
            ..
        } => {
            mirrored_row(
                ui,
                view.on_right(message),
                |ui| {
                    theme::icon(ui, Icon::MapPin, 18.0, palette.accent);
                },
                |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        widgets::rich_text(
                            ui,
                            &crate::i18n::gettext(view.locale, "Live location"),
                            theme::medium(theme::TEXT_BODY),
                            palette.text,
                        );
                        widgets::rich_text(
                            ui,
                            &crate::i18n::gettext(
                                view.locale,
                                "Open WhatsApp on your phone to follow it.",
                            ),
                            theme::regular(theme::TEXT_CAPTION),
                            palette.secondary,
                        );
                    });
                },
            );
            None
        }
        Content::PhoneOnly {
            view_once, once, ..
        } => {
            use crate::i18n::gettext;
            use crate::model::OnceMedia;
            let text = match once {
                Some(OnceMedia::Photo) => gettext(
                    view.locale,
                    "View once photo. For your privacy, it opens only on your phone.",
                ),
                Some(OnceMedia::Video) => gettext(
                    view.locale,
                    "View once video. For your privacy, it opens only on your phone.",
                ),
                Some(OnceMedia::Voice) => gettext(
                    view.locale,
                    "View once voice message. For your privacy, it opens only on your phone.",
                ),
                Some(OnceMedia::Audio) => gettext(
                    view.locale,
                    "View once audio. For your privacy, it opens only on your phone.",
                ),
                None if *view_once => gettext(
                    view.locale,
                    "View once message. For your privacy, it opens only on your phone.",
                ),
                None => gettext(view.locale, "This message can only be seen on your phone."),
            };
            mirrored_row(
                ui,
                view.on_right(message),
                |ui| {
                    theme::icon(ui, Icon::Smartphone, 14.0, palette.dim);
                },
                |ui| {
                    theme::text(
                        ui,
                        text,
                        theme::regular(theme::TEXT_BODY),
                        palette.secondary,
                    );
                },
            );
            None
        }
        Content::Unsupported { what } => {
            mirrored_row(
                ui,
                view.on_right(message),
                |ui| {
                    theme::icon(ui, Icon::CircleAlert, 14.0, palette.dim);
                },
                |ui| {
                    theme::text(
                        ui,
                        format!("Unsupported: {what}"),
                        theme::regular(theme::TEXT_BODY),
                        palette.secondary,
                    );
                },
            );
            None
        }
    }
}

/// Horizontal, independently cached cards with overlaid previous/next controls.
/// Keep a partial next card visible and preserve native wheel/touchpad scrolling.
fn carousel(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    card: &crate::model::InteractiveCard,
    width: f32,
    actions: &mut Vec<Action>,
) {
    if !card.body.is_empty() {
        rich_body(
            ui,
            view,
            message,
            &card.body,
            width,
            None,
            Some(width),
            actions,
        );
        ui.add_space(crate::theme::SPACE_XS);
    }
    // Reserve a glimpse of the next card only when there is another card.
    let inset = if card.carousel.len() > 1 { 36.0 } else { 20.0 };
    let card_width = CAROUSEL_CARD_WIDTH.min((width - inset).max(140.0));
    let id = bubble_id(&message.chat, &message.id);
    for direction in [-1, 1] {
        ui.ctx().data_mut(|data| {
            data.remove::<Rect>(id.with(("carousel-arrow", direction)));
        });
    }
    let output = egui::ScrollArea::horizontal()
        .id_salt(("carousel", &message.chat, &message.id))
        .max_width(width)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, true])
        .show_viewport(ui, |ui, viewport| {
            let strip = ui
                .with_layout(Layout::left_to_right(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = CAROUSEL_GAP;
                    for (index, child) in card.carousel.iter().enumerate() {
                        let row = carousel_row(message, index, child);
                        ui.push_id(("carousel-card", index), |ui| {
                            let response = Frame::new()
                                .fill(if message.from_me {
                                    view.palette.bubble_out
                                } else {
                                    view.palette.bubble_in
                                })
                                .corner_radius(widgets::BUBBLE_RADIUS)
                                .inner_margin(Margin {
                                    left: 10,
                                    right: 10,
                                    top: 6,
                                    bottom: 5,
                                })
                                .show(ui, |ui| {
                                    ui.set_width(card_width);
                                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                        ui.set_width(card_width);
                                        if child.image.is_some() {
                                            carousel_picture(
                                                ui, view, message, index, child, card_width,
                                                actions,
                                            );
                                        }
                                        if !child.body.is_empty() {
                                            rich_body(
                                                ui,
                                                view,
                                                &row,
                                                &child.body,
                                                card_width,
                                                None,
                                                Some(card_width),
                                                actions,
                                            );
                                        }
                                        interactive_buttons(
                                            ui, view, &row, child, card_width, actions,
                                        );
                                    });
                                });
                            ui.ctx().data_mut(|data| {
                                data.insert_temp(
                                    bubble_id(&message.chat, &message.id)
                                        .with(("carousel-card", index)),
                                    response.response.rect,
                                )
                            });
                        });
                    }
                })
                .response
                .rect;
            let limit = (strip.width() - viewport.width()).max(0.0);
            let visible = Rect::from_min_size(
                pos2(strip.left() + viewport.left(), strip.top()),
                vec2(viewport.width(), strip.height()),
            );
            if limit > 1.0 {
                for direction in [-1, 1] {
                    let available = if direction < 0 {
                        viewport.left() > 1.0
                    } else {
                        viewport.left() < limit - 1.0
                    };
                    if !available {
                        continue;
                    }
                    let x = if direction < 0 {
                        visible.left() + 26.0
                    } else {
                        visible.right() - 26.0
                    };
                    let rect =
                        Rect::from_center_size(pos2(x, visible.center().y), Vec2::splat(40.0));
                    let arrow = carousel_arrow(
                        ui,
                        &view.palette,
                        rect,
                        id.with(("carousel-arrow", direction)),
                        direction < 0,
                    );
                    if arrow.clicked() {
                        let step = card_width + 20.0 + CAROUSEL_GAP;
                        let target = (viewport.left() + direction as f32 * step).clamp(0.0, limit);
                        // Issue this inside the horizontal ScrollArea so the
                        // conversation's vertical scroll cannot consume it.
                        ui.scroll_with_delta(vec2(viewport.left() - target, 0.0));
                    }
                }
            }
            visible
        });
    super::swipe::yield_to(ui.ctx(), output.inner_rect);
    ui.ctx()
        .data_mut(|data| data.insert_temp(id.with("carousel-viewport"), output.inner));
}

/// Stands in for one carousel card when drawing its text and actions. Only the
/// parent's identity is kept: cloning the whole message would copy every
/// card's thumbnail per card each frame, and the parent's quote and reactions
/// would repeat on each card in copied transcripts.
fn carousel_row(message: &Message, index: usize, card: &crate::model::InteractiveCard) -> Message {
    Message {
        id: format!("{}-card-{index}", message.id),
        chat: message.chat.clone(),
        sender: message.sender.clone(),
        sender_name: message.sender_name.clone(),
        from_me: message.from_me,
        timestamp: message.timestamp,
        history_order: message.history_order,
        content: Content::Interactive {
            text: card.body.clone(),
            card: None,
        },
        status: message.status,
        delivered_at: None,
        read_at: None,
        quoted: None,
        reactions: Vec::new(),
        edited: message.edited,
        mentions: message.mentions.clone(),
        forwarded: false,
        thumbnail: None,
    }
}

fn carousel_arrow(
    ui: &mut egui::Ui,
    palette: &Palette,
    rect: Rect,
    id: egui::Id,
    previous: bool,
) -> egui::Response {
    let label = if previous {
        "Previous card"
    } else {
        "Next card"
    };
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    ui.ctx().data_mut(|data| data.insert_temp(id, rect));
    theme::reveal_focus(&response);
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() || response.has_focus() {
            palette.surface_hover
        } else {
            palette.overlay
        };
        ui.painter().circle_filled(rect.center(), 20.0, fill);
        ui.painter().circle_stroke(
            rect.center(),
            19.5,
            Stroke::new(
                1.0,
                if response.has_focus() {
                    palette.link
                } else {
                    palette.outline
                },
            ),
        );
        theme::paint_icon(
            ui,
            if previous {
                Icon::ChevronLeft
            } else {
                Icon::ChevronRight
            },
            rect,
            if response.is_pointer_button_down_on() {
                21.0
            } else {
                23.0
            },
            palette.text,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
}

/// Draws WhatsApp's media-album items as one compact grid with one download
/// button over it, and returns where each member's tile was drawn.
fn album_content(
    ui: &mut egui::Ui,
    view: &View<'_>,
    messages: &[Message],
    width: f32,
    actions: &mut Vec<Action>,
) -> Vec<(Rect, String)> {
    let gap = ALBUM_GAP;
    let columns = 2;
    let tile = ((width - gap * (columns - 1) as f32) / columns as f32).max(80.0);
    // The grid's outer corners follow the picture's own radius; corners where
    // two tiles meet share one small radius, so the seams read evenly.
    let outer = picture_radius(&view.palette, &messages[0]);
    let inner = ALBUM_SEAM_RADIUS.min(outer);
    let mut tiles = Vec::with_capacity(messages.len());
    for (row, chunk) in messages.chunks(columns).enumerate() {
        // An own bubble lays out right to left; the grid keeps reading order.
        ui.allocate_ui_with_layout(
            vec2(tile * columns as f32 + gap, tile),
            Layout::left_to_right(Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (column, message) in chunk.iter().enumerate() {
                    let left = column > 0;
                    let right = column + 1 < chunk.len();
                    let above = row > 0;
                    let below = (row + 1) * columns + column < messages.len();
                    let corner = |first: bool, second: bool| {
                        if first || second { inner } else { outer }.round() as u8
                    };
                    let corners = CornerRadius {
                        nw: corner(left, above),
                        ne: corner(right, above),
                        sw: corner(left, below),
                        se: corner(right, below),
                    };
                    if let Some(rect) = album_tile(
                        ui,
                        view,
                        message,
                        vec2(tile, tile),
                        corners,
                        (row, column),
                        actions,
                    ) {
                        tiles.push((rect, message.id.clone()));
                    }
                }
            },
        );
    }

    for message in messages {
        let caption = match &message.content {
            Content::Image { caption, .. } | Content::Video { caption, .. } => caption.as_deref(),
            _ => None,
        };
        if let Some(caption) = caption.filter(|caption| !caption.is_empty()) {
            let _ = rich_body(
                ui,
                view,
                message,
                caption,
                width,
                None,
                Some(width),
                actions,
            );
        } else if let Some(copy_rows) = view.copy_rows {
            copy_rows
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(transcript_row(view, message, String::new(), Vec::new()));
        }
    }

    album_download_button(ui, view, messages, &tiles, actions);
    tiles
}

/// Draws one album member with its own download, selection and activation
/// targets, and returns its rect.
fn album_tile(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    size: Vec2,
    corners: CornerRadius,
    (row, column): (usize, usize),
    actions: &mut Vec<Action>,
) -> Option<Rect> {
    let media = message.content.media()?;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let kind = if matches!(message.content, Content::Image { .. }) {
        "Photo"
    } else {
        "Video"
    };
    let state = match (&media.path, &media.state) {
        (Some(_), _) => "Open".to_owned(),
        (None, MediaState::Downloading) => "Downloading".to_owned(),
        (None, MediaState::Failed(error)) => format!("Failed: {error}"),
        (None, MediaState::Idle) => "Download".to_owned(),
    };
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{kind}, {state}"))
    });
    theme::reveal_focus(&response);
    if ui.is_rect_visible(rect) {
        let opacity = hide_source(ui, message);
        ui.painter()
            .rect_filled(rect, corners, view.palette.surface);
        let uri = media
            .path
            .as_ref()
            .filter(|_| matches!(message.content, Content::Image { .. }))
            .map(|path| crate::image_cache::fit_uri(ui.ctx(), path, size))
            .or_else(|| {
                message.thumbnail.as_deref().map(|bytes| {
                    thumbnail_uri(
                        ui.ctx(),
                        &message.chat,
                        &format!("{}-album-{row}-{column}", message.id),
                        bytes,
                    )
                })
            });
        if let Some(uri) = uri {
            let image = egui::Image::new(uri);
            let dimensions = match image.load_for_size(ui.ctx(), size) {
                Ok(egui::load::TexturePoll::Ready { texture }) => Some(texture.size),
                Ok(egui::load::TexturePoll::Pending { .. }) => Some(vec2(
                    media.width.unwrap_or(1) as f32,
                    media.height.unwrap_or(1) as f32,
                )),
                Err(_) => None,
            };
            if let Some(dimensions) = dimensions {
                let ratio = dimensions.x / dimensions.y.max(1.0);
                let target = size.x / size.y.max(1.0);
                let uv = if ratio > target {
                    vec2(target / ratio, 1.0)
                } else {
                    vec2(1.0, ratio / target)
                };
                image
                    .uv(Rect::from_center_size(pos2(0.5, 0.5), uv))
                    .fit_to_exact_size(size)
                    .corner_radius(corners)
                    .paint_at(ui, rect);
            }
        }
        if matches!(message.content, Content::Video { .. }) {
            theme::paint_icon(ui, Icon::Play, rect, 30.0, Color32::WHITE);
        }
        if not_sent(message) {
            let starred = view.starred.is_some_and(|ids| ids.contains(&message.id));
            let pinned = view.pins.is_some_and(|ids| ids.contains(&message.id));
            footer_over_picture(ui, view, message, rect, starred, pinned, actions);
        }
        show_source(ui, opacity);
    }
    // A motion photo in an album keeps its own badge and clip.
    if let Content::Image {
        motion: Some(motion),
        ..
    } = &message.content
    {
        motion_clip(ui, view, message, motion, rect, actions);
    }
    theme::focus_outline_corners(ui, response.id, rect, corners);
    // Each member keeps its own failure: the others stay usable, and a click
    // on this one retries it.
    let response = if let MediaState::Failed(error) = &media.state {
        response.on_hover_text(format!("{error} · Click to retry"))
    } else {
        response
    };
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        if let Some(path) = &media.path {
            // A photo or a clip the viewer plays opens there, over the
            // chat's album; anything else goes to the system's own viewer.
            actions.push(match crate::image_preview::open_target(path, true) {
                crate::image_preview::OpenTarget::Preview => Action::PreviewImage {
                    path: path.clone(),
                    chat: message.chat.clone(),
                    message: message.id.clone(),
                    card: None,
                },
                crate::image_preview::OpenTarget::External => Action::OpenFile(path.clone()),
            });
        } else if !matches!(media.state, MediaState::Downloading) {
            actions.push(Action::Download {
                manual: true,
                card: None,
                chat: message.chat.clone(),
                message: message.id.clone(),
            });
        }
    } else if media.path.is_none()
        && matches!(media.state, MediaState::Idle)
        && ui.is_rect_visible(rect)
        && auto_download_allowed(media, false, view.auto_download)
    {
        // A member comes into view as a single photo or video would, and
        // downloads by itself under the same setting and size limit.
        actions.push(Action::Download {
            manual: false,
            card: None,
            chat: message.chat.clone(),
            message: message.id.clone(),
        });
    }
    ui.ctx()
        .data_mut(|data| data.insert_temp(album_tile_id(&view.chat.id, &message.id), rect));
    Some(rect)
}

/// Where an album member's tile was drawn, for interaction tests.
pub fn album_tile_id(chat: &str, message: &str) -> egui::Id {
    bubble_id(chat, message).with("album-tile")
}

/// A carousel uses a short image preview; opening it shows the full picture.
fn carousel_picture(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    index: usize,
    card: &crate::model::InteractiveCard,
    width: f32,
    actions: &mut Vec<Action>,
) {
    let Some(media) = &card.image else { return };
    let size = vec2(width, width * 0.56);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let label = match (&media.path, &media.state) {
        (Some(_), _) => "Open card image",
        (None, MediaState::Failed(_)) => "Retry card image download",
        (None, MediaState::Downloading) => "Downloading card image",
        (None, MediaState::Idle) => "Download card image",
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    // Tab can land on a card scrolled out of the carousel's viewport.
    theme::reveal_focus(&response);
    let visible = ui.is_rect_visible(rect);
    if visible {
        ui.painter().rect_filled(rect, 6.0, view.palette.surface);
        let uri = media
            .path
            .as_ref()
            .map(|path| crate::image_cache::fit_uri(ui.ctx(), path, size))
            .or_else(|| {
                card.thumbnail.as_deref().map(|bytes| {
                    thumbnail_uri(
                        ui.ctx(),
                        &message.chat,
                        &format!("{}-card-{index}", message.id),
                        bytes,
                    )
                })
            });
        if let Some(uri) = uri {
            let image = egui::Image::new(uri);
            let dimensions = match image.load_for_size(ui.ctx(), size) {
                Ok(egui::load::TexturePoll::Ready { texture }) => Some(texture.size),
                Ok(egui::load::TexturePoll::Pending { .. }) => Some(vec2(
                    media.width.unwrap_or(16) as f32,
                    media.height.unwrap_or(9) as f32,
                )),
                Err(_) => None,
            };
            if let Some(dimensions) = dimensions {
                let ratio = dimensions.x / dimensions.y.max(1.0);
                let target = size.x / size.y.max(1.0);
                let uv_size = if ratio > target {
                    vec2(target / ratio, 1.0)
                } else {
                    vec2(1.0, ratio / target)
                };
                image
                    .uv(Rect::from_center_size(pos2(0.5, 0.5), uv_size))
                    .fit_to_exact_size(size)
                    // Nested in its card's bubble corner, less the room between.
                    .corner_radius(widgets::BUBBLE_RADIUS - 4)
                    .paint_at(ui, rect);
            } else if media.path.is_some() {
                theme::paint_icon(ui, Icon::CircleAlert, rect, 24.0, view.palette.danger);
                ui.painter().text(
                    rect.center() + vec2(0.0, 24.0),
                    Align2::CENTER_CENTER,
                    "Could not display this picture. Click to open it.",
                    theme::regular(theme::TEXT_CAPTION),
                    view.palette.secondary,
                );
            }
        }
        if media.path.is_none() {
            let disc = Rect::from_center_size(rect.center(), Vec2::splat(42.0));
            ui.painter()
                .circle_filled(disc.center(), 21.0, Color32::from_black_alpha(130));
            match &media.state {
                MediaState::Downloading => theme::paint_spinner(ui, disc, 20.0, Color32::WHITE),
                MediaState::Failed(_) => {
                    theme::paint_icon(ui, Icon::CircleAlert, disc, 20.0, Color32::WHITE);
                    ui.painter().text(
                        rect.center() + vec2(0.0, 34.0),
                        Align2::CENTER_CENTER,
                        "Download failed. Click to retry.",
                        theme::regular(theme::TEXT_CAPTION),
                        Color32::WHITE,
                    );
                }
                MediaState::Idle => {
                    theme::paint_icon(ui, Icon::Download, disc, 20.0, Color32::WHITE)
                }
            }
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.shrink(1.0),
                6.0,
                Stroke::new(theme::FOCUS_STROKE_WIDTH, view.palette.link),
                egui::StrokeKind::Inside,
            );
        }
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let clicked = response.clicked();
    if let MediaState::Failed(error) = &media.state {
        response.on_hover_text(format!("{error} · Click to retry"));
    }
    if let Some(path) = &media.path {
        if clicked {
            // A card's picture opens in the viewer, among the chat's album,
            // as any other photo does.
            actions.push(match crate::image_preview::open_target(path, true) {
                crate::image_preview::OpenTarget::Preview => Action::PreviewImage {
                    path: path.clone(),
                    chat: message.chat.clone(),
                    message: message.id.clone(),
                    card: Some(index),
                },
                crate::image_preview::OpenTarget::External => Action::OpenFile(path.clone()),
            });
        }
    } else if !matches!(media.state, MediaState::Downloading)
        && (clicked
            || (visible
                && auto_download_allowed(media, false, view.auto_download)
                && matches!(media.state, MediaState::Idle)))
    {
        actions.push(Action::Download {
            manual: clicked,
            chat: message.chat.clone(),
            message: message.id.clone(),
            card: Some(index),
        });
    }
}

/// Full-width action rows below the message timestamp, matching business cards.
/// Show only executable actions as active, with the same keyboard path as clicks.
fn interactive_buttons(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    card: &crate::model::InteractiveCard,
    width: f32,
    actions: &mut Vec<Action>,
) {
    use crate::model::InteractiveAction;
    let palette = &view.palette;
    let spacing = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    for (index, button) in card.buttons.iter().enumerate() {
        let sends = matches!(
            button.action,
            InteractiveAction::Reply | InteractiveAction::Select(_)
        );
        let enabled = button.url.is_some()
            || match &button.action {
                InteractiveAction::Copy(_) => true,
                InteractiveAction::Reply | InteractiveAction::Select(_) => {
                    view.connected
                        && view.chat.can_send()
                        && !message.from_me
                        && !message.edited
                        && !view
                            .interactive_pending
                            .contains(&(message.chat.clone(), message.id.clone()))
                }
                InteractiveAction::Unavailable => false,
            };
        // Muted/link colours target incoming surfaces; outgoing tinted bubbles
        // need the main foreground to keep small labels readable in both themes.
        let color = if message.from_me {
            palette.text
        } else if enabled {
            palette.link
        } else {
            palette.secondary
        };
        let icon = if button.url.is_some() {
            Some(Icon::ExternalLink)
        } else {
            match button.action {
                InteractiveAction::Reply => None,
                InteractiveAction::Select(_) => Some(Icon::ListChecks),
                InteractiveAction::Copy(_) => Some(Icon::Copy),
                InteractiveAction::Unavailable => Some(Icon::Smartphone),
            }
        };
        let line = widgets::line(
            ui,
            &button.label,
            theme::medium(theme::TEXT_BODY),
            color,
            (width - 48.0).max(1.0),
            2,
        );
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, _) = ui.allocate_exact_size(
            vec2(width, (line.size().y + 22.0).max(44.0)),
            Sense::hover(),
        );
        // Action rows belong to the card itself, including its side padding.
        // The final row follows the bubble's bottom corners and margin.
        let last = index + 1 == card.buttons.len() && !card.needs_phone;
        let row_rect = Rect::from_min_max(
            rect.min - vec2(10.0, 0.0),
            rect.max + vec2(10.0, if last { 5.0 } else { 0.0 }),
        );
        let corners = CornerRadius {
            sw: if last { 10 } else { 0 },
            se: if last { 10 } else { 0 },
            ..CornerRadius::ZERO
        };
        let response = ui.interact(
            row_rect,
            bubble_id(&message.chat, &message.id).with(("interactive-action", index)),
            sense,
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &button.label)
        });
        theme::reveal_focus(&response);
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                bubble_id(&message.chat, &message.id).with(("interactive-button", index)),
                row_rect,
            )
        });
        if ui.is_rect_visible(rect) {
            if enabled && (response.hovered() || response.has_focus()) {
                ui.painter().rect_filled(
                    row_rect,
                    corners,
                    palette
                        .text
                        .gamma_multiply(if response.is_pointer_button_down_on() {
                            0.08
                        } else {
                            0.04
                        }),
                );
            }
            ui.painter().hline(
                row_rect.x_range(),
                rect.top(),
                Stroke::new(1.0, palette.secondary.gamma_multiply(0.2)),
            );
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect.shrink(2.0),
                    4.0,
                    Stroke::new(1.0, palette.link),
                    egui::StrokeKind::Inside,
                );
            }
            let inset = if icon.is_some() { 22.0 } else { 0.0 };
            let content_width = line.size().x + inset;
            let left = rect.center().x - content_width / 2.0;
            if let Some(icon) = icon {
                theme::paint_icon(
                    ui,
                    icon,
                    Rect::from_center_size(
                        egui::pos2(left + 7.0, rect.center().y),
                        Vec2::splat(14.0),
                    ),
                    14.0,
                    color,
                );
            }
            line.paint(
                ui,
                egui::pos2(left + inset, rect.center().y - line.size().y / 2.0),
                color,
            );
        }
        let reply = |choice| Action::ReplyInteractive {
            chat: message.chat.clone(),
            message: message.id.clone(),
            button: index,
            choice,
        };
        if !enabled {
            let reason = if sends
                && view
                    .interactive_pending
                    .contains(&(message.chat.clone(), message.id.clone()))
            {
                "Sending reply…"
            } else if sends && !view.connected {
                "Connect to WhatsApp to reply"
            } else if sends && !view.chat.can_send() {
                "This conversation is read-only"
            } else if sends && message.from_me {
                "Reply options are for the recipient"
            } else {
                "Open this option in WhatsApp Web or on your phone"
            };
            response.on_hover_text(format!("{}\n{reason}", button.label));
        } else if let Some(url) = &button.url {
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("{}\n{url}", button.label))
                .clicked()
            {
                actions.push(Action::ReadLink(url.clone()));
            }
        } else {
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            match &button.action {
                InteractiveAction::Reply => {
                    if response
                        .on_hover_text(format!("Send reply: {}", button.label))
                        .clicked()
                    {
                        actions.push(reply(None));
                    }
                }
                InteractiveAction::Copy(code) => {
                    if response.on_hover_text("Copy code").clicked() {
                        actions.push(Action::CopyText(code.clone()));
                    }
                }
                InteractiveAction::Select(_) => {
                    if response.clicked() {
                        actions.push(Action::ShowDialog(crate::model::Dialog::InteractiveList {
                            chat: message.chat.clone(),
                            message: message.id.clone(),
                            button: index,
                        }));
                    }
                }
                InteractiveAction::Unavailable => {}
            }
        }
    }
    if card.needs_phone {
        ui.add_space(8.0);
        widgets::rich_text(
            ui,
            "More content in WhatsApp Web or on your phone",
            theme::regular(theme::TEXT_CAPTION),
            palette.secondary,
        );
    }
    ui.spacing_mut().item_spacing.y = spacing;
}

/// Draws formatted message text. `reserve` leaves footer space on the last
/// line. `span` sets a minimum left-aligned row width for text below cards.
#[allow(clippy::too_many_arguments)]
fn rich_body(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    text: &str,
    width: f32,
    reserve: Option<f32>,
    span: Option<f32>,
    actions: &mut Vec<Action>,
) -> Option<Rect> {
    let palette = view.palette;
    let mentions = mentions_of(view, message);
    let style = markup::Style {
        size: BODY_SIZE,
        color: palette.text,
        secondary: palette.secondary,
        link: palette.link,
        mention: palette.accent,
        emoji: emoji_sizes(&palette, message),
    };
    let laid = markup::layout(ui, text, &mentions, &style, width);
    let rtl = crate::bidi::message_rtl(text);
    let last_row = laid.galley.rows.last().map_or(0.0, |row| row.row.size.x);
    // Right-aligned text ends at the block's edge. Like official WhatsApp,
    // only a single line keeps the time beside it; otherwise it gets a row.
    let single = laid.galley.rows.len() == 1 && span.is_none();
    let inline = reserve.filter(|reserve| last_row + 8.0 + reserve <= width && (!rtl || single));
    let size = laid.galley.size();
    let mut allocation = match inline {
        Some(reserve) => vec2(size.x.max(last_row + 8.0 + reserve), size.y),
        None => size,
    };
    if let Some(span) = span {
        // Span the card width and keep the text left-aligned in own bubbles.
        allocation.x = allocation.x.max(span);
    }
    // Register the body for transcript formatting when copying across messages.
    if let Some(copy_rows) = view.copy_rows {
        copy_rows
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(transcript_row(
                view,
                message,
                laid.galley.text().to_owned(),
                laid.placements().to_vec(),
            ));
    }
    // Click links and drag to select text.
    // Text selection and web links do not need a sequential Tab stop.
    // The surrounding transcript remains available to accessibility readers.
    let (_, rect) = ui.allocate_space(allocation);
    // egui matches selection endpoints to widgets by id every frame and drops
    // the selection when one is missed. A positional auto id shifts whenever
    // a sibling allocates differently (virtualized rows), killing the
    // selection mid-drag; an explicit id keeps the anchor alive.
    let id = bubble_id(&view.chat.id, &message.id);
    // Starting a browser-style sweep on a plain text message should work from
    // anywhere in its bubble, including the footer and generous side padding.
    // Captioned media keeps the narrower expansion so this response cannot
    // cover the picture or another control inside the same bubble.
    let selection_rect = ui
        .ctx()
        .data(|data| data.get_temp::<Rect>(id.with("rect")))
        .map(|bubble| {
            // Virtualized rows can move between frames. Align the cached bubble
            // to this frame's body before expanding its input target, so it
            // cannot cover a neighboring message after a layout change.
            let bubble = ui
                .ctx()
                .data(|data| data.get_temp::<Rect>(id.with("body")))
                .map(|previous| {
                    let mut bubble = bubble.translate(rect.min - previous.min);
                    bubble.max += rect.size() - previous.size();
                    bubble
                })
                .unwrap_or(bubble);
            if matches!(message.content, Content::Text { .. }) {
                let mut target = bubble.union(rect);
                // Quote and preview cards have their own click actions and
                // were registered before the text. Keep their current-frame
                // rectangles outside this later, enlarged input target.
                for kind in ["quote", "preview"] {
                    let present = if kind == "quote" {
                        quote_inside(&view.palette, message)
                    } else {
                        matches!(
                            message.content,
                            Content::Text {
                                preview: Some(_),
                                ..
                            }
                        )
                    };
                    if !present {
                        continue;
                    }
                    if let Some(card) = ui.ctx().data(|data| data.get_temp::<Rect>(id.with(kind))) {
                        target.min.y = target.min.y.max(card.bottom());
                    }
                }
                target
            } else {
                rect.expand2(vec2(10.0, 6.0)).intersect(bubble).union(rect)
            }
        })
        .unwrap_or(rect);
    let response = ui.interact(
        selection_rect,
        id.with("body-text"),
        Sense::CLICK | Sense::DRAG,
    );
    // The expanded target owns pointer input in the padding. Preserve the
    // bubble gestures that lived there before, while double-clicks on actual
    // text still select a word.
    let padding = response
        .interact_pointer_pos()
        .is_some_and(|pointer| !rect.contains(pointer));
    if padding {
        reply_on_double_click(&response, view, message, actions);
        if response.clicked() && !response.double_clicked() {
            let modifiers = ui.input(|input| input.modifiers);
            if view.selecting {
                actions.push(if modifiers.shift {
                    Action::SelectRange(message.id.clone())
                } else {
                    Action::ToggleSelected(message.id.clone())
                });
            } else if modifiers.command {
                actions.push(Action::SelectMessage(message.id.clone()));
            }
        }
    }
    // On our own editable text a double-click edits it, on the words too.
    if !padding && can_edit_inline(view, message) && response.double_clicked() {
        start_inline_edit(ui.ctx(), view, message);
    }
    // Store the body rect for selection tests.
    ui.ctx().data_mut(|data| {
        data.insert_temp(id.with("body"), rect);
    });
    // Keep off-screen selected bodies registered so scrolling does not lose
    // the selection anchor or omit copied text.
    let visible = ui.is_rect_visible(rect);
    let selection_alive = ui.input(|input| input.pointer.primary_down())
        || ui
            .ctx()
            .plugin_opt::<egui::text_selection::LabelSelectionState>()
            .is_some_and(|plugin| plugin.lock().has_selection());
    let origin = if rtl && inline.is_none() {
        pos2(rect.right() - size.x, rect.top())
    } else {
        rect.min
    };
    if visible || selection_alive {
        markup::paint_selectable(ui, &laid, &response, origin, palette.text, visible);
    }
    let message_number = crate::i18n::gettext(view.locale, "Message");
    let copy_number = crate::i18n::gettext(view.locale, "Copy number");
    let menu_labels = [message_number.as_ref(), copy_number.as_ref()];
    for (range, url) in &laid.links {
        let Some(phone) = url.strip_prefix("tel:") else {
            continue;
        };
        let number = phone.strip_prefix('+').unwrap_or(phone);
        let copy_text: String = laid
            .galley
            .text()
            .chars()
            .skip(range.start)
            .take(range.len())
            .collect();
        for (row, bounds) in crate::bidi::char_bounds_by_row(&laid.galley, range.start, range.end) {
            let link = ui
                .interact(
                    bounds.translate(origin.to_vec2()).expand(2.0),
                    bubble_id(&view.chat.id, &message.id).with((
                        "phone-link",
                        range.start,
                        range.end,
                        row,
                    )),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            link.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), number)
            });
            theme::reveal_focus(&link);
            let link = focus::phone_link(link);
            egui::Popup::menu(&link)
                .id(link.id.with("popup"))
                .width(widgets::menu_width(ui, &menu_labels, true))
                .frame(widgets::menu_frame(&view.chat_palette))
                .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
                .show_frosted(ui.ctx(), |ui| {
                    #[cfg(test)]
                    let message_rect =
                        Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 28.0));
                    let message_clicked =
                        widgets::menu_item(ui, &view.chat_palette, None, message_number.as_ref());
                    #[cfg(test)]
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(link.id.with("test-message-action"), message_rect);
                    });
                    if message_clicked {
                        actions.push(Action::NewContact {
                            phone: number.to_owned(),
                            first: String::new(),
                            last: String::new(),
                            to_phone: None,
                        });
                    }
                    #[cfg(test)]
                    let copy_rect =
                        Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 28.0));
                    let copy_clicked = widgets::menu_item(
                        ui,
                        &view.chat_palette,
                        Some(Icon::Copy),
                        copy_number.as_ref(),
                    );
                    #[cfg(test)]
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(link.id.with("test-copy-action"), copy_rect);
                    });
                    if copy_clicked {
                        actions.push(Action::CopyText(copy_text.clone()));
                    }
                });
        }
    }
    if !laid.links.is_empty()
        && let Some(pos) = response.hover_pos()
        && laid
            .galley
            .rows
            .iter()
            .any(|row| Rect::from_min_size(origin + row.pos.to_vec2(), row.row.size).contains(pos))
    {
        let cursor = laid.galley.cursor_from_pos(pos - origin);
        if let Some(url) = laid.link_at(cursor.index.0) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if !url.starts_with("tel:") && response.clicked() {
                actions.push(Action::ReadLink(url.to_owned()));
            }
        }
    }
    inline.map(|reserve| {
        Rect::from_min_max(
            pos2(rect.right() - reserve, rect.bottom() - 15.0),
            rect.right_bottom(),
        )
    })
}

/// Link preview with image, title, and description.
fn preview_card(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    preview: &LinkPreview,
    width: f32,
    actions: &mut Vec<Action>,
) {
    let palette = view.palette;
    let thumbnail = message
        .thumbnail
        .as_deref()
        .map(|bytes| (message.chat.as_str(), message.id.as_str(), bytes));
    let (bleed, radius) = edge_card(ui, &palette, 6);
    let response = Frame::new()
        .fill(palette.window.gamma_multiply(0.35))
        .corner_radius(CornerRadius::same(radius))
        .outer_margin(bleed)
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            // Include margins in the settled card width.
            let card_width = (width - bleed.sum().x - 16.0).max(0.0);
            ui.set_width(card_width);
            preview_layout(ui, &palette, preview, thumbnail, card_width);
        })
        .response;
    let card = response.rect - bleed;
    ui.ctx().data_mut(|data| {
        data.insert_temp(bubble_id(&view.chat.id, &message.id).with("preview"), card);
    });
    let response = ui
        .interact(card, ui.id().with(("preview", &message.id)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        actions.push(Action::ReadLink(preview.url.clone()));
    }
}

/// The inside of a link preview card, a bubble's or the composer's: a
/// 64-point thumbnail (from `thumbnail`'s chat, image id and JPEG), then the
/// title, up to two lines of description and the domain, `card_width` wide.
/// Returns where it was laid out.
fn preview_layout(
    ui: &mut egui::Ui,
    palette: &Palette,
    preview: &LinkPreview,
    thumbnail: Option<(&str, &str, &[u8])>,
    card_width: f32,
) -> Rect {
    let domain = preview
        .url
        .split("://")
        .nth(1)
        .unwrap_or(&preview.url)
        .split('/')
        .next()
        .unwrap_or_default()
        .to_owned();
    // Limit text to the space beside the thumbnail and keep it
    // left-aligned in own bubbles.
    let column = (card_width - if thumbnail.is_some() { 72.0 } else { 0.0 }).max(0.0);
    ui.allocate_ui_with_layout(vec2(card_width, 0.0), Layout::top_down(Align::Min), |ui| {
        ui.set_width(card_width);
        ui.horizontal(|ui| {
            if let Some((chat, id, bytes)) = thumbnail {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
                // Off-screen cards are laid out too; only a visible
                // one keeps its thumbnail resident.
                if ui.is_rect_visible(rect) {
                    let uri = thumbnail_uri(ui.ctx(), chat, id, bytes);
                    egui::Image::new(uri)
                        .fit_to_exact_size(rect.size())
                        .corner_radius(4.0)
                        .paint_at(ui, rect);
                }
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.set_width(column);
                if let Some(title) = &preview.title {
                    widgets::rich_text(ui, title, theme::semibold(13.5), palette.text);
                }
                if let Some(description) = &preview.description {
                    let line = widgets::line(
                        ui,
                        description,
                        theme::regular(12.5),
                        palette.secondary,
                        ui.available_width(),
                        2,
                    );
                    let (rect, _) = ui.allocate_exact_size(line.size(), Sense::hover());
                    line.paint(ui, rect.min, palette.secondary);
                }
                theme::text(ui, &domain, theme::regular(12.0), palette.dim);
            });
        });
    })
    .response
    .rect
}

/// A location as a card: the map preview WhatsApp sent across the top, then
/// a pinned title, an optional detail line, and a link to open the spot.
#[expect(clippy::too_many_arguments)]
fn location_card(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    preview_key: &str,
    title: &str,
    detail: Option<String>,
    note: Option<String>,
    (latitude, longitude): (f64, f64),
    actions: &mut Vec<Action>,
) {
    let palette = view.palette;
    // A bounded, left-aligned layout: own bubbles inherit right-to-left flow,
    // which would otherwise stretch the card and make its width oscillate.
    let card = ui.available_width().min(LOCATION_CARD_WIDTH);
    ui.allocate_ui_with_layout(vec2(card, 0.0), Layout::top_down(Align::Min), |ui| {
        ui.set_width(card);
        ui.spacing_mut().item_spacing.y = 2.0;
        // The preview already marks the spot. Crop the square preview to the
        // card's shape.
        if let Some(bytes) = message.thumbnail.as_deref()
            && !bytes.is_empty()
        {
            let uri = thumbnail_uri(ui.ctx(), &message.chat, preview_key, bytes);
            let height = (card * 0.56).round();
            let crop = (1.0 - height / card) / 2.0;
            ui.add(
                egui::Image::new(uri)
                    .maintain_aspect_ratio(false)
                    .uv(Rect::from_min_max(pos2(0.0, crop), pos2(1.0, 1.0 - crop)))
                    .fit_to_exact_size(Vec2::new(card, height))
                    .corner_radius(theme::RADIUS_SMALL),
            );
            ui.add_space(crate::theme::SPACE_XS);
        }
        ui.horizontal(|ui| {
            theme::icon(ui, Icon::MapPin, 16.0, palette.accent);
            widgets::rich_text(ui, title, theme::medium(theme::TEXT_BODY), palette.text);
        });
        if let Some(detail) = detail {
            widgets::rich_text(
                ui,
                &detail,
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
            );
        }
        if let Some(note) = note {
            widgets::rich_text(
                ui,
                &note,
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
            );
        }
        if theme::link(
            ui,
            crate::i18n::gettext(view.locale, "Open in a map").as_ref(),
            theme::regular(theme::TEXT_CAPTION),
            palette.link,
        )
        .clicked()
        {
            let spot = Spot {
                latitude,
                longitude,
            };
            actions.push(Action::OpenUrl(crate::geo::map_url(spot)));
        }
    });
}

pub(crate) fn thumbnail_uri(ctx: &egui::Context, chat: &str, id: &str, bytes: &[u8]) -> String {
    let uri = format!(
        "bytes://thumb-{}-{}",
        chat.chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>(),
        id
    );
    crate::image_cache::include(ctx, &uri, bytes);
    uri
}

/// Default image bounds based on [`CARD_WIDTH`].
const PICTURE_WIDTH: f32 = CARD_WIDTH;

const PICTURE_HEIGHT: f32 = 440.0;
const STICKER_SIDE: f32 = 180.0;
/// Height of a header row, the chat list's and the conversation's alike, so
/// their titles share a centre line.
pub(crate) const HEADER_ROW: f32 = 44.0;

/// Fits an image within bounds without upscaling and with a readable minimum.
fn fit_picture(width: f32, height: f32, max_width: f32, max_height: f32) -> Vec2 {
    let (width, height) = if width > 0.0 && height > 0.0 {
        (width, height)
    } else {
        (4.0, 3.0)
    };
    let max_width = max_width.max(0.0);
    let max_height = max_height.max(0.0);
    let scale = (max_width / width).min(max_height / height).clamp(0.0, 1.0);
    let scale = if width * scale < 120.0 {
        (120.0 / width).min(max_width / width).max(0.0)
    } else {
        scale
    };
    vec2(
        (width * scale).max(0.0),
        (height * scale).max(90.0).max(0.0),
    )
}

/// Fits a sticker to the standard square size.
fn fit_sticker(width: f32, height: f32) -> Vec2 {
    let (width, height) = if width > 0.0 && height > 0.0 {
        (width, height)
    } else {
        (1.0, 1.0)
    };
    let scale = (STICKER_SIDE / width).min(STICKER_SIDE / height);
    vec2(width * scale, height * scale)
}

/// Reserved size for an image or video before and after download.
fn frame_size(
    media: &Media,
    thumbnail_hint: Option<(u32, u32)>,
    max_width: f32,
    max_height: f32,
) -> Vec2 {
    let (w, h) = match (media.width, media.height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => (w as f32, h as f32),
        _ => match thumbnail_hint {
            Some((w, h)) if w > 0 && h > 0 => (w as f32, h as f32),
            _ => (4.0, 3.0),
        },
    };
    fit_picture(w, h, max_width, max_height)
}

/// The room a photo has in a column `width` wide.
fn photo_bounds(palette: &Palette, message: &Message, width: f32) -> Vec2 {
    vec2(width.min(picture_limit(palette, message)), PICTURE_HEIGHT)
}

/// The size a photo was last drawn at within `bounds`, when known, else the
/// one its message gives it.
fn photo_size(ctx: &egui::Context, media: &Media, bounds: Vec2) -> Vec2 {
    let drawn = media
        .path
        .as_ref()
        .and_then(|path| ctx.data(|data| data.get_temp::<Vec2>(picture_pixels_id(path))));
    match drawn {
        Some(pixels) => fit_picture(pixels.x, pixels.y, bounds.x, bounds.y),
        None => frame_size(media, None, bounds.x, bounds.y),
    }
}

/// Where the pixel size of the picture at `path` is kept once it has been drawn.
fn picture_pixels_id(path: &Path) -> egui::Id {
    egui::Id::new(("picture-pixels", path))
}

/// The size a clip's frame takes in a column `width` wide. Without its size it
/// is a widescreen frame that fills the bubble: the hint is in pixels, so a
/// bare 16 by 9 would shrink it to the narrowest picture.
fn clip_size(palette: &Palette, message: &Message, media: &Media, width: f32) -> Vec2 {
    let limit = width.min(picture_limit(palette, message));
    frame_size(
        media,
        Some((1280, 720)),
        limit,
        PICTURE_HEIGHT.min(limit * 1.3),
    )
}

/// Draws an image or sticker, using its preview until downloaded. Returns its width.
fn picture(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    media: &Media,
    width: f32,
    sticker: Option<bool>,
    actions: &mut Vec<Action>,
) -> Rect {
    let palette = view.palette;
    let radius = picture_radius(&palette, message);
    let Vec2 {
        x: max_width,
        y: max_height,
    } = match sticker {
        Some(_) => Vec2::splat(STICKER_SIDE),
        None => photo_bounds(&palette, message, width),
    };
    if let Some(path) = &media.path {
        // Phones often leave a sticker's animated flag out, so a downloaded
        // file that says it moves is played as well.
        let sticker = sticker.map(|animated| animated || crate::ui::picker::moves(ui.ctx(), path));
        if sticker == Some(true) {
            let size = fit_sticker(
                media.width.unwrap_or(180) as f32,
                media.height.unwrap_or(180) as f32,
            );
            let (rect, response) = ui.allocate_exact_size(size, Sense::click());
            if ui.is_rect_visible(rect) {
                // Stickers play and loop on their own while on screen, as on
                // the phone, not only under the pointer.
                match animation::autoplay(ui, path, rect, view.animate, response.hovered()) {
                    animation::Frame::Ready(texture) => {
                        ui.painter().image(
                            texture.id(),
                            rect,
                            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    _ => {
                        ui.painter().rect_filled(rect, radius, palette.surface);
                        theme::paint_icon(ui, Icon::Sticker, rect, 32.0, palette.secondary);
                    }
                }
            }
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                actions.push(Action::PreviewSticker(path.clone()));
            }
            return rect;
        }
        // A row that is off screen only reserves its space. Loading the image
        // decodes it and uploads a texture, so it waits until it is scrolled
        // into view, and `image_cache` can release it once it leaves again.
        // The space is the size the picture was last drawn at, when known:
        // a message without dimensions (or with wrong ones) would otherwise
        // take one height on screen and another off it, and a picture across
        // the top edge of a transcript held at its end would flip between
        // them on every frame, shaking the whole chat (#179).
        let fit = |pixels: Vec2| {
            if sticker.is_some() {
                fit_sticker(pixels.x, pixels.y)
            } else {
                fit_picture(pixels.x, pixels.y, max_width, max_height)
            }
        };
        let pixels_id = picture_pixels_id(path);
        let drawn = ui.ctx().data(|data| data.get_temp::<Vec2>(pixels_id));
        let reserved = drawn.map_or_else(|| frame_size(media, None, max_width, max_height), fit);
        // Shown whole, so decoded only as large as it fits the bounds. A
        // sticker here is still (a moving one played above), so its WebP
        // decodes off the interface thread like a photo.
        let image = if sticker.is_some() {
            widgets::fitted_sticker(ui, path, vec2(max_width, max_height))
        } else {
            widgets::fitted_image_within(ui, path, vec2(max_width, max_height))
        };
        let position = ui.next_widget_position();
        if !ui.is_rect_visible(Rect::from_min_size(position, reserved)) {
            return ui.allocate_exact_size(reserved, Sense::hover()).0;
        }
        // While the picture decodes its blurred thumbnail stands in, and the
        // sharp picture fades in over it once ready. One already decoded, as
        // when scrolled back to, shows at once.
        let placeholder = message
            .thumbnail
            .as_deref()
            .filter(|_| sticker.is_none())
            .map(|bytes| thumbnail_uri(ui.ctx(), &message.chat, &message.id, bytes));
        let sharpen_id = pixels_id.with("sharpen");
        // A picture that just finished downloading lifts the dimming and the
        // spinner it had while it came, rather than dropping them at once.
        let veil = theme::animate(
            ui.ctx(),
            download_veil_id(message),
            false,
            theme::MOTION_PANEL,
        );
        return match image.load_for_size(ui.ctx(), vec2(max_width, max_height)) {
            Ok(egui::load::TexturePoll::Ready { texture }) => {
                if drawn != Some(texture.size) {
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(pixels_id, texture.size));
                }
                let size = fit(texture.size);
                let waited = ui
                    .ctx()
                    .data(|data| data.get_temp::<bool>(sharpen_id))
                    .is_some();
                let sharp = if waited {
                    theme::animate(ui.ctx(), sharpen_id, true, theme::MOTION_PANEL)
                } else {
                    1.0
                };
                if sharp >= 1.0 && waited {
                    ui.ctx().data_mut(|data| data.remove::<bool>(sharpen_id));
                }
                if sharp < 1.0
                    && let Some(uri) = &placeholder
                {
                    egui::Image::new(uri.clone())
                        .fit_to_exact_size(size)
                        .corner_radius(radius)
                        .paint_at(ui, Rect::from_min_size(ui.next_widget_position(), size));
                }
                let response = ui.add(
                    image
                        .fit_to_exact_size(size)
                        .corner_radius(if sticker.is_some() { 0.0 } else { radius })
                        .tint(Color32::WHITE.gamma_multiply(sharp))
                        .sense(Sense::click()),
                );
                let rect = response.rect;
                paint_download_veil(ui, rect, radius, veil);
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    let action = match sticker {
                        Some(_) => Action::PreviewSticker(path.clone()),
                        None => match crate::image_preview::open_target(path, true) {
                            crate::image_preview::OpenTarget::Preview => Action::PreviewImage {
                                path: path.clone(),
                                chat: view.chat.id.clone(),
                                message: message.id.clone(),
                                card: None,
                            },
                            crate::image_preview::OpenTarget::External => {
                                Action::OpenFile(path.clone())
                            }
                        },
                    };
                    actions.push(action);
                }
                rect
            }
            Ok(egui::load::TexturePoll::Pending { .. }) => {
                // A picture released while away loads again at its old size.
                let size = match drawn {
                    Some(pixels) => fit(pixels),
                    None if sticker.is_some() => Vec2::splat(STICKER_SIDE),
                    None => frame_size(media, None, max_width, max_height),
                };
                // Still decoding, it opens in the viewer all the same: the
                // file is here, and the viewer reads it at its own size.
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    actions.push(match sticker {
                        Some(_) => Action::PreviewSticker(path.clone()),
                        None => match crate::image_preview::open_target(path, true) {
                            crate::image_preview::OpenTarget::Preview => Action::PreviewImage {
                                path: path.clone(),
                                chat: view.chat.id.clone(),
                                message: message.id.clone(),
                                card: None,
                            },
                            crate::image_preview::OpenTarget::External => {
                                Action::OpenFile(path.clone())
                            }
                        },
                    });
                }
                if placeholder.is_some() {
                    // The cross-fade starts from the thumbnail once ready.
                    ui.ctx().animate_bool_with_time(sharpen_id, false, 0.0);
                    ui.ctx().data_mut(|data| data.insert_temp(sharpen_id, true));
                }
                if ui.is_rect_visible(rect) {
                    match &placeholder {
                        Some(uri) => egui::Image::new(uri.clone())
                            .fit_to_exact_size(size)
                            .corner_radius(radius)
                            .paint_at(ui, rect),
                        None => {
                            ui.painter().rect_filled(rect, radius, palette.surface);
                            theme::paint_spinner(ui, rect, 22.0, palette.accent);
                        }
                    }
                    paint_download_veil(ui, rect, radius, veil);
                }
                rect
            }
            Err(_) => {
                let size = if sticker.is_some() {
                    Vec2::splat(STICKER_SIDE)
                } else {
                    frame_size(media, None, max_width, max_height)
                };
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                if ui.is_rect_visible(rect) {
                    ui.painter().rect_filled(rect, radius, palette.surface);
                    theme::paint_icon(ui, Icon::CircleAlert, rect, 24.0, palette.danger);
                    ui.painter().text(
                        rect.center() + vec2(0.0, 24.0),
                        Align2::CENTER_CENTER,
                        "Could not display this picture. Click to open it.",
                        theme::regular(theme::TEXT_CAPTION),
                        palette.secondary,
                    );
                }
                if response.clicked() {
                    actions.push(Action::OpenFile(path.clone()));
                }
                rect
            }
        };
    }
    let size = frame_size(media, None, max_width, max_height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let thumbnail = message
            .thumbnail
            .as_deref()
            .filter(|_| sticker.is_none())
            .map(|bytes| thumbnail_uri(ui.ctx(), &message.chat, &message.id, bytes));
        match thumbnail {
            Some(uri) => {
                egui::Image::new(uri)
                    .fit_to_exact_size(size)
                    .corner_radius(radius)
                    .paint_at(ui, rect);
                ui.painter()
                    .rect_filled(rect, radius, Color32::from_black_alpha(60));
            }
            None => {
                ui.painter().rect_filled(rect, radius, palette.surface);
            }
        }
        let disc = Rect::from_center_size(rect.center(), Vec2::splat(44.0));
        match &media.state {
            MediaState::Downloading => {
                // Lifted, once the picture is here, by `paint_download_veil`.
                if sticker.is_none() {
                    theme::animate(ui.ctx(), download_veil_id(message), true, 0.0);
                }
                ui.painter()
                    .circle_filled(disc.center(), 22.0, Color32::from_black_alpha(120));
                theme::paint_spinner(ui, disc, 22.0, Color32::WHITE);
            }
            MediaState::Failed(_) => {
                ui.painter()
                    .circle_filled(disc.center(), 22.0, Color32::from_black_alpha(120));
                theme::paint_icon(ui, Icon::CircleAlert, disc, 22.0, palette.danger);
                ui.painter().text(
                    rect.center() + vec2(0.0, 34.0),
                    Align2::CENTER_CENTER,
                    "Download failed. Click to retry.",
                    theme::regular(theme::TEXT_CAPTION),
                    Color32::WHITE,
                );
            }
            MediaState::Idle => {
                ui.painter()
                    .circle_filled(disc.center(), 22.0, Color32::from_black_alpha(120));
                theme::paint_icon(
                    ui,
                    if sticker.is_some() {
                        Icon::Sticker
                    } else {
                        Icon::Download
                    },
                    disc,
                    22.0,
                    Color32::WHITE,
                );
                if sticker.is_none() {
                    ui.painter().text(
                        rect.center() + vec2(0.0, 34.0),
                        Align2::CENTER_CENTER,
                        crate::util::bytes(media.size),
                        theme::regular(theme::TEXT_CAPTION),
                        Color32::WHITE,
                    );
                }
            }
        }
    }
    let wants = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
        && !matches!(media.state, MediaState::Downloading);
    let auto = ui.is_rect_visible(rect)
        && matches!(media.state, MediaState::Idle)
        && auto_download_allowed(media, sticker.is_some(), view.auto_download);
    if wants || auto {
        actions.push(Action::Download {
            manual: wants,
            card: None,
            chat: view.chat.id.clone(),
            message: message.id.clone(),
        });
    }
    rect
}

/// Draws a motion photo's badge in the corner of its picture, and its clip
/// over the picture while it plays, muted and looping.
fn motion_clip(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    motion: &crate::model::Motion,
    picture: Rect,
    actions: &mut Vec<Action>,
) {
    if !ui.is_rect_visible(picture) {
        return;
    }
    let playing = view.motion_playing == Some(message.id.as_str());
    let toggle = || Action::ToggleMotion {
        chat: view.chat.id.clone(),
        message: message.id.clone(),
    };
    let badge = Rect::from_min_size(picture.min + vec2(6.0, 6.0), Vec2::splat(28.0));
    let response = ui
        .interact(
            badge,
            bubble_id(&view.chat.id, &message.id).with("motion"),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        actions.push(toggle());
    }
    let frame = motion
        .path
        .as_ref()
        .filter(|_| playing)
        .map(|path| (path, animation::frame(ui, path, picture, view.animate)));
    let icon = match (&frame, &motion.state) {
        (Some((_, animation::Frame::Ready(texture))), _) => {
            ui.painter().rect_filled(picture, 6.0, Color32::BLACK);
            paint_texture(
                ui,
                fit_within(texture.size_vec2(), picture),
                texture.id(),
                Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                6.0,
            );
            Some(Icon::Pause)
        }
        (Some((path, animation::Frame::Unavailable)), _) => {
            // No decoder here plays it: the system player gets the clip.
            actions.push(toggle());
            actions.push(Action::OpenFile((*path).clone()));
            Some(Icon::Play)
        }
        (Some((_, animation::Frame::Pending)), _) => None,
        (None, MediaState::Downloading) if playing => None,
        (None, MediaState::Failed(_)) => Some(Icon::CircleAlert),
        (None, _) => Some(Icon::Play),
    };
    ui.painter()
        .circle_filled(badge.center(), 14.0, Color32::from_black_alpha(140));
    match icon {
        Some(icon) => theme::paint_icon(ui, icon, badge, 14.0, Color32::WHITE),
        None => theme::paint_spinner(ui, badge, 16.0, Color32::WHITE),
    }
    if let MediaState::Failed(error) = &motion.state {
        response.on_hover_text(error);
    }
}

/// Draws a sound sticker's speaker badge in the sticker's corner: muted at
/// rest, as sound stickers are until clicked, a spinner while the sound
/// downloads or decodes, and lit in the accent with a ring of its progress
/// while it plays. A click plays the sound, or stops it.
fn sticker_sound_badge(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    sound: &Media,
    sticker: Rect,
    actions: &mut Vec<Action>,
) {
    use crate::audio::State;
    if !ui.is_rect_visible(sticker) {
        return;
    }
    let ctx = ui.ctx().clone();
    let id = bubble_id(&view.chat.id, &message.id).with("sticker-sound");
    let status = view
        .player
        .status(&crate::model::sticker_sound_key(&message.id));
    let loading = matches!(sound.state, MediaState::Downloading) || status.state == State::Loading;
    let playing = status.state == State::Playing;
    let failed = match &sound.state {
        MediaState::Failed(error) => Some(error.as_str()),
        _ => None,
    };
    const SIDE: f32 = 26.0;
    // Tucked into the corner, a little past the art, so it covers as
    // little of the sticker as it can.
    let center = pos2(
        sticker.right() - SIDE / 2.0 + 2.0,
        sticker.bottom() - SIDE / 2.0 + 2.0,
    );
    let hit = Rect::from_center_size(center, Vec2::splat(SIDE));
    let response = ui
        .interact(hit, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    // It grows into place the first time it shows, eases its hover, and
    // cross-fades into the accent while the sound is on its way or playing.
    let shown = theme::appear(&ctx, id.with("shown"), theme::MOTION_PANEL);
    let hover = theme::animate(
        &ctx,
        id.with("hover"),
        response.hovered(),
        theme::MOTION_QUICK,
    );
    let lit = theme::animate(
        &ctx,
        id.with("lit"),
        playing || loading,
        theme::MOTION_QUICK,
    );
    let radius = SIDE / 2.0 * (0.8 + 0.2 * shown) * (1.0 + 0.08 * hover);
    let rest = Color32::from_black_alpha((150.0 + 40.0 * hover) as u8);
    let fill = rest
        .lerp_to_gamma(view.palette.accent_fill, lit)
        .gamma_multiply(shown);
    let painter = ui.painter();
    // A hairline keeps the dark disc apart from a dark chat background.
    painter.circle(
        center,
        radius,
        fill,
        egui::Stroke::new(1.0, Color32::from_white_alpha(60).gamma_multiply(shown)),
    );
    let ink = Color32::WHITE
        .lerp_to_gamma(view.palette.on_accent, lit)
        .gamma_multiply(shown);
    let glyph = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
    if loading {
        theme::paint_spinner(ui, glyph, 14.0, ink);
    } else if failed.is_some() {
        theme::paint_icon(ui, Icon::CircleAlert, glyph, 14.0, ink);
    } else {
        theme::paint_icon(
            ui,
            if playing {
                Icon::Volume2
            } else {
                Icon::VolumeX
            },
            glyph,
            14.0,
            ink,
        );
    }
    // How far the sound has played, around the badge.
    if playing && !status.total.is_zero() {
        let done = (status.position.as_secs_f32() / status.total.as_secs_f32()).clamp(0.0, 1.0);
        let ring = radius + 2.5;
        let steps = (48.0 * done).ceil().max(2.0) as usize;
        let points: Vec<egui::Pos2> = (0..=steps)
            .map(|step| {
                let angle = -std::f32::consts::FRAC_PI_2
                    + std::f32::consts::TAU * done * step as f32 / steps as f32;
                center + vec2(angle.cos(), angle.sin()) * ring
            })
            .collect();
        ui.painter().add(egui::Shape::line(
            points,
            egui::Stroke::new(2.0, view.palette.accent_fill.gamma_multiply(lit)),
        ));
    }
    let tooltip = match failed {
        Some(error) => std::borrow::Cow::Owned(error.to_owned()),
        None if playing || loading => crate::i18n::gettext(view.locale, "Stop sound"),
        None => crate::i18n::gettext(view.locale, "Play sound"),
    };
    if response.on_hover_text(tooltip.as_ref()).clicked() {
        actions.push(Action::ToggleStickerSound {
            chat: view.chat.id.clone(),
            message: message.id.clone(),
        });
    }
}

/// Stickers always download when visible, while other media follows the setting.
/// Every automatic download still respects the shared size limit.
fn auto_download_allowed(media: &Media, sticker: bool, auto_download: bool) -> bool {
    media.is_within_download_limit() && (sticker || auto_download)
}

/// Draws a video. GIFs play in place; other videos play in the bubble once
/// clicked, downloading first when needed, with controls along the bottom.
#[allow(clippy::too_many_arguments)]
fn video(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    media: &Media,
    seconds: Option<u32>,
    gif: bool,
    width: f32,
    actions: &mut Vec<Action>,
) -> f32 {
    use crate::video::State;
    let palette = view.palette;
    let radius = picture_radius(&palette, message);
    // A video sent before ZapFast made thumbnails has none; its file is
    // here, so its first frame stands in. Without either, it is a file card.
    let thumbnail = message.thumbnail.as_deref();
    if thumbnail.is_none() && media.path.is_none() {
        let title = if gif { "GIF" } else { "Video" };
        let mut detail = Vec::new();
        if let Some(seconds) = seconds {
            detail.push(crate::util::duration(seconds));
        }
        detail.push(crate::util::bytes(media.size));
        attachment(
            ui,
            view,
            message,
            media,
            Icon::Video,
            title,
            &detail.join(" · "),
            width,
            actions,
        );
        return width;
    }
    let size = clip_size(&palette, message, media, width);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    ui.ctx()
        .data_mut(|data| data.insert_temp(video_flight_id(&message.chat, &message.id), rect));
    let playing = match (&media.path, gif) {
        (Some(path), true) => Some(animation::frame(
            ui,
            path,
            rect,
            view.animate && response.hovered(),
        )),
        _ => None,
    };
    if let Some(animation::Frame::Ready(texture)) = &playing {
        if ui.is_rect_visible(rect) {
            ui.painter().image(
                texture.id(),
                rect,
                Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
            && let Some(path) = &media.path
        {
            actions.push(Action::OpenFile(path.clone()));
        }
        return size.x;
    }
    let status = media
        .path
        .as_ref()
        .filter(|_| !gif)
        .and_then(|_| view.video.status(&message.id));
    if ui.is_rect_visible(rect) {
        if status.is_some() {
            view.video.saw(&message.id);
        }
        match status.as_ref().and_then(|status| status.frame.as_ref()) {
            Some(frame) => {
                ui.painter().rect_filled(rect, radius, Color32::BLACK);
                paint_texture(
                    ui,
                    fit_within(frame.size_vec2(), rect),
                    frame.id(),
                    Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                    radius,
                );
            }
            None => match (thumbnail, &media.path) {
                (Some(thumbnail), _) => {
                    // Registering the poster decodes it, so it waits for the row to show.
                    let uri = thumbnail_uri(ui.ctx(), &message.chat, &message.id, thumbnail);
                    egui::Image::new(uri)
                        .fit_to_exact_size(size)
                        .corner_radius(radius)
                        .paint_at(ui, rect);
                }
                (None, Some(path)) => {
                    ui.painter().rect_filled(rect, radius, Color32::BLACK);
                    if let animation::Frame::Ready(texture) =
                        animation::frame(ui, path, rect, false)
                    {
                        paint_texture(
                            ui,
                            fit_within(texture.size_vec2(), rect),
                            texture.id(),
                            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                            radius,
                        );
                    }
                }
                (None, None) => {}
            },
        }
        let state = status.as_ref().map(|status| status.state);
        if state != Some(State::Playing) {
            ui.painter()
                .rect_filled(rect, radius, Color32::from_black_alpha(40));
            let disc = Rect::from_center_size(rect.center(), Vec2::splat(48.0));
            ui.painter()
                .circle_filled(disc.center(), 24.0, Color32::from_black_alpha(140));
            match (&media.path, &media.state) {
                (Some(_), _)
                    if state == Some(State::Loading)
                        || matches!(playing, Some(animation::Frame::Pending)) =>
                {
                    theme::paint_spinner(ui, disc, 24.0, Color32::WHITE)
                }
                (Some(_), _) if gif => {
                    theme::paint_icon(ui, Icon::ExternalLink, disc, 22.0, Color32::WHITE)
                }
                (None, MediaState::Downloading) => {
                    theme::paint_spinner(ui, disc, 24.0, Color32::WHITE)
                }
                (None, MediaState::Failed(_)) => {
                    theme::paint_icon(ui, Icon::CircleAlert, disc, 22.0, palette.danger)
                }
                (Some(_), _) | (None, MediaState::Idle) => {
                    theme::paint_icon(ui, Icon::Play, disc, 22.0, Color32::WHITE)
                }
            }
        }
        match (&status, &media.path) {
            (Some(status), Some(path)) => {
                // Controls show while paused and while the pointer is over
                // the video, as in other players.
                if status.state == State::Paused
                    || (status.state == State::Playing && ui.rect_contains_pointer(rect))
                {
                    video_controls(
                        ui,
                        &VideoControls {
                            player: view.video,
                            locale: view.locale,
                            accent: view.palette.accent,
                            expanded: false,
                        },
                        &message.id,
                        path,
                        rect,
                        status,
                        actions,
                    );
                }
            }
            _ => {
                let mut label = Vec::new();
                if gif {
                    label.push("GIF".to_owned());
                }
                if let Some(seconds) = seconds {
                    label.push(crate::util::duration(seconds));
                }
                if media.path.is_none() {
                    label.push(crate::util::bytes(media.size));
                }
                if !label.is_empty() {
                    let galley = ui.painter().layout_no_wrap(
                        label.join(" · "),
                        theme::medium(theme::TEXT_CAPTION),
                        Color32::WHITE,
                    );
                    let chip = Rect::from_min_size(
                        pos2(rect.left() + 8.0, rect.bottom() - galley.size().y - 14.0),
                        galley.size() + vec2(12.0, 6.0),
                    );
                    ui.painter().rect_filled(
                        chip,
                        chip.height() / 2.0,
                        Color32::from_black_alpha(140),
                    );
                    ui.painter()
                        .galley(chip.min + vec2(6.0, 3.0), galley, Color32::WHITE);
                }
            }
        }
    }
    let auto = ui.is_rect_visible(rect)
        && media.path.is_none()
        && matches!(media.state, MediaState::Idle)
        && view.auto_download
        && media.is_within_download_limit();
    if auto {
        actions.push(Action::Download {
            manual: false,
            card: None,
            chat: view.chat.id.clone(),
            message: message.id.clone(),
        });
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        video_clicked(view, message, media, gif, auto, actions);
    }
    // The two clicks of a double-click play and pause between them; the
    // video then opens over the window as it was.
    if response.double_clicked()
        && !gif
        && let Some(path) = &media.path
    {
        actions.push(Action::ExpandVideo {
            message: message.id.clone(),
            path: path.clone(),
        });
    }
    size.x
}

/// What a click on a video does: a downloaded video plays or pauses, a GIF
/// that cannot play here opens in the system viewer, and a video still on
/// WhatsApp's servers downloads and then plays. The full-window viewer is a
/// separate way in, from the message's own menu, so a clip keeps playing in
/// its bubble here. `downloading` is set when this frame already asked for the
/// download.
fn video_clicked(
    view: &View<'_>,
    message: &Message,
    media: &Media,
    gif: bool,
    downloading: bool,
    actions: &mut Vec<Action>,
) {
    match &media.path {
        Some(path) if gif => actions.push(Action::OpenFile(path.clone())),
        Some(path) => actions.push(Action::PlayVideo {
            message: message.id.clone(),
            path: path.clone(),
        }),
        None => {
            if !downloading && !matches!(media.state, MediaState::Downloading) {
                actions.push(Action::Download {
                    manual: true,
                    card: None,
                    chat: view.chat.id.clone(),
                    message: message.id.clone(),
                });
            }
            if !gif {
                actions.push(Action::PlayVideoWhenDownloaded(message.id.clone()));
            }
        }
    }
}

/// What the video controls need besides the video: the bubble and the view
/// covering the window share them.
pub(crate) struct VideoControls<'a> {
    pub player: &'a crate::video::Player,
    pub locale: crate::i18n::Locale,
    pub accent: Color32,
    /// Whether the video covers the window; its button then puts it back.
    pub expanded: bool,
}

/// Play/pause, the time, a seek bar, a sound switch, and the switch between
/// the message and the whole window, along the bottom of a playing video.
pub(crate) fn video_controls(
    ui: &mut egui::Ui,
    controls: &VideoControls<'_>,
    message: &str,
    path: &Path,
    rect: Rect,
    status: &crate::video::Status,
    actions: &mut Vec<Action>,
) {
    let bar = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 32.0), rect.max);
    ui.painter().rect_filled(
        bar,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 6,
            se: 6,
        },
        Color32::from_black_alpha(150),
    );
    let id = ui.id().with(("video-controls", message));
    let toggle = Rect::from_center_size(pos2(bar.left() + 18.0, bar.center().y), Vec2::splat(26.0));
    let playing = status.state == crate::video::State::Playing;
    theme::paint_icon(
        ui,
        if playing { Icon::Pause } else { Icon::Play },
        toggle,
        16.0,
        Color32::WHITE,
    );
    let tooltip = if playing {
        crate::i18n::gettext(controls.locale, "Pause")
    } else {
        crate::i18n::gettext(controls.locale, "Play")
    };
    if ui
        .interact(toggle, id.with("toggle"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip.as_ref())
        .clicked()
    {
        actions.push(Action::PlayVideo {
            message: message.to_owned(),
            path: path.to_owned(),
        });
    }
    let window =
        Rect::from_center_size(pos2(bar.right() - 18.0, bar.center().y), Vec2::splat(26.0));
    theme::paint_icon(
        ui,
        if controls.expanded {
            Icon::Minimize
        } else {
            Icon::Maximize
        },
        window,
        16.0,
        Color32::WHITE,
    );
    let tooltip = if controls.expanded {
        crate::i18n::gettext(controls.locale, "Back to the message (Esc)")
    } else {
        crate::i18n::gettext(controls.locale, "Fill the window")
    };
    if ui
        .interact(window, id.with("window"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip.as_ref())
        .clicked()
    {
        actions.push(if controls.expanded {
            Action::CloseImagePreview
        } else {
            Action::ExpandVideo {
                message: message.to_owned(),
                path: path.to_owned(),
            }
        });
    }
    let sound = Rect::from_center_size(
        pos2(window.left() - 15.0, bar.center().y),
        Vec2::splat(26.0),
    );
    let muted = controls.player.muted();
    theme::paint_icon(
        ui,
        if muted { Icon::VolumeX } else { Icon::Volume2 },
        sound,
        16.0,
        Color32::WHITE,
    );
    let tooltip = if muted {
        crate::i18n::gettext(controls.locale, "Unmute")
    } else {
        crate::i18n::gettext(controls.locale, "Mute")
    };
    if ui
        .interact(sound, id.with("sound"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip.as_ref())
        .clicked()
    {
        actions.push(Action::ToggleVideoSound);
    }
    // The playback speed, cycled by a click as the voice message chip is.
    let speed_label = crate::audio::speed_label(controls.player.speed());
    let speed_galley = ui.painter().layout_no_wrap(
        speed_label,
        theme::tabular(fastframe_fonts::Weight::Medium, 11.5),
        Color32::WHITE,
    );
    let speed = Rect::from_center_size(
        pos2(
            sound.left() - 4.0 - (speed_galley.size().x + 10.0) / 2.0,
            bar.center().y,
        ),
        vec2(speed_galley.size().x + 10.0, 18.0),
    );
    ui.painter()
        .rect_filled(speed, 9.0, Color32::from_white_alpha(40));
    ui.painter().galley(
        speed.center() - speed_galley.size() / 2.0,
        speed_galley,
        Color32::WHITE,
    );
    if ui
        .interact(speed, id.with("speed"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        actions.push(Action::CycleVideoSpeed);
    }
    let time = format!(
        "{} / {}",
        crate::util::duration(status.position.as_secs() as u32),
        crate::util::duration(status.total.as_secs() as u32)
    );
    let galley = ui.painter().layout_no_wrap(
        time,
        theme::tabular(fastframe_fonts::Weight::Medium, 11.5),
        Color32::WHITE,
    );
    let text = pos2(toggle.right() + 4.0, bar.center().y - galley.size().y / 2.0);
    let track = Rect::from_min_max(
        pos2(text.x + galley.size().x + 10.0, bar.center().y - 8.0),
        pos2(speed.left() - 6.0, bar.center().y + 8.0),
    );
    ui.painter().galley(text, galley, Color32::WHITE);
    if track.width() < 12.0 {
        return;
    }
    let response = ui
        .interact(track, id.with("seek"), Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let pointed = response
        .interact_pointer_pos()
        .map(|pointer| ((pointer.x - track.left()) / track.width()).clamp(0.0, 1.0));
    // Seeking restarts the decoder, so a drag seeks once, where it ends.
    let fraction = match pointed {
        Some(fraction) if response.dragged() => fraction,
        _ => status.fraction(),
    };
    let line = Rect::from_center_size(track.center(), vec2(track.width(), 3.0));
    ui.painter()
        .rect_filled(line, 1.5, Color32::from_white_alpha(90));
    let played = pos2(line.left() + fraction * line.width(), line.center().y);
    ui.painter().rect_filled(
        Rect::from_min_max(line.min, pos2(played.x, line.bottom())),
        1.5,
        controls.accent,
    );
    ui.painter().circle_filled(played, 5.0, controls.accent);
    if (response.clicked() || response.drag_stopped())
        && let Some(fraction) = pointed
    {
        actions.push(Action::SeekVideo {
            message: message.to_owned(),
            fraction,
        });
    }
}

/// Side of a round video message.
const NOTE_SIDE: f32 = 220.0;

/// Draws a round video message (PTV) as a circle that plays in place when
/// clicked, with a ring for the progress. Returns its width.
fn video_note(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    media: &Media,
    seconds: Option<u32>,
    actions: &mut Vec<Action>,
) -> f32 {
    use crate::video::State;
    let palette = view.palette;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(NOTE_SIDE), Sense::click());
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            video_flight_id(&message.chat, &message.id),
            rect.shrink(5.0),
        );
        data.insert_temp(
            crate::ui::image_preview::video_note_id(&message.chat, &message.id),
            true,
        );
    });
    let status = media
        .path
        .as_ref()
        .and_then(|_| view.video.status(&message.id));
    if ui.is_rect_visible(rect) {
        if status.is_some() {
            view.video.saw(&message.id);
        }
        let center = rect.center();
        // Leave room around the picture for the progress ring.
        let picture = rect.shrink(5.0);
        let frame = status
            .as_ref()
            .and_then(|status| status.frame.as_ref())
            .map(|frame| (frame.id(), frame.size_vec2()));
        let poster = || {
            let bytes = message.thumbnail.as_deref()?;
            let uri = thumbnail_uri(ui.ctx(), &message.chat, &message.id, bytes);
            match egui::Image::new(uri).load_for_size(ui.ctx(), picture.size()) {
                Ok(egui::load::TexturePoll::Ready { texture }) => Some((texture.id, texture.size)),
                _ => None,
            }
        };
        match frame.or_else(poster) {
            Some((texture, size)) => paint_texture(
                ui,
                picture,
                texture,
                crate::video::square_uv(size.x, size.y),
                picture.width() / 2.0,
            ),
            None => {
                ui.painter()
                    .circle_filled(center, picture.width() / 2.0, palette.surface);
            }
        }
        let state = status.as_ref().map(|status| status.state);
        let ring = NOTE_SIDE / 2.0 - 2.0;
        if let Some(status) = &status {
            ui.painter().circle_stroke(
                center,
                ring,
                Stroke::new(3.0, palette.secondary.gamma_multiply(0.35)),
            );
            ui.painter().add(egui::Shape::line(
                crate::video::arc(center, ring, status.fraction()),
                Stroke::new(3.0, palette.accent),
            ));
        }
        let hovered = ui.rect_contains_pointer(rect);
        let disc = Rect::from_center_size(center, Vec2::splat(48.0));
        let waiting = matches!(
            (&media.path, &media.state, state),
            (Some(_), _, Some(State::Loading)) | (None, MediaState::Downloading, _)
        );
        let icon = match (&media.path, &media.state, state) {
            _ if waiting => None,
            // Only a pause sign under the pointer covers a playing video.
            (Some(_), _, Some(State::Playing)) => hovered.then_some(Icon::Pause),
            (None, MediaState::Failed(_), _) => Some(Icon::CircleAlert),
            _ => Some(Icon::Play),
        };
        if state != Some(State::Playing) {
            ui.painter().circle_filled(
                center,
                picture.width() / 2.0,
                Color32::from_black_alpha(40),
            );
        }
        if waiting || icon.is_some() {
            ui.painter()
                .circle_filled(center, 24.0, Color32::from_black_alpha(140));
        }
        if waiting {
            theme::paint_spinner(ui, disc, 24.0, Color32::WHITE);
        } else if let Some(icon) = icon {
            let color = if icon == Icon::CircleAlert {
                palette.danger
            } else {
                Color32::WHITE
            };
            theme::paint_icon(ui, icon, disc, 22.0, color);
        }
        // The time while it plays, otherwise its length.
        let label = match &status {
            Some(status) => Some(crate::util::duration(status.position.as_secs() as u32)),
            None => seconds
                .map(crate::util::duration)
                .or_else(|| media.path.is_none().then(|| crate::util::bytes(media.size))),
        };
        if let Some(label) = label {
            let galley = ui.painter().layout_no_wrap(
                label,
                theme::tabular(fastframe_fonts::Weight::Medium, 11.5),
                Color32::WHITE,
            );
            let chip = Rect::from_center_size(
                pos2(center.x, picture.bottom() - galley.size().y / 2.0 - 16.0),
                galley.size() + vec2(12.0, 6.0),
            );
            ui.painter()
                .rect_filled(chip, chip.height() / 2.0, Color32::from_black_alpha(140));
            ui.painter()
                .galley(chip.min + vec2(6.0, 3.0), galley, Color32::WHITE);
        }
    }
    let auto = ui.is_rect_visible(rect)
        && media.path.is_none()
        && matches!(media.state, MediaState::Idle)
        && view.auto_download
        && media.is_within_download_limit();
    if auto {
        actions.push(Action::Download {
            manual: false,
            card: None,
            chat: view.chat.id.clone(),
            message: message.id.clone(),
        });
    }
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        video_clicked(view, message, media, false, auto, actions);
    }
    NOTE_SIDE
}

/// Paints a texture into `rect` with rounded corners; a radius of half the
/// side makes a circle.
fn paint_texture(ui: &egui::Ui, rect: Rect, texture: egui::TextureId, uv: Rect, radius: f32) {
    ui.painter().add(
        egui::epaint::RectShape::filled(
            rect,
            CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8),
            Color32::WHITE,
        )
        .with_texture(texture, uv),
    );
}

/// The largest rect with the proportions of `size` centred in `rect`.
fn fit_within(size: Vec2, rect: Rect) -> Rect {
    if size.x <= 0.0 || size.y <= 0.0 {
        return rect;
    }
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    Rect::from_center_size(rect.center(), size * scale)
}

#[allow(clippy::too_many_arguments)]
fn attachment(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    media: &Media,
    icon: Icon,
    title: &str,
    detail: &str,
    width: f32,
    actions: &mut Vec<Action>,
) {
    let palette = view.palette;
    let document = matches!(message.content, Content::Document { .. });
    // Named or typed as a PDF: the card shows it reads here.
    let pdf = document
        && (media.mime.eq_ignore_ascii_case("application/pdf")
            || title.to_ascii_lowercase().ends_with(".pdf"));
    let (_, inset) = attachment_insets(&palette);
    let text_left = ATTACHMENT_DISC + ATTACHMENT_GAP;
    let text_width =
        (width - inset.x * 2.0 - text_left - ATTACHMENT_GAP - ATTACHMENT_ACTION).max(0.0);
    let name = widgets::line(
        ui,
        title,
        theme::medium(theme::TEXT_BODY),
        palette.text,
        text_width,
        2,
    );
    let detail = match &media.state {
        MediaState::Failed(error) => format!("{error}. Click to retry."),
        _ => detail.to_owned(),
    };
    let detail = widgets::line(
        ui,
        &detail,
        theme::regular(theme::TEXT_CAPTION),
        palette.secondary,
        text_width,
        1,
    );
    let lines = name.size().y + ATTACHMENT_LINE_GAP + detail.size().y;
    // A PDF shows the top of its first page above the card: rendered here
    // once downloaded, the picture WhatsApp sent with it until then.
    let radius = attachment_radius(&palette);
    let preview = pdf
        .then(|| document_preview(ui, message, media, width, radius))
        .flatten();
    // The card is as tall as its icon or its two lines, whichever is more,
    // with the same room above and below.
    let (rect, _) = ui.allocate_exact_size(
        vec2(width, lines.max(ATTACHMENT_ROW) + inset.y * 2.0),
        Sense::hover(),
    );
    let corners = if preview.is_some() {
        let r = radius.round().clamp(0.0, 255.0) as u8;
        egui::CornerRadius {
            nw: 0,
            ne: 0,
            sw: r,
            se: r,
        }
    } else {
        egui::CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8)
    };
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, corners, palette.window.gamma_multiply(0.35));
        let content = rect.shrink2(inset);
        let disc = pos2(content.left() + ATTACHMENT_DISC / 2.0, content.center().y);
        ui.painter().circle_filled(
            disc,
            ATTACHMENT_DISC / 2.0,
            palette.accent.gamma_multiply(0.25),
        );
        theme::paint_icon(
            ui,
            icon,
            Rect::from_center_size(disc, Vec2::splat(18.0)),
            18.0,
            palette.accent,
        );
        let top = content.center().y - lines / 2.0;
        name.paint(ui, pos2(content.left() + text_left, top), palette.text);
        detail.paint(
            ui,
            pos2(
                content.left() + text_left,
                top + name.size().y + ATTACHMENT_LINE_GAP,
            ),
            palette.secondary,
        );
        let action = Rect::from_center_size(
            pos2(
                content.right() - ATTACHMENT_ACTION / 2.0,
                content.center().y,
            ),
            Vec2::splat(ATTACHMENT_ACTION),
        );
        match (&media.path, &media.state) {
            // A PDF, Markdown or Office file reads in the app, anything else
            // opens elsewhere.
            (Some(_), _) => {
                let reads_here = pdf
                    || (document
                        && (crate::markdown::is_markdown(title, &media.mime)
                            || crate::office::kind_of(title, &media.mime).is_some()));
                let icon = if reads_here {
                    Icon::Eye
                } else {
                    Icon::ExternalLink
                };
                theme::paint_icon(ui, icon, action, 18.0, palette.secondary);
            }
            (None, MediaState::Downloading) => {
                theme::paint_spinner(ui, action, 18.0, palette.accent);
                ui.ctx().request_repaint();
            }
            (None, _) => {
                theme::paint_icon(ui, Icon::Download, action, 18.0, palette.secondary);
            }
        }
    }
    let auto = ui.is_rect_visible(rect)
        && media.path.is_none()
        && matches!(media.state, MediaState::Idle)
        && view.auto_download
        && media.is_within_download_limit();
    if auto {
        actions.push(Action::Download {
            manual: false,
            card: None,
            chat: view.chat.id.clone(),
            message: message.id.clone(),
        });
    }
    // The preview and the card are one thing to click, and to fly from.
    let rect = preview.map_or(rect, |preview| preview.union(rect));
    ui.ctx().data_mut(|data| {
        data.insert_temp(bubble_id(&view.chat.id, &message.id).with("card"), rect);
    });
    let response = ui
        .interact(
            rect,
            ui.id().with(("attachment", &message.id)),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() && !auto {
        match &media.path {
            // A document opens in the app when it is a PDF, which is
            // checked from the file itself when clicked.
            Some(path) if document => actions.push(Action::ViewDocument {
                path: path.clone(),
                title: title.to_owned(),
                mime: media.mime.clone(),
                chat: view.chat.id.clone(),
                message: message.id.clone(),
            }),
            Some(path) => actions.push(Action::OpenFile(path.clone())),
            None if !matches!(media.state, MediaState::Downloading) => {
                actions.push(Action::Download {
                    manual: true,
                    card: None,
                    chat: view.chat.id.clone(),
                    message: message.id.clone(),
                })
            }
            None => {}
        }
    }
}

/// Height of a PDF's first-page preview above its card, for a card `width`
/// wide: the top of the page, never taller than [`PREVIEW_HEIGHT`].
fn preview_height(width: f32) -> f32 {
    (width * 0.56).min(PREVIEW_HEIGHT)
}
const PREVIEW_HEIGHT: f32 = 168.0;

/// Draws the top of a PDF's first page, `width` wide, with the card's top
/// corners, and returns where. The page itself once the file is here (a
/// white sheet while it renders); before that the picture WhatsApp sent with
/// the message, when it sent one. Nothing when there is neither.
fn document_preview(
    ui: &mut egui::Ui,
    message: &Message,
    media: &Media,
    width: f32,
    radius: f32,
) -> Option<Rect> {
    let ppp = ui.ctx().pixels_per_point();
    // A width in steps of 64 pixels, so a resized window does not render
    // the page again for every point.
    let pixels = ((width * ppp / 64.0).ceil() * 64.0) as u32;
    let rendered = media
        .path
        .as_deref()
        .map(|path| crate::pdf::preview(ui.ctx(), path, pixels, preview_height(width) / width));
    let thumbnail = message
        .thumbnail
        .as_deref()
        .map(|bytes| thumbnail_uri(ui.ctx(), &message.chat, &message.id, bytes));
    if matches!(rendered, Some(crate::pdf::Preview::Failed) | None) && thumbnail.is_none() {
        return None;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(width, preview_height(width)), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return Some(rect);
    }
    let r = radius.round().clamp(0.0, 255.0) as u8;
    let corners = egui::CornerRadius {
        nw: r,
        ne: r,
        sw: 0,
        se: 0,
    };
    ui.painter().rect_filled(rect, corners, Color32::WHITE);
    // The top of the page: as much of its height as the preview's shape
    // shows at the page's width.
    let top = |size: Vec2| {
        let shown = (rect.height() / rect.width() * size.x / size.y.max(1.0)).min(1.0);
        Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, shown))
    };
    match (rendered, thumbnail) {
        (Some(crate::pdf::Preview::Ready(texture)), _) => {
            egui::Image::from_texture((texture.id(), rect.size()))
                .uv(top(texture.size_vec2()))
                .corner_radius(corners)
                .paint_at(ui, rect);
        }
        (_, Some(uri)) => {
            let image = egui::Image::new(uri);
            if let Ok(egui::load::TexturePoll::Ready { texture }) =
                image.load_for_size(ui.ctx(), rect.size())
            {
                image
                    .uv(top(texture.size))
                    .corner_radius(corners)
                    .paint_at(ui, rect);
            }
        }
        _ => {}
    }
    Some(rect)
}

/// The space above a conversation's messages that keeps a short one at the
/// bottom of the view: what `natural`, the height the messages took last
/// frame, leaves of the viewport. Unmeasured, there is none.
fn bottom_filler(viewport: f32, natural: Option<f32>, spacing: f32) -> f32 {
    natural.map_or(0.0, |natural| (viewport - natural - spacing).max(0.0))
}

/// Pitch of a voice message's waveform bars and the least height of one, in
/// points: a silent clip still shows a row of short bars.
const VOICE_BAR_PITCH: f32 = 4.0;
const VOICE_BAR_MIN: f32 = 4.0;
/// Radius of the voice message's seek knob.
const VOICE_KNOB: f32 = 6.0;

/// Where along a bar `width` wide from `left` a pointer at `x` seeks to, from
/// 0 at the start to 1 at the end.
fn seek_fraction(x: f32, left: f32, width: f32) -> f32 {
    if width > 0.0 {
        ((x - left) / width).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The voice player's play or pause: a bare filled glyph in a soft grey that
/// darkens under the pointer, in a `size` square click target.
fn voice_play_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    size: f32,
    playing: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    theme::reveal_focus(&response);
    theme::focus_outline(ui, response.id, rect, size / 2.0);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tooltip)
    });
    if ui.is_rect_visible(rect) {
        let colour = if response.hovered() {
            palette.text
        } else {
            palette.text.gamma_multiply(0.65)
        };
        let middle = rect.center();
        if playing {
            for side in [-1.0, 1.0] {
                ui.painter().rect_filled(
                    Rect::from_center_size(pos2(middle.x + side * 4.5, middle.y), vec2(5.0, 17.0)),
                    1.5,
                    colour,
                );
            }
        } else {
            // Nudged right: a triangle's weight sits left of its box.
            let tip = pos2(middle.x + 9.0, middle.y);
            let top = pos2(middle.x - 7.0, middle.y - 9.0);
            let bottom = pos2(middle.x - 7.0, middle.y + 9.0);
            ui.painter().add(egui::Shape::convex_polygon(
                vec![top, tip, bottom],
                colour,
                Stroke::NONE,
            ));
        }
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

/// Draws the in-chat player with a waveform for voice notes or a track and music badge
/// for audio files. Playback, seeking and speed controls remain shared between both types.
#[allow(clippy::too_many_arguments)]
fn voice_player(
    ui: &mut egui::Ui,
    view: &View<'_>,
    message: &Message,
    media: &Media,
    seconds: Option<u32>,
    waveform: &[u8],
    width: f32,
    reserve: f32,
    actions: &mut Vec<Action>,
) -> Option<Rect> {
    use crate::audio::State;
    let palette = view.palette;
    let status = view.player.status(&message.id);
    let button = 36.0;
    let bar_height = 30.0;
    let chip = 44.0;
    let voice_note = matches!(
        message.content,
        Content::Audio {
            voice_note: true,
            ..
        }
    );
    // The chip appears with the playable clip; the waveform takes its space
    // back while the audio is still downloading.
    let shows_chip = media.path.is_some();
    let wave_width = (width
        - button
        - 10.0
        - if shows_chip { chip + 10.0 } else { 0.0 }
        - if voice_note { 0.0 } else { button + 10.0 })
    .max(0.0);
    let bars: Vec<u8> = if !waveform.is_empty() {
        waveform.to_vec()
    } else if let Some(bars) = view.player.bars(&message.id) {
        bars.to_vec()
    } else {
        vec![12; crate::voice::BARS]
    };
    let fill = palette.accent.gamma_multiply(0.22);
    let hover = palette.accent.gamma_multiply(0.38);
    let waiting = |ui: &mut egui::Ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(button), Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), button / 2.0, fill);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.centered_and_justified(|ui| {
                theme::spinner(ui, 18.0, palette.accent);
            });
        });
    };
    // Force left-to-right layout at the player's width inside own bubbles.
    let mut duration = None;
    let row = ui.allocate_ui_with_layout(
        vec2(width.max(0.0), button),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            match (&media.path, &media.state) {
                (None, MediaState::Downloading) => waiting(ui),
                (None, _) => {
                    if theme::circle_button(
                        ui,
                        Icon::Download,
                        button,
                        fill,
                        hover,
                        palette.accent,
                        "Download",
                    )
                    .clicked()
                    {
                        actions.push(Action::Download {
                            manual: true,
                            card: None,
                            chat: view.chat.id.clone(),
                            message: message.id.clone(),
                        });
                    }
                }
                (Some(path), _) => match status.state {
                    State::Loading => waiting(ui),
                    State::Playing | State::Paused | State::Idle => {
                        let (icon, tooltip) = if status.state == State::Playing {
                            (Icon::Pause, "Pause")
                        } else {
                            (Icon::Play, "Play")
                        };
                        let played = if voice_note {
                            voice_play_button(
                                ui,
                                &palette,
                                button,
                                status.state == State::Playing,
                                tooltip,
                            )
                        } else {
                            theme::circle_button(
                                ui,
                                icon,
                                button,
                                fill,
                                hover,
                                palette.accent,
                                tooltip,
                            )
                        };
                        if played.clicked() {
                            actions.push(Action::PlayVoice {
                                message: message.id.clone(),
                                path: path.clone(),
                            });
                        }
                    }
                },
            }
            let mut wave_middle = None;
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let sense = if media.path.is_some() {
                    Sense::click_and_drag()
                } else {
                    Sense::click()
                };
                let (rect, response) = ui.allocate_exact_size(vec2(wave_width, bar_height), sense);
                wave_middle = Some(rect.center().y);
                let pitch = if voice_note { VOICE_BAR_PITCH } else { 3.0 };
                let count = (rect.width() / pitch).floor() as usize;
                let fraction = if status.total > Duration::ZERO {
                    status.position.as_secs_f32() / status.total.as_secs_f32()
                } else {
                    0.0
                };
                let id = bubble_id(&view.chat.id, &message.id);
                // A drag on the bar seeks once, where it ends; until then the
                // knob, the played bars and the time follow the pointer. The
                // bar takes the press before the strip around the bubble, so
                // the drag never sweeps or lifts the message.
                let drag_id = id.with("voice-drag");
                let pointed = response
                    .interact_pointer_pos()
                    .map(|pointer| seek_fraction(pointer.x, rect.left(), rect.width()));
                if media.path.is_some() && response.is_pointer_button_down_on() {
                    super::carry::release_press(ui.ctx(), &view.chat.id, &message.id);
                }
                if let Some(pointed) = pointed.filter(|_| response.dragged()) {
                    ui.ctx().data_mut(|data| data.insert_temp(drag_id, pointed));
                }
                let dragged = media
                    .path
                    .is_some()
                    .then(|| {
                        (response.dragged() || response.drag_stopped())
                            .then(|| ui.ctx().data(|data| data.get_temp::<f32>(drag_id)))
                            .flatten()
                    })
                    .flatten();
                let progress = dragged.unwrap_or(if status.state == State::Idle && voice_note {
                    0.0
                } else {
                    fraction
                });
                let played_until = rect.left() + progress * rect.width();
                let kind = if voice_note {
                    "voice-waveform"
                } else {
                    "audio-track"
                };
                ui.ctx().data_mut(|data| {
                    data.insert_temp(id.with(kind), rect);
                });
                if !voice_note {
                    let quiet = palette.secondary.gamma_multiply(0.7);
                    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 4.0));
                    ui.painter().rect_filled(track, 2.0, quiet);
                    if progress > 0.0 {
                        ui.painter().rect_filled(
                            Rect::from_min_max(track.min, pos2(played_until, track.bottom())),
                            2.0,
                            palette.accent,
                        );
                    }
                } else if count > 0 {
                    let quiet = palette.secondary.gamma_multiply(0.45);
                    let played = palette.text.gamma_multiply(0.85);
                    for index in 0..count {
                        let level = f32::from(bars[index * bars.len() / count]) / 100.0;
                        let height = (VOICE_BAR_MIN + level * (bar_height - VOICE_BAR_MIN))
                            .clamp(VOICE_BAR_MIN, bar_height);
                        let x = rect.left() + index as f32 * pitch + 1.0;
                        let colour = if x <= played_until { played } else { quiet };
                        ui.painter().rect_filled(
                            Rect::from_center_size(
                                egui::pos2(x, rect.center().y),
                                vec2(2.0, height),
                            ),
                            1.0,
                            colour,
                        );
                    }
                }
                if voice_note && rect.width() >= 2.0 * VOICE_KNOB {
                    // Always drawn, at the start while idle, over the bars.
                    let knob =
                        played_until.clamp(rect.left() + VOICE_KNOB, rect.right() - VOICE_KNOB);
                    ui.painter().circle_filled(
                        egui::pos2(knob, rect.center().y),
                        VOICE_KNOB,
                        palette.accent,
                    );
                } else if !voice_note
                    && matches!(status.state, State::Playing | State::Paused)
                    && rect.width() >= 10.0
                {
                    let knob = played_until.clamp(rect.left() + 5.0, rect.right() - 5.0);
                    ui.painter().circle_filled(
                        egui::pos2(knob, rect.center().y),
                        5.0,
                        palette.accent,
                    );
                }
                if let Some(path) = &media.path {
                    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if response.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    }
                    if (response.clicked() || response.drag_stopped())
                        && let Some(fraction) = dragged.or(pointed)
                    {
                        ui.ctx().data_mut(|data| data.remove::<f32>(drag_id));
                        actions.push(Action::SeekVoice {
                            message: message.id.clone(),
                            path: path.clone(),
                            fraction,
                        });
                    }
                }
                // Show playback position while active, otherwise total duration.
                let shown = match status.state {
                    _ if dragged.is_some() => {
                        let total = if status.total > Duration::ZERO {
                            status.total.as_secs_f32()
                        } else {
                            seconds.unwrap_or(0) as f32
                        };
                        crate::util::duration((progress * total) as u32)
                    }
                    State::Playing | State::Paused => {
                        crate::util::duration(status.position.as_secs() as u32)
                    }
                    _ => seconds
                        .or_else(|| {
                            (status.total > Duration::ZERO).then_some(status.total.as_secs() as u32)
                        })
                        .map(crate::util::duration)
                        .unwrap_or_else(|| crate::util::bytes(media.size)),
                };
                let (text, font) = match &media.state {
                    MediaState::Failed(error) => (
                        format!("{error}. Click to retry."),
                        theme::regular(theme::TEXT_CAPTION),
                    ),
                    _ => (
                        shown,
                        theme::tabular(fastframe_fonts::Weight::Regular, 11.5),
                    ),
                };
                duration = Some(theme::text(ui, text, font, palette.secondary).rect);
            });
            if !voice_note {
                let (slot, response) = ui.allocate_exact_size(Vec2::splat(button), Sense::hover());
                let at = Rect::from_center_size(
                    pos2(slot.center().x, wave_middle.unwrap_or(slot.center().y)),
                    Vec2::splat(button),
                );
                ui.painter().circle_filled(at.center(), button / 2.0, fill);
                theme::paint_icon(ui, Icon::Music, at, 20.0, palette.accent);
                let label = crate::i18n::gettext(view.locale, "Audio");
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Label, true, label.as_ref())
                });
                ui.ctx().data_mut(|data| {
                    data.insert_temp(bubble_id(&view.chat.id, &message.id).with("audio-file"), at);
                });
            }
            // Speed chip, cycling 1x, 1.5x, and 2x like the phone. The
            // message menu lists every speed, including 1.25x and 1.75x.
            if shows_chip {
                let speed = view.voice_speed;
                // The label follows the click at once, faded until this
                // clip actually plays at that speed.
                let preparing = view.player.preparing_speed(&message.id);
                // Reserve the chip's place in the row, then draw it level
                // with the middle of the waveform rather than the whole row.
                let size = vec2(chip, 20.0);
                let (slot, _) = ui.allocate_exact_size(size, Sense::hover());
                let at = Rect::from_center_size(
                    egui::pos2(slot.center().x, wave_middle.unwrap_or(slot.center().y)),
                    size,
                );
                let response = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
                        speed_pill(ui, view, size, speed, speed > 1.0, preparing, true)
                    })
                    .inner;
                ui.ctx().data_mut(|data| {
                    data.insert_temp(speed_chip_id(&view.chat.id, &message.id), response.rect);
                });
                if response.clicked() {
                    actions.push(speed_action(
                        view.chat,
                        crate::audio::next_cycled_speed(speed),
                    ));
                }
                response.on_hover_text(if preparing {
                    "Preparing playback speed"
                } else {
                    "Playback speed. Right-click for every speed."
                });
            }
        },
    );
    // A sound we send flies from its upload's player into this one, so it
    // lands on the player rather than on the whole bubble.
    if !voice_note {
        let card = bubble_id(&view.chat.id, &message.id).with("card");
        ui.ctx().data_mut(|data| {
            data.insert_temp(card, row.response.rect);
        });
    }
    let auto = media.path.is_none()
        && matches!(media.state, MediaState::Idle)
        && view.auto_download
        && media.is_within_download_limit();
    if auto {
        actions.push(Action::Download {
            manual: false,
            card: None,
            chat: view.chat.id.clone(),
            message: message.id.clone(),
        });
    }
    // The time and ticks share the duration's line, as on the phone. A long
    // error leaves them no room, so they keep a line of their own.
    let right = row.response.rect.right();
    duration
        .filter(|duration| duration.right() + 8.0 + reserve <= right)
        .map(|duration| {
            Rect::from_min_max(
                pos2(right - reserve, duration.center().y - 7.5),
                pos2(right, duration.center().y + 7.5),
            )
        })
}

/// Voice-recording controls and live waveform.
fn recording_strip(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let (elapsed, levels, listening) = match app.recording.as_ref() {
        Some(recorder) => (recorder.elapsed(), recorder.levels(), recorder.listening()),
        None => return,
    };
    // As tall as the one-line composer it replaces, so the field keeps its
    // height while recording.
    let line_height = ui
        .painter()
        .layout_no_wrap("x".to_owned(), theme::regular(BODY_SIZE), palette.text)
        .size()
        .y;
    let row_height = (line_height + COMPOSER_PADDING)
        .round()
        .max(COMPOSER_CONTROL);
    let button = row_height;
    let ctx = ui.ctx().clone();
    let (entry, loudness, slide) = recording_motion(&ctx, &levels);
    // As in WhatsApp: discard at the start, the light and the time, the
    // waveform across the rest, and send at the end. The row slides in from
    // the right as it appears; only its drawing moves, never its layout.
    let (row_rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width().max(0.0), row_height),
        Sense::hover(),
    );
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row_rect.translate(vec2(RECORDING_SLIDE * (1.0 - entry), 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row.set_opacity(entry);
    let ui = &mut row;
    {
        {
            ui.spacing_mut().item_spacing.x = 10.0;
            if theme::circle_button(
                ui,
                Icon::Trash,
                button,
                palette.surface,
                palette.surface_hover,
                palette.secondary,
                "Discard",
            )
            .clicked()
            {
                crate::haptics::tap(crate::haptics::Feel::Alignment);
                app.actions.push(Action::CancelRecording);
            }
            // The light breathes while recording; while the microphone wakes
            // it stays dim, and the time at zero.
            let (dot, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
            let light = if listening {
                let (scale, opacity) = recording_breath(ctx.input(|input| input.time) as f32);
                (palette.danger.gamma_multiply(opacity), 5.0 * scale)
            } else {
                (palette.secondary.gamma_multiply(0.5), 5.0)
            };
            ui.painter().circle_filled(dot.center(), light.1, light.0);
            theme::text(
                ui,
                crate::util::duration(elapsed.as_secs() as u32),
                theme::tabular(fastframe_fonts::Weight::Medium, 14.0),
                palette.text,
            );
            // Recent audio levels, newest on the right against send.
            let spacing = ui.spacing().item_spacing.x;
            let wave_width = (ui.available_width() - button - spacing).max(0.0);
            let (rect, _) = ui.allocate_exact_size(vec2(wave_width, 28.0), Sense::hover());
            ui.ctx()
                .data_mut(|data| data.insert_temp(recording_wave_id(), rect));
            let pitch = 3.0;
            let count = (rect.width() / pitch).floor() as usize;
            let shown = &levels[levels.len().saturating_sub(count)..];
            // The newest bar slides in from the right by the share of its
            // interval not yet elapsed, so bars glide rather than step.
            let wave = ui.painter().with_clip_rect(rect.expand2(vec2(0.0, 4.0)));
            for (index, level) in shown.iter().enumerate() {
                let height = 2.0_f32 + (level * 4.0).min(1.0) * 24.0;
                let x = rect.right() - (shown.len() - index) as f32 * pitch + 1.0 + slide * pitch;
                wave.rect_filled(
                    Rect::from_center_size(egui::pos2(x, rect.center().y), vec2(2.0, height)),
                    1.0,
                    palette.accent,
                );
            }
            // A soft circle behind send swells with the voice.
            let glow_center = egui::pos2(ui.cursor().min.x + button / 2.0, rect.center().y);
            ui.painter().circle_filled(
                glow_center,
                button / 2.0 * (1.0 + 0.35 * loudness),
                palette.accent.gamma_multiply(0.25),
            );
            if theme::circle_button(
                ui,
                Icon::Send,
                button,
                palette.accent_fill,
                palette.accent_hover,
                palette.on_accent,
                "Send",
            )
            .clicked()
            {
                crate::haptics::tap(crate::haptics::Feel::Alignment);
                app.actions.push(Action::SendRecording);
            }
        }
    }
    // The light and the level keep moving only while recording.
    ctx.request_repaint_after(std::time::Duration::from_millis(16));
}

/// Where the recorder's waveform was drawn, for layout tests.
pub(crate) fn recording_wave_id() -> egui::Id {
    egui::Id::new("recording-wave")
}

/// A selecting row's check box: an outline, ticked in the accent as `tick`
/// goes from 0 to 1. The tick's fill is drawn at `scale` of the box, for its
/// pop, and the whole box at `opacity`, as the selection comes and goes.
fn select_box(ui: &egui::Ui, palette: &Palette, rect: Rect, tick: f32, scale: f32, opacity: f32) {
    if opacity <= 0.0 {
        return;
    }
    let tick = tick.clamp(0.0, 1.0);
    // Under a fill on its way in or out; a full one covers it.
    if tick < 1.0 {
        ui.painter().rect_stroke(
            rect,
            4.0,
            Stroke::new(1.5, palette.secondary.gamma_multiply(opacity)),
            egui::StrokeKind::Inside,
        );
    }
    if tick > 0.0 {
        let alpha = tick * opacity;
        let scale = scale.max(0.0);
        let filled = Rect::from_center_size(rect.center(), rect.size() * scale);
        ui.painter()
            .rect_filled(filled, 4.0 * scale, palette.accent.gamma_multiply(alpha));
        theme::paint_icon(
            ui,
            Icon::Check,
            filled,
            14.0 * scale,
            palette.on_accent.gamma_multiply(alpha),
        );
    }
}

/// A pill-shaped button for the selection bar: filled accent for primary,
/// frosted glass (or solid surface when Blur is off) for secondary actions so
/// they stay legible over messages scrolling underneath.
fn frosted_pill_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    label: &str,
    primary: bool,
) -> Response {
    if primary {
        return theme::pill_button(ui, palette, label, true);
    }
    let font = theme::semibold(13.0);
    let color = palette.text;
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, color);
    let padding = Vec2::new(18.0, 8.0);
    let size = galley.size() + padding * 2.0;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    theme::reveal_focus(&response);
    let enabled = ui.is_enabled();
    let (base_fill, base_edge) = composer_surface(palette);
    theme::focus_outline_on_fill(ui, response.id, rect, rect.height() / 2.0, base_fill);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label)
    });
    if ui.is_rect_visible(rect) {
        let hovered = enabled && response.hovered();
        let radius = rect.height() / 2.0;
        if palette.vibrant() {
            ui.painter()
                .add(super::glass::sheet_rounded(rect, radius));
        }
        let fill = if hovered && !palette.vibrant() {
            palette.surface_hover
        } else {
            base_fill
        };
        let stroke = if hovered {
            Stroke::new(theme::OUTLINE_STROKE, palette.text.gamma_multiply(0.35))
        } else {
            base_edge
        };
        ui.painter()
            .rect(rect, radius, fill, stroke, egui::StrokeKind::Inside);
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, color);
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Replaces the composer while messages are selected.
fn selection_bar(app: &mut App, ui: &mut egui::Ui, chat: &str, selected: &[String]) {
    let palette = app.palette;
    let locale = app.locale;
    ui.horizontal(|ui| {
        let (fill, edge) = composer_surface(&palette);
        let glass = ui.painter().add(egui::Shape::Noop);
        let status_pill = Frame::new()
            .fill(fill)
            .stroke(edge)
            .corner_radius(CornerRadius::same(COMPOSER_RADIUS))
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if theme::icon_button(
                        ui,
                        Icon::X,
                        18.0,
                        palette.secondary,
                        palette.text,
                        &crate::i18n::gettext(locale, "Cancel selection"),
                    )
                    .clicked()
                        || ui.input(|input| input.key_pressed(Key::Escape))
                    {
                        app.actions.push(Action::CancelSelection);
                    }
                    let count = crate::i18n::ngettext(
                        locale,
                        "{count} selected",
                        "{count} selected",
                        selected.len() as u32,
                    )
                    .replace("{count}", &selected.len().to_string());
                    theme::text(ui, &count, theme::medium(theme::TEXT_BODY), palette.text);
                });
            });
        if palette.vibrant() {
            ui.painter().set(
                glass,
                super::glass::sheet_rounded(
                    status_pill.response.rect,
                    status_pill.response.rect.height() / 2.0,
                ),
            );
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // The selection stays open with nothing in it, as its check
            // boxes do; there is nothing to forward until one is ticked.
            let forward = ui
                .add_enabled_ui(!selected.is_empty(), |ui| {
                    frosted_pill_button(
                        ui,
                        &palette,
                        &crate::i18n::gettext(locale, "Forward"),
                        true,
                    )
                })
                .inner;
            if forward.clicked() {
                app.actions.push(Action::ShowDialog(Dialog::Forward {
                    chat: chat.to_owned(),
                    messages: selected.to_vec(),
                }));
            }
            let delete = ui
                .add_enabled_ui(!selected.is_empty(), |ui| {
                    frosted_pill_button(
                        ui,
                        &palette,
                        &crate::i18n::gettext(locale, "Delete"),
                        false,
                    )
                })
                .inner;
            // Demo/test: hold this menu open for a screenshot.
            #[cfg(any(test, feature = "demo"))]
            if app.open_selection_delete_menu {
                egui::Popup::open_id(ui.ctx(), delete.id.with("popup"));
            }
            let can_revoke = app.conversations.get(chat).is_some_and(|conversation| {
                selection_can_revoke(&conversation.messages, selected, crate::util::now())
            });
            let labels = [
                crate::i18n::gettext(app.locale, "Delete for everyone"),
                crate::i18n::gettext(app.locale, "Delete for me"),
            ];
            let width = widgets::menu_width(ui, &[&*labels[0], &*labels[1]], true);
            let mut actions = Vec::new();
            egui::Popup::menu(&delete)
                .width(width)
                .frame(widgets::menu_frame(&palette))
                .show_frosted(ui.ctx(), |ui| {
                    selection_delete_items(
                        ui,
                        &palette,
                        app.locale,
                        chat,
                        can_revoke,
                        selected,
                        &mut actions,
                    );
                });
            app.actions.extend(actions);
            let (downloaded, missing, pending) = app
                .conversations
                .get(chat)
                .map(|conversation| selected_media(&conversation.messages, selected))
                .unwrap_or_default();
            let has_media = !downloaded.is_empty() || !missing.is_empty();
            // Save only once every selected attachment is on disk.
            let ready = !missing.is_empty() || !pending;
            let save_label = if !missing.is_empty() {
                crate::i18n::gettext(locale, "Download")
            } else {
                crate::i18n::gettext(locale, "Save")
            };
            let save = ui
                .add_enabled_ui(has_media && ready, |ui| {
                    frosted_pill_button(ui, &palette, &save_label, false)
                })
                .inner;
            let (documents, waiting) = app
                .conversations
                .get(chat)
                .map(|conversation| selected_documents(&conversation.messages, selected))
                .unwrap_or_default();
            // A narrow chat has no room for it beside the others; the
            // selection's right-click menu has it too.
            if documents.len() + waiting > 1 && ui.available_width() > OPEN_TOGETHER_ROOM {
                let open = ui
                    .add_enabled_ui(waiting == 0, |ui| {
                        frosted_pill_button(
                            ui,
                            &palette,
                            &crate::i18n::gettext(locale, "Open together"),
                            false,
                        )
                    })
                    .inner;
                if open.clicked() {
                    open_together(ui, chat, documents, &mut app.actions);
                }
            }
            if save.clicked() {
                if !missing.is_empty() {
                    for id in missing {
                        app.actions.push(Action::Download {
                            manual: true,
                            card: None,
                            chat: chat.to_owned(),
                            message: id,
                        });
                    }
                } else if !downloaded.is_empty() && !pending {
                    app.actions
                        .push(Action::SaveAttachments { files: downloaded });
                    app.actions.push(Action::CancelSelection);
                }
            }
        });
    });
}

/// The room the selection bar needs left for Open together.
const OPEN_TOGETHER_ROOM: f32 = 170.0;

/// Whether Zeus shows a document sent as `file_name` and `mime` itself.
fn reads_in_zeus(file_name: &str, mime: &str) -> bool {
    mime.eq_ignore_ascii_case("application/pdf")
        || file_name.to_ascii_lowercase().ends_with(".pdf")
        || crate::markdown::is_markdown(file_name, mime)
        || crate::office::kind_of(file_name, mime).is_some()
}

/// The documents among `selected` that Zeus shows itself, in chat order, and
/// how many more are not downloaded yet.
fn selected_documents(
    messages: &[Message],
    selected: &[String],
) -> (Vec<crate::model::ChatDocument>, usize) {
    if selected.len() < 2 {
        return Default::default();
    }
    let wanted: HashSet<&str> = selected.iter().map(String::as_str).collect();
    let mut documents = Vec::new();
    let mut waiting = 0;
    for message in messages {
        let Content::Document { file_name, .. } = &message.content else {
            continue;
        };
        let Some(media) = message.content.media() else {
            continue;
        };
        if !wanted.contains(message.id.as_str()) || !reads_in_zeus(file_name, &media.mime) {
            continue;
        }
        match &media.path {
            Some(path) => documents.push(crate::model::ChatDocument {
                path: path.clone(),
                title: attachment_name(&message.content, path),
                mime: media.mime.clone(),
                message: message.id.clone(),
            }),
            None => waiting += 1,
        }
    }
    (documents, waiting)
}

/// Splits the attachments among `selected` into already-downloaded `(path, name)`
/// pairs ready to save, message ids that still need to be downloaded, and
/// whether any selected download is still in progress.
fn selected_media(
    messages: &[Message],
    selected: &[String],
) -> (Vec<(PathBuf, String)>, Vec<String>, bool) {
    let wanted: HashSet<&str> = selected.iter().map(String::as_str).collect();
    let mut downloaded = Vec::new();
    let mut missing = Vec::new();
    let mut pending = false;
    for message in messages {
        if !wanted.contains(message.id.as_str()) {
            continue;
        }
        let Some(media) = message.content.media() else {
            continue;
        };
        match &media.path {
            Some(path) => downloaded.push((path.clone(), attachment_name(&message.content, path))),
            None if !matches!(media.state, MediaState::Downloading) => {
                missing.push(message.id.clone());
            }
            None => pending = true,
        }
    }
    (downloaded, missing, pending)
}

/// The file name to suggest when saving an attachment: the sender's name for
/// documents, the cached file's name otherwise. Path separators are dropped so
/// a crafted name cannot point the dialog somewhere else, and invisible
/// controls so it cannot disguise its extension.
pub(crate) fn attachment_name(content: &Content, path: &Path) -> String {
    let name = match content {
        Content::Document { file_name, .. } if !file_name.trim().is_empty() => file_name.clone(),
        _ => path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "attachment".to_owned()),
    };
    crate::safety::plain_file_name(&name).replace(['/', '\\'], "_")
}

/// Whether a conversation has visible content. Used by tests.
#[allow(dead_code)]
pub fn has_messages(conversation: &Conversation) -> bool {
    !conversation.messages.is_empty()
}

#[allow(dead_code)]
fn status_label(status: Delivery) -> &'static str {
    match status {
        Delivery::None => "",
        Delivery::Pending => "sending",
        Delivery::Sent => "sent",
        Delivery::Delivered => "delivered",
        Delivery::Read => "read",
        Delivery::Played => "played",
        Delivery::Failed => "failed",
    }
}

#[allow(dead_code)]
fn chat_of(chat: &ChatId) -> &str {
    chat
}

/// The part of a picture of `natural` size that covers a frame of `frame`
/// size, centred.
fn cover_uv(natural: Vec2, frame: Vec2) -> Rect {
    let scale = (frame.x / natural.x).max(frame.y / natural.y);
    let shown = frame / (natural * scale);
    let min = (Vec2::splat(1.0) - shown) / 2.0;
    Rect::from_min_size(pos2(min.x, min.y), shown)
}

#[cfg(test)]
mod tests {
    /// A pointer along the voice bar seeks to its place, held inside the bar.
    #[test]
    fn a_voice_bar_seeks_where_the_pointer_is() {
        assert_eq!(super::seek_fraction(50.0, 50.0, 200.0), 0.0);
        assert_eq!(super::seek_fraction(150.0, 50.0, 200.0), 0.5);
        assert_eq!(super::seek_fraction(10.0, 50.0, 200.0), 0.0);
        assert_eq!(super::seek_fraction(900.0, 50.0, 200.0), 1.0);
        assert_eq!(super::seek_fraction(60.0, 50.0, 0.0), 0.0);
    }

    /// A strip over the composer is in place at once in a calm window,
    /// opens out of nothing over the frames after it is asked for, and
    /// sinks back once it is not; the messages get its room all the way.
    #[test]
    fn a_composer_strip_opens_and_sinks_on_its_spring() {
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut frame = |card: Option<u8>, calm: bool| {
            time += 1.0 / 60.0;
            let mut room = 0.0;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    super::reveal_strip(
                        ui,
                        calm,
                        egui::Id::new("test-strip"),
                        "chat",
                        card.as_ref(),
                        false,
                        |strip, _| {
                            strip.allocate_space(super::vec2(100.0, 40.0));
                        },
                    );
                    room = super::strip_room(ui.ctx(), "chat");
                },
            );
            output.textures_delta.clear();
            room
        };
        let full = frame(Some(1), true);
        assert!(full >= 40.0, "in place at once: {full}");
        assert_eq!(frame(None, true), 0.0, "gone at once");
        assert_eq!(frame(None, false), 0.0);
        let opening = frame(Some(1), false);
        assert!(opening > 0.0 && opening < full / 2.0, "opening: {opening}");
        let mut last = opening;
        for _ in 0..60 {
            let room = frame(Some(1), false);
            assert!(
                room >= last - 1e-3,
                "it never turns back: {room} after {last}"
            );
            last = room;
        }
        assert!((last - full).abs() < 1e-3, "open: {last} of {full}");
        let swapped = frame(Some(2), false);
        assert!(
            (swapped - full).abs() < 1e-3,
            "another card keeps the strip open: {swapped}"
        );
        let closing = frame(None, false);
        assert!(closing > 0.0 && closing < full, "sinking: {closing}");
        for _ in 0..60 {
            last = frame(None, false);
        }
        assert_eq!(last, 0.0, "closed");
    }

    #[test]
    fn recording_breath_stays_in_range_and_loops() {
        for step in 0..240 {
            let time = step as f32 * 0.01;
            let (scale, opacity) = recording_breath(time);
            assert!((0.85..=1.0).contains(&scale));
            assert!((0.6..=1.0).contains(&opacity));
            let (again, _) = recording_breath(time + RECORDING_BREATH);
            assert!((scale - again).abs() < 1e-3);
        }
    }

    #[test]
    fn level_ease_follows_target_without_overshoot() {
        let mut value = 0.0;
        for _ in 0..10 {
            let next = ease_level(value, 1.0, 0.016, RECORDING_LEVEL_TAU);
            assert!(next > value && next <= 1.0);
            value = next;
        }
        assert!(
            (ease_level(0.0, 1.0, RECORDING_LEVEL_TAU, RECORDING_LEVEL_TAU) - 0.632).abs() < 0.01
        );
        assert_eq!(ease_level(0.3, 1.0, 0.0, RECORDING_LEVEL_TAU), 0.3);
    }

    #[test]
    fn jump_plan_glides_near_targets_and_cuts_far_ones_short() {
        assert_eq!(jump_plan(500.0, 400.0), (0.0, 500.0));
        assert_eq!(jump_plan(-800.0, 400.0), (0.0, -800.0));
        assert_eq!(jump_plan(5000.0, 400.0), (4600.0, 400.0));
        assert_eq!(jump_plan(-5000.0, 400.0), (-4600.0, -400.0));
    }

    use super::*;

    #[test]
    fn quick_reactions_spring_in_one_after_another() {
        assert_eq!(quick_reaction_progress(0.0, 0), 0.0);
        // The third waits for its turn, the first has begun by then.
        assert_eq!(quick_reaction_progress(0.05, 2), 0.0);
        assert!(quick_reaction_progress(0.05, 0) > 0.0);
        assert_eq!(quick_reaction_progress(1.0, 5), 1.0);
        assert!(quick_reaction_progress(0.1, 0) > quick_reaction_progress(0.1, 3));
    }

    #[test]
    fn a_new_row_lifts_the_transcript_in_a_wave() {
        let glide = Glide {
            newest: None,
            height: 0.0,
            at_bottom: true,
            lifts: vec![(0.0, 40.0)],
        };
        // Every row starts on its old line.
        for below in 0..=WAVE_ROWS + 2 {
            assert_eq!(glide.shift(0.0, below), 40.0);
        }
        // The newest row is on its way before the rows above it start.
        assert!(glide.shift(0.05, 0) < 39.0);
        assert!(glide.shift(0.05, 0) < glide.shift(0.05, 2));
        assert_eq!(glide.shift(0.03, 2), 40.0);
        // Rows past the cap all wait the same.
        assert_eq!(glide.shift(0.2, WAVE_ROWS), glide.shift(0.2, WAVE_ROWS + 5));
        // Eased out over the send's own time: never past its place.
        let lowest = (0..200)
            .map(|step| glide.shift(f64::from(step) / 200.0, 0))
            .fold(f32::MAX, f32::min);
        assert!(lowest >= 0.0, "overshoot {lowest}");
        let rest = SEND_RISE.settle_time() + WAVE_CAP;
        assert!(glide.moving(rest - 0.05));
        assert!(!glide.moving(rest + 0.001));
        for below in 0..=WAVE_ROWS {
            assert_eq!(glide.shift(rest + 0.001, below), 0.0);
        }
    }

    #[test]
    fn the_wave_waits_one_step_a_row_up_to_its_cap() {
        assert_eq!(wave_delay(0), 0.0);
        assert!((wave_delay(1) - WAVE_STEP).abs() < 1e-12);
        assert!((wave_delay(WAVE_ROWS) - WAVE_CAP).abs() < 1e-12);
        assert_eq!(wave_delay(WAVE_ROWS + 30), wave_delay(WAVE_ROWS));
        assert!(wave_delay(usize::MAX) <= 0.09 + 1e-12);
    }

    #[test]
    fn a_lift_mid_glide_adds_to_what_is_left() {
        let mut glide = Glide {
            newest: None,
            height: 0.0,
            at_bottom: true,
            lifts: vec![(0.0, 40.0)],
        };
        let before = glide.shift(0.1, 3);
        glide.lifts.push((0.1, 30.0));
        // The second lift holds the list a row lower; the first carries on.
        assert!((glide.shift(0.1, 3) - (before + 30.0)).abs() < 1e-4);
        assert!(glide.moving(0.1 + SEND_RISE.settle_time()));
    }

    #[test]
    fn a_received_bubble_pops_from_six_tenths_to_its_size() {
        assert_eq!(pop_scale(0.0), POP_FROM_SCALE);
        assert_eq!(pop_scale(POP.settle_time() + 0.01), 1.0);
        let peak = (0..200)
            .map(|step| pop_scale(f64::from(step) / 200.0))
            .fold(0.0, f32::max);
        assert!(peak > 1.0 && peak < 1.03, "a little past its size: {peak}");
        // Seen early, and opaque well before it has grown.
        assert_eq!(pop_opacity(0.0), 0.0);
        assert_eq!(pop_opacity(POP_FADE_SECONDS), 1.0);
        assert!(pop_scale(POP_FADE_SECONDS) < 0.95);
    }

    /// A sticker message takes on the pop its upload began even when the
    /// send's acknowledgement and the message arrive well after the upload's
    /// last frame, so the bubble does not pop a second time. A sticker from
    /// long ago, or one whose upload was never drawn, pops on its own.
    #[test]
    fn a_sent_sticker_carries_on_its_pop_after_a_slow_send() {
        let ctx = egui::Context::default();
        let chat = "peer@s.whatsapp.net";
        assert_eq!(super::sticker_handoff(&ctx, chat, 1.0), None);
        ctx.data_mut(|data| {
            data.insert_temp(
                super::sticker_seen_id(chat),
                super::StickerSeen {
                    since: 1.0,
                    drawn: 1.5,
                },
            );
        });
        // The next frame, and several frames later once the send lands:
        // the same pop is carried on, not started over.
        assert_eq!(super::sticker_handoff(&ctx, chat, 1.516), Some(1.0));
        assert_eq!(super::sticker_handoff(&ctx, chat, 2.5), Some(1.0));
        // Past the window it is a stale upload, not this message's.
        assert_eq!(
            super::sticker_handoff(&ctx, chat, 1.5 + super::STICKER_HANDOFF + 0.01),
            None
        );
    }

    #[test]
    fn glide_newest_tracks_uploads_and_typing() {
        let chat = "peer@s.whatsapp.net";
        let m1 = crate::archive::tests::message(chat, "m1", 100, true);
        let u1 = crate::model::Upload {
            id: 7,
            chat: chat.to_owned(),
            kind: crate::model::UploadKind::Sticker,
            name: String::new(),
            preview: None,
            sent: 0,
            total: 0,
            caption: None,
            mentions: Vec::new(),
            batch: None,
            staged: None,
            message: None,
        };
        let u2 = crate::model::Upload { id: 8, ..u1.clone() };
        assert_eq!(glide_newest(&[], &[], false), None);
        assert_eq!(
            glide_newest(std::slice::from_ref(&m1), &[], false).as_deref(),
            Some("m1")
        );
        let with_upload = glide_newest(std::slice::from_ref(&m1), std::slice::from_ref(&u1), false);
        assert_ne!(with_upload.as_deref(), Some("m1"));
        let with_second = glide_newest(std::slice::from_ref(&m1), &[u1.clone(), u2], false);
        assert_ne!(with_second, with_upload);
        let typing_before = glide_newest(std::slice::from_ref(&m1), &[], true);
        let typing_with_upload =
            glide_newest(std::slice::from_ref(&m1), std::slice::from_ref(&u1), true);
        assert_ne!(
            typing_before, typing_with_upload,
            "an upload appearing while the peer is typing still triggers a glide"
        );
    }

    #[test]
    fn sticker_flight_hands_off_from_upload_to_sent_sticker_message() {
        let ctx = egui::Context::default();
        let chat = "peer@s.whatsapp.net";
        let from = Rect::from_min_size(pos2(20.0, 400.0), vec2(72.0, 72.0));
        let upload = crate::model::Upload {
            id: 42,
            chat: chat.to_owned(),
            kind: crate::model::UploadKind::Sticker,
            name: String::new(),
            preview: None,
            sent: 0,
            total: 0,
            caption: None,
            mentions: Vec::new(),
            batch: None,
            staged: None,
            message: None,
        };
        let _ = ctx.run_ui(
            egui::RawInput {
                time: Some(10.0),
                ..Default::default()
            },
            |_| {
                super::record_sticker_flight(&ctx, chat, from);
            },
        );
        let started = super::take_flight(&ctx, &upload, 10.05).expect("claims sticker flight");
        assert_eq!(started, (from, 10.05));
        // Upload finishes mid-flight and its archived sticker message lands.
        let _ = ctx.run_ui(
            egui::RawInput {
                time: Some(10.15),
                ..Default::default()
            },
            |_| {
                super::note_live_flights(&ctx, chat, &[]);
            },
        );
        let media = |mime: &str| crate::model::Media {
            mime: mime.to_owned(),
            size: 128,
            width: Some(512),
            height: Some(512),
            album: None,
            path: None,
            state: MediaState::Idle,
        };
        let mut msg = crate::archive::tests::message(chat, "s1", crate::util::now(), true);
        msg.content = Content::Sticker {
            media: media("image/webp"),
            animated: false,
            audio: None,
        };
        assert_eq!(
            super::carried_flight(&ctx, chat, &msg, 10.15),
            Some((from, 10.05))
        );
        // A document message cannot steal a sticker's flight.
        let mut doc = crate::archive::tests::message(chat, "d1", crate::util::now(), true);
        doc.content = Content::Document {
            file_name: "report.pdf".to_owned(),
            caption: None,
            media: media("application/pdf"),
            pages: None,
        };
        assert_eq!(super::carried_flight(&ctx, chat, &doc, 10.15), None);
    }

    #[test]
    fn reaction_room_animates_live_add_and_remove_without_animating_first_sight() {
        let ctx = egui::Context::default();
        let chat = "peer@s.whatsapp.net";
        let step = |time: f64, id: &str, reacted: bool, calm: bool| -> f32 {
            let mut value = 0.0;
            let _ = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |_| {
                    value = super::reaction_room(&ctx, chat, id, reacted, calm);
                },
            );
            value
        };

        // Already-reacted message scrolled into view starts settled at 1.0.
        assert_eq!(step(1.0, "old-reacted", true, false), 1.0);

        // Live reaction added to a previously seen message eases from 0 to 1.
        assert_eq!(step(2.0, "live", false, false), 0.0);
        let start = step(2.016, "live", true, false);
        assert_eq!(start, 0.0);
        let mid = step(
            2.016 + f64::from(super::REACTION_ROOM_OPEN) * 0.5,
            "live",
            true,
            false,
        );
        assert!(mid > 0.1 && mid < 0.99, "mid open should be eased: {mid}");
        let end = step(
            2.016 + f64::from(super::REACTION_ROOM_OPEN) + 0.05,
            "live",
            true,
            false,
        );
        assert_eq!(end, 1.0);

        // Removing the last reaction eases back down to 0.
        let close_start = step(3.0, "live", false, false);
        assert_eq!(close_start, 1.0);
        let close_mid = step(
            3.0 + f64::from(super::REACTION_ROOM_CLOSE) * 0.5,
            "live",
            false,
            false,
        );
        assert!(
            close_mid > 0.01 && close_mid < 0.9,
            "mid close should be eased: {close_mid}"
        );
        let close_end = step(
            3.0 + f64::from(super::REACTION_ROOM_CLOSE) + 0.05,
            "live",
            false,
            false,
        );
        assert_eq!(close_end, 0.0);

        // Reduced motion snaps immediately.
        assert_eq!(step(4.0, "calm", false, true), 0.0);
        assert_eq!(step(4.016, "calm", true, true), 1.0);
    }

    #[test]
    fn composer_scroll_area_disables_top_edge_fade() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _) = App::headless(
            crate::paths::AppDirs::under(dir.path()),
            crate::settings::Settings::default(),
        );
        app.link = crate::backend::LinkStatus::Connected;
        app.window_focused = true;
        let chat = Chat::new("peer@s.whatsapp.net".into(), "Peer".into());
        app.chats.push(chat.clone());
        app.open_chat = Some(chat.id.clone());
        app.composer = (0..12)
            .map(|line| format!("Line {line} of a long message in the composer"))
            .collect::<Vec<_>>()
            .join("\n");
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut last_pill = None;
        let mut fade_meshes = 0usize;
        for step in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 500.0))),
                    time: Some(f64::from(step) * 0.05),
                    ..Default::default()
                },
                |ui| {
                    show(&mut app, ui);
                },
            );
            output.textures_delta.clear();
            let pill = ctx.data(|data| data.get_temp::<Rect>(composer_pill_id()));
            if let Some(pill) = pill {
                last_pill = Some(pill);
                fade_meshes = output
                    .shapes
                    .iter()
                    .filter(|clipped| {
                        let egui::Shape::Mesh(mesh) = &clipped.shape else {
                            return false;
                        };
                        mesh.texture_id == egui::TextureId::default()
                            && pill.contains_rect(mesh.calc_bounds())
                            && mesh
                                .vertices
                                .iter()
                                .any(|vertex| vertex.color == Color32::TRANSPARENT)
                    })
                    .count();
            }
        }
        assert!(last_pill.is_some(), "composer pill was drawn");
        assert_eq!(
            fade_meshes, 0,
            "composer scroll area must not paint a fade gradient over typed text"
        );
    }

    #[test]
    fn a_sent_bubble_rises_with_bounce_and_slides_across_without() {
        let across: Vec<f32> = (0..=200)
            .map(|step| SEND_ACROSS.value(f64::from(step) / 200.0))
            .collect();
        assert!(across.windows(2).all(|pair| pair[1] >= pair[0]));
        assert!(across.iter().all(|value| *value <= 1.0));
        let rise_peak = (0..=200)
            .map(|step| SEND_RISE.value(f64::from(step) / 200.0))
            .fold(0.0, f32::max);
        assert!(rise_peak > 1.0, "{rise_peak}");
        assert!(!send_settled(0.3));
        assert!(send_settled(
            SEND_RISE.settle_time().max(SEND_ACROSS.settle_time()) + 0.001
        ));
    }

    #[test]
    fn the_typing_bubble_breathes_slightly_and_slowly() {
        assert_eq!(breath_scale(0.0), 1.0);
        let top = breath_scale(BREATH_SECONDS / 2.0);
        assert!((top - (1.0 + BREATH_SCALE)).abs() < 1e-5, "{top}");
        assert!((breath_scale(BREATH_SECONDS) - 1.0).abs() < 1e-5);
        for step in 0..100 {
            let scale = breath_scale(f64::from(step) * 0.05);
            assert!((1.0..=1.0 + BREATH_SCALE + 1e-5).contains(&scale));
        }
        assert!((1.5..=2.0).contains(&BREATH_SECONDS));
    }

    #[test]
    fn the_typing_bubble_counts_as_up_while_every_pass_draws_it() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(60.0, 36.0));
        let first = TypingSeen::after(None, rect, 1.0, 5);
        assert_eq!(first.since, 1.0);
        // The next pass, however late a resting window draws it.
        let next = TypingSeen::after(Some(first), rect, 9.0, 6);
        assert_eq!((next.since, next.drawn), (1.0, 9.0));
        // A discarded pass draws it again in the same one.
        assert_eq!(TypingSeen::after(Some(next), rect, 9.0, 6).since, 1.0);
        // A pass without it ends the appearance: the next one pops again.
        assert_eq!(TypingSeen::after(Some(next), rect, 9.5, 8).since, 9.5);
    }

    #[test]
    fn the_field_veil_recolours_the_backdrop_and_body_text_only() {
        let bubble = Rect::from_min_size(pos2(100.0, 100.0), vec2(120.0, 40.0));
        let (own_fill, own_text) = (Color32::from_rgb(0, 120, 255), Color32::WHITE);
        let (field, ink) = (
            Color32::from_rgb(40, 40, 40),
            Color32::from_rgb(230, 230, 230),
        );
        let scrim = egui::Shape::Rect(
            egui::epaint::RectShape::filled(bubble.expand(12.0), 18.0, Color32::BLACK)
                .with_blur_width(24.0),
        );
        let backdrop = egui::Shape::rect_filled(bubble, 18.0, own_fill);
        let tick = egui::Shape::line_segment(
            [pos2(200.0, 130.0), pos2(205.0, 135.0)],
            Stroke::new(1.0, own_text),
        );
        let veil = field_veil(
            &[scrim, backdrop, tick],
            bubble,
            (field, ink),
            own_text,
            0.5,
        );
        assert_eq!(veil.len(), 1, "only the backdrop: {veil:?}");
        let egui::Shape::Rect(rect) = &veil[0] else {
            panic!("{veil:?}");
        };
        assert_eq!(rect.fill, field.gamma_multiply(0.5));
        assert_eq!(rect.rect, bubble);
    }

    #[test]
    fn cubic_bezier_runs_from_zero_to_one_and_never_turns_back() {
        let curves = [(0.23, 1.0, 0.32, 1.0), (0.42, 0.0, 0.58, 1.0)];
        for (x1, y1, x2, y2) in curves {
            assert!(cubic_bezier(0.0, x1, y1, x2, y2).abs() < 1e-4);
            assert!((cubic_bezier(1.0, x1, y1, x2, y2) - 1.0).abs() < 1e-4);
            let mut last = 0.0;
            for step in 1..=100 {
                let value = cubic_bezier(step as f32 / 100.0, x1, y1, x2, y2);
                assert!(value >= last - 1e-4, "{value} after {last}");
                last = value;
            }
        }
        // Out of range clamps to the ends.
        assert!(cubic_bezier(-1.0, 0.23, 1.0, 0.32, 1.0).abs() < 1e-4);
        assert!((cubic_bezier(2.0, 0.23, 1.0, 0.32, 1.0) - 1.0).abs() < 1e-4);
        assert!((ease_out_strong(0.2) - 0.682).abs() < 0.01);
    }
    /// A row that was on screen while the reader was following the tail keeps
    /// most of its place on the frame a send lands, then finishes the move
    /// over the glide. An instant stick-to-bottom would already be at the end.
    #[test]
    fn a_new_message_eases_the_open_transcript_up() {
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::app::App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.link = crate::backend::LinkStatus::Connected;
        app.window_focused = true;
        let chat = crate::model::Chat::new("123@s.whatsapp.net".into(), "Alice".into());
        app.chats.push(chat.clone());
        app.open_chat = Some(chat.id.clone());
        app.scroll_to_bottom = true;
        let mut conversation = crate::app::Conversation::default();
        for index in 0..40 {
            let text = if index == 38 { "keep-me" } else { "older line" };
            conversation.messages.push(sample_message(
                &chat.id,
                &format!("m{index}"),
                text,
                1_700_000_000 + index as i64,
            ));
        }
        conversation.complete = true;
        app.conversations.insert(chat.id.clone(), conversation);

        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let frame = |app: &mut crate::app::App, time: f64| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
            output.shapes
        };
        for time in [0.0, 0.05, 0.1, 0.2] {
            frame(&mut app, time);
        }
        let settled = frame(&mut app, 0.3);
        let y0 = text_top(&settled, "keep-me").expect("the anchor row is on screen");
        let metrics = || ctx.data(|data| data.get_temp::<(f32, f32)>(scroll_metrics_id(&chat.id)));
        let gap_of = |glide: &Option<Glide>, metrics: Option<(f32, f32)>| match (glide, metrics) {
            (Some(glide), Some((offset, view))) => glide.height - offset - view,
            _ => f32::NAN,
        };
        let gap_settled = gap_of(
            &ctx.data(|data| data.get_temp::<Glide>(Glide::id(&chat.id))),
            metrics(),
        );
        app.scroll_to_bottom = true;
        app.conversations
            .get_mut(&chat.id)
            .unwrap()
            .messages
            .push(sample_message(
                &chat.id,
                "sent",
                "just-sent",
                crate::util::now(),
            ));
        let arrived = frame(&mut app, 0.32);
        let y1 = text_top(&arrived, "keep-me").expect("the anchor stays on screen");
        let glide_arrived = ctx.data(|data| data.get_temp::<Glide>(Glide::id(&chat.id)));
        let gap_arrived = gap_of(&glide_arrived, metrics());
        let next = frame(&mut app, 0.34);
        let y_next = text_top(&next, "keep-me").expect("the anchor stays on the next frame");
        let glide_next = ctx.data(|data| data.get_temp::<Glide>(Glide::id(&chat.id)));
        let gap_next = gap_of(&glide_next, metrics());
        let done = frame(&mut app, 0.32 + SEND_RISE.settle_time() + WAVE_CAP + 0.05);
        let y2 = text_top(&done, "keep-me").expect("the anchor is on screen after the glide");
        let travelled = y0.0 - y2.0;
        let early = y0.0 - y1.0;
        // One frame after the row lands, a real ease still has most of the
        // distance left. An instant stick is already on the final line. The
        // anchor has two rows under it, so it waits its turn in the wave.
        let left = y_next.0 - y2.0;
        let describe = |glide: &Option<Glide>| {
            glide.as_ref().map_or("none".to_owned(), |glide| {
                format!(
                    "newest={:?} height={} at_bottom={} lifts={:?} shift_now={}",
                    glide.newest,
                    glide.height,
                    glide.at_bottom,
                    glide.lifts,
                    glide.shift(0.32, 2)
                )
            })
        };
        assert!(
            travelled > 8.0,
            "the tail moves up for the new row: y0={} y1={} y_next={} y2={} clip0={:?} clip1={:?} arrived={} next={}",
            y0.0,
            y1.0,
            y_next.0,
            y2.0,
            y0.1,
            y1.1,
            describe(&glide_arrived),
            describe(&glide_next)
        );
        assert!(
            early < travelled * 0.45 && left > travelled * 0.25,
            "the tail eases instead of jumping: early={early} left={left} of {travelled} (y0={} y1={} y_next={} y2={} clip0={:?} clip1={:?} gap_settled={gap_settled} gap_arrived={gap_arrived} gap_next={gap_next} arrived={} next={})",
            y0.0,
            y1.0,
            y_next.0,
            y2.0,
            y0.1,
            y1.1,
            describe(&glide_arrived),
            describe(&glide_next)
        );
    }

    /// A turn of the wheel over the open chat: the row under the pointer
    /// follows the scroll at once, a row far up the view lags behind it on
    /// its spring and catches up, and the bubble's click target moves with
    /// what is drawn. Once the rows rest the springs hold nothing.
    #[test]
    fn rows_far_from_the_pointer_lag_a_scroll_and_catch_up() {
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::app::App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        app.link = crate::backend::LinkStatus::Connected;
        app.window_focused = true;
        let chat = crate::model::Chat::new("123@s.whatsapp.net".into(), "Alice".into());
        app.chats.push(chat.clone());
        app.open_chat = Some(chat.id.clone());
        app.scroll_to_bottom = true;
        let mut conversation = crate::app::Conversation::default();
        for index in 0..60 {
            conversation.messages.push(sample_message(
                &chat.id,
                &format!("m{index}"),
                &format!("row-{index:02}"),
                1_700_000_000 + index as i64,
            ));
        }
        conversation.complete = true;
        app.conversations.insert(chat.id.clone(), conversation);

        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        // Mid-view, so the row under it is still on screen once the list has
        // scrolled down by the turn below.
        let pointer = pos2(400.0, 360.0);
        let frame = |app: &mut crate::app::App, time: f64, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
            output.shapes
        };
        let mut time = 0.0;
        for _ in 0..8 {
            time += 0.05;
            frame(&mut app, time, vec![egui::Event::PointerMoved(pointer)]);
        }
        app.scroll_to_bottom = false;
        time += 0.05;
        let rest = frame(&mut app, time, vec![egui::Event::PointerMoved(pointer)]);
        let tops = |shapes: &[egui::epaint::ClippedShape]| -> Vec<Option<f32>> {
            (0..60)
                .map(|index| text_top(shapes, &format!("row-{index:02}")).map(|(y, _)| y))
                .collect()
        };
        let before = tops(&rest);
        let on_screen = |y: &f32| (80.0..640.0).contains(y);
        // The row nearest the pointer and the one nearest the top of the view.
        let nearest = |target: f32| {
            (0..60)
                .filter(|&index| before[index].is_some_and(|y| on_screen(&y)))
                .min_by(|&a, &b| {
                    let distance = |index: usize| (before[index].unwrap() - target).abs();
                    distance(a).total_cmp(&distance(b))
                })
                .expect("rows on screen")
        };
        let near = nearest(pointer.y - 8.0);
        let far = nearest(90.0);
        assert!(near > far + 5, "near {near}, far {far}: {before:?}");
        let rect = |index: usize| {
            ctx.data(|data| {
                data.get_temp::<Rect>(bubble_id(&chat.id, &format!("m{index}")).with("rect"))
            })
            .expect("the bubble was drawn")
        };
        let far_target = rect(far).top() - before[far].unwrap();

        // Scroll up: the content moves down, by 120 points in all.
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, 30.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
        };
        let mut lagged = 0.0_f32;
        for _ in 0..4 {
            time += 1.0 / 60.0;
            let shapes = frame(
                &mut app,
                time,
                vec![egui::Event::PointerMoved(pointer), wheel.clone()],
            );
            let now = tops(&shapes);
            if let (Some(near_now), Some(far_now)) = (now[near], now[far]) {
                let near_moved = near_now - before[near].unwrap();
                let far_moved = far_now - before[far].unwrap();
                lagged = lagged.max(near_moved - far_moved);
                // The click target is where the bubble is drawn.
                assert!(
                    (rect(far).top() - far_now - far_target).abs() < 0.5,
                    "target {:?} for text at {far_now}",
                    rect(far)
                );
            }
        }
        if super::super::scroll_springs::RIPPLE_ON_SCROLL {
            assert!(
                lagged > 2.0,
                "the far row lags the scroll by {lagged} points"
            );
        } else {
            // With the ripple off the rows stay put relative to each other:
            // the whole list moves with the reader's scroll.
            assert!(lagged < 0.5, "rows moved apart by {lagged} points");
        }
        assert!(
            lagged <= super::super::scroll_springs::MAX_LAG + 1.0,
            "lag {lagged}"
        );
        // Without more scrolling the rows come to rest on their places.
        let mut moving = true;
        for _ in 0..240 {
            time += 1.0 / 60.0;
            frame(&mut app, time, vec![egui::Event::PointerMoved(pointer)]);
            moving = super::super::scroll_springs::Springs::load(&ctx, &chat.id).moving();
            if !moving {
                break;
            }
        }
        assert!(!moving, "the springs settle within four seconds");
        time += 1.0 / 60.0;
        let settled = tops(&frame(
            &mut app,
            time,
            vec![egui::Event::PointerMoved(pointer)],
        ));
        let on_view = |index: usize| {
            settled[index].unwrap_or_else(|| panic!("row {index} is drawn: {settled:?}"))
        };
        let scrolled = on_view(near) - before[near].unwrap();
        assert!(scrolled > 20.0, "the list scrolled by {scrolled}");
        assert!(
            (on_view(far) - before[far].unwrap() - scrolled).abs() < 0.5,
            "the far row is back on its place: {} vs {scrolled}",
            on_view(far) - before[far].unwrap()
        );
    }

    fn sample_message(chat: &str, id: &str, text: &str, timestamp: i64) -> crate::model::Message {
        crate::model::Message {
            id: id.to_owned(),
            chat: chat.to_owned(),
            sender: "123@s.whatsapp.net".into(),
            sender_name: Some("Alice".into()),
            from_me: false,
            timestamp,
            content: crate::model::Content::text(text),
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
        }
    }

    fn text_top(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<(f32, egui::Rect)> {
        fn walk(shape: &egui::Shape, clip: egui::Rect, needle: &str) -> Option<(f32, egui::Rect)> {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text.contains(needle) => {
                    Some((text.pos.y, clip))
                }
                egui::Shape::Vec(shapes) => {
                    shapes.iter().find_map(|shape| walk(shape, clip, needle))
                }
                _ => None,
            }
        }
        shapes
            .iter()
            .find_map(|clipped| walk(&clipped.shape, clipped.clip_rect, needle))
    }

    #[test]
    fn a_wider_transcript_clip_still_slides() {
        let viewport = Rect::from_min_max(pos2(0.0, 10.0), pos2(400.0, 500.0));
        let wider = Rect::from_min_max(pos2(-20.0, 10.0), pos2(420.0, 500.0));
        assert!(slides_with_transcript(wider, viewport));
        let nested = Rect::from_min_max(pos2(40.0, 100.0), pos2(200.0, 160.0));
        assert!(slides_with_transcript(nested, viewport));
        let bar = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 600.0));
        assert!(!slides_with_transcript(bar, viewport));
        let text = egui::Shape::rect_filled(
            Rect::from_min_max(pos2(20.0, 200.0), pos2(180.0, 240.0)),
            0.0,
            Color32::WHITE,
        );
        assert!(shape_follows_transcript(&text, viewport));
        let handle = egui::Shape::rect_filled(
            Rect::from_min_max(pos2(390.0, 40.0), pos2(398.0, 120.0)),
            0.0,
            Color32::WHITE,
        );
        assert!(!shape_follows_transcript(&handle, viewport));
    }

    #[test]
    fn account_read_receipt_privacy_hides_read_ticks_only_in_outgoing_dms() {
        use crate::model::ChatKind;

        assert_eq!(
            display_delivery(Delivery::Read, true, ChatKind::Direct, true),
            Delivery::Delivered
        );
        assert_eq!(
            display_delivery(Delivery::Played, true, ChatKind::Direct, true),
            Delivery::Played
        );
        assert_eq!(
            display_delivery(Delivery::Read, true, ChatKind::Group, true),
            Delivery::Read
        );
        assert_eq!(
            display_delivery(Delivery::Read, false, ChatKind::Direct, true),
            Delivery::Read
        );
        assert_eq!(
            display_delivery(Delivery::Read, true, ChatKind::Direct, false),
            Delivery::Read
        );
    }

    #[test]
    fn account_privacy_preserves_non_read_states_and_broadcasts() {
        use crate::model::ChatKind;
        for status in [
            Delivery::None,
            Delivery::Pending,
            Delivery::Sent,
            Delivery::Delivered,
            Delivery::Played,
            Delivery::Failed,
        ] {
            assert_eq!(
                display_delivery(status, true, ChatKind::Direct, true),
                status
            );
        }
        assert_eq!(
            display_delivery(Delivery::Read, true, ChatKind::Broadcast, true),
            Delivery::Read
        );
    }

    #[test]
    fn batch_revoke_requires_every_selected_message_to_be_eligible() {
        let now = crate::util::now();
        let first = Message {
            id: "first".into(),
            chat: "synthetic-chat".into(),
            sender: "me".into(),
            sender_name: None,
            from_me: true,
            timestamp: now,
            history_order: None,
            content: Content::text("Synthetic message"),
            status: Delivery::Sent,
            delivered_at: None,
            read_at: None,
            quoted: None,
            reactions: Vec::new(),
            edited: false,
            mentions: Vec::new(),
            forwarded: false,
            thumbnail: None,
        };
        let mut second = first.clone();
        second.id = "second".into();
        let selected = vec!["first".into(), "second".into()];
        assert!(selection_can_revoke(
            &[first.clone(), second.clone()],
            &selected,
            now
        ));
        second.from_me = false;
        assert!(!selection_can_revoke(
            &[first.clone(), second.clone()],
            &selected,
            now
        ));
        second.from_me = true;
        second.timestamp = now - crate::app::REVOKE_WINDOW.as_secs() as i64 - 1;
        assert!(!selection_can_revoke(
            &[first.clone(), second.clone()],
            &selected,
            now
        ));
        second.timestamp = now;
        second.content = Content::Revoked;
        assert!(!selection_can_revoke(
            &[first.clone(), second],
            &selected,
            now
        ));
        assert!(!selection_can_revoke(&[first], &selected, now));
        assert!(!selection_can_revoke(&[], &[], now));
    }

    #[test]
    fn sender_pictures_show_in_groups_only() {
        let chat = |id: &str| Chat::new(id.into(), "Chat".into());
        assert!(shows_sender_pictures(&chat("120363012345678901@g.us")));
        assert!(!shows_sender_pictures(&chat("393331234567@s.whatsapp.net")));
        assert!(!shows_sender_pictures(&chat(
            "120363055566677788@newsletter"
        )));
    }

    fn contact(name: &str, number: &str, account: Option<&str>) -> Option<SharedContact> {
        Some(SharedContact {
            name: name.to_owned(),
            number: number.to_owned(),
            account: account.map(str::to_owned),
            first_name: None,
        })
    }

    #[test]
    fn a_shared_contact_keeps_the_first_name_of_its_card() {
        let first = |card: &str| {
            shared_contact_details(card, "Fallback")
                .expect("a contact")
                .first_name
        };
        // A first name of two words stays whole, as the card has it (#314).
        assert_eq!(
            first("BEGIN:VCARD\nN:;My Dih;;;\nFN:My Dih\nTEL:+15550101234\nEND:VCARD").as_deref(),
            Some("My Dih")
        );
        assert_eq!(
            first("BEGIN:VCARD\nN:Evans;Mary;Ann;;\nTEL:+15550101234\nEND:VCARD").as_deref(),
            Some("Mary Ann")
        );
        assert_eq!(
            first("BEGIN:VCARD\nN:Smith;Ada\\;Jo;;\nTEL:+15550101234\nEND:VCARD").as_deref(),
            Some("Ada;Jo")
        );
        assert_eq!(
            first("BEGIN:VCARD\nN:山田;太郎;;;\nTEL:+15550101234\nEND:VCARD").as_deref(),
            Some("太郎")
        );
        // Without a structured first name nothing is known.
        assert_eq!(
            first("BEGIN:VCARD\nN:Evans;;;;\nTEL:+15550101234\nEND:VCARD"),
            None
        );
        assert_eq!(
            first("BEGIN:VCARD\nFN:Ada Lovelace\nTEL:+15550101234\nEND:VCARD"),
            None
        );
    }

    #[test]
    fn shared_contact_accepts_case_insensitive_vcard_property_names() {
        assert_eq!(
            shared_contact_details(
                "BEGIN:VCARD\nversion:3.0\nitem1.fn:Case-insensitive name\nitem1.tel;type=cell;waid=1234567:+1 234567\nEND:VCARD",
                "Fallback",
            ),
            contact("Case-insensitive name", "+1 234567", Some("1234567"))
        );
    }

    #[test]
    fn shared_contact_uses_first_valid_telephone_when_multiple_are_present() {
        assert_eq!(
            shared_contact_details(
                "BEGIN:VCARD\nFN:Two numbers\nTEL;TYPE=HOME:+1111111\nTEL;TYPE=CELL:+2222222\nEND:VCARD",
                "Fallback",
            ),
            contact("Two numbers", "+1111111", Some("1111111"))
        );
    }

    #[test]
    fn shared_contact_prefers_lowest_vcard_tel_preference() {
        assert_eq!(
            shared_contact_details(
                "BEGIN:VCARD\nFN:Preferred number\nTEL;TYPE=HOME:+1111111\nitem1.TEL;TYPE=CELL;PREF=2:+2222222\nTEL;TYPE=WORK;PREF=1:+3333333\nEND:VCARD",
                "Fallback",
            ),
            contact("Preferred number", "+3333333", Some("3333333"))
        );
    }

    #[test]
    fn shared_contact_prefers_vcard_name_and_reads_the_account_from_waid() {
        assert_eq!(
            shared_contact_details(
                "BEGIN:VCARD\nVERSION:3.0\nFN:Alice Example\nitem1.TEL;waid=15550101234:+1 (555) 010-1234\nEND:VCARD",
                "Contact from sender",
            ),
            contact("Alice Example", "+1 (555) 010-1234", Some("15550101234"))
        );
    }

    #[test]
    fn a_contact_card_shows_the_number_its_buttons_use() {
        let shown = |card: &str| {
            shared_contact_number(&shared_contact_details(card, "Fallback").expect("a contact"))
        };
        // A card whose waid is not its written number shows the waid one,
        // since Chat and Add go there.
        assert_eq!(
            shown(
                "BEGIN:VCARD
FN:Bank Support
TEL;waid=447700900123:+1 800 555 0100
END:VCARD"
            ),
            crate::util::phone("447700900123")
        );
        assert_eq!(
            shown(
                "BEGIN:VCARD
FN:Alice
TEL:+15550101234
END:VCARD"
            ),
            crate::util::phone("15550101234")
        );
        // Without an account the card's own number is all there is.
        assert_eq!(
            shown(
                "BEGIN:VCARD
FN:Local
TEL:555 0101
END:VCARD"
            ),
            "555 0101"
        );
    }

    #[test]
    fn a_local_number_names_no_account_and_stays_readable() {
        // Without a country code the digits are not a WhatsApp account.
        assert_eq!(
            shared_contact_details(
                "BEGIN:VCARD\nFN:Local\nTEL;TYPE=CELL:0171 1234567\nEND:VCARD",
                "Fallback",
            ),
            contact("Local", "0171 1234567", None)
        );
    }

    #[test]
    fn shared_contact_without_vcard_name_uses_message_name_and_rejects_missing_phone() {
        assert_eq!(
            shared_contact_details("BEGIN:VCARD\nTEL:+1234567\nEND:VCARD", "Shared person"),
            contact("Shared person", "+1234567", Some("1234567"))
        );
        assert_eq!(
            shared_contact_details("BEGIN:VCARD\nFN:No phone\nEND:VCARD", "Fallback"),
            None
        );
    }

    #[test]
    fn shared_contact_details_use_the_first_vcard_when_multiple_contacts_are_shared() {
        assert_eq!(
            shared_contact_details(
                "BEGIN:VCARD\nFN:Alice\nTEL:+15550101234\nEND:VCARD\nBEGIN:VCARD\nFN:Bob\nTEL:+15550105678\nEND:VCARD",
                "Several contacts",
            ),
            contact("Alice", "+15550101234", Some("15550101234"))
        );
    }

    #[test]
    fn saved_attachments_suggest_a_plain_file_name() {
        let document = |file_name: &str| Content::Document {
            media: media(None, None),
            file_name: file_name.into(),
            caption: None,
            pages: None,
        };
        let cached = Path::new("/cache/media/abc123.pdf");
        assert_eq!(attachment_name(&document("Notes.pdf"), cached), "Notes.pdf");
        assert_eq!(
            attachment_name(&document("../../.bashrc"), cached),
            ".._.._.bashrc"
        );
        assert_eq!(
            attachment_name(&document("invoice\u{202E}fdp.scr"), cached),
            "invoice_fdp.scr"
        );
        assert_eq!(attachment_name(&document("  "), cached), "abc123.pdf");
    }

    /// A selection with one attachment on disk and another still downloading
    /// is not ready to save: the running download is reported as pending, not
    /// dropped, so the selection bar holds Save until it lands.
    #[test]
    fn selected_media_holds_save_while_a_selected_download_runs() {
        let picture = |id: &str, path: Option<&str>, state: MediaState| {
            let mut message = album_picture(id, None, "sender@example");
            let media = message.content.media_mut().unwrap();
            media.path = path.map(PathBuf::from);
            media.state = state;
            message
        };
        let messages = [
            picture("done", Some("/cache/media/done.jpg"), MediaState::Idle),
            picture("running", None, MediaState::Downloading),
            picture("absent", None, MediaState::Idle),
        ];
        let select = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();

        let (downloaded, missing, pending) =
            selected_media(&messages, &select(&["done", "running"]));
        assert_eq!(downloaded.len(), 1);
        assert!(missing.is_empty());
        assert!(pending, "the running download must keep Save back");

        let (downloaded, missing, pending) =
            selected_media(&messages, &select(&["done", "absent"]));
        assert_eq!(downloaded.len(), 1);
        assert_eq!(missing, ["absent"]);
        assert!(!pending);

        let (downloaded, missing, pending) = selected_media(&messages, &select(&["done"]));
        assert_eq!(downloaded.len(), 1);
        assert!(missing.is_empty());
        assert!(!pending, "everything on disk is ready to save");
    }

    /// Open together takes the documents Zeus reads, in chat order, and
    /// waits for one still to download; other files are left out.
    #[test]
    fn selected_documents_are_the_readable_ones_in_chat_order() {
        let document = |id: &str, file_name: &str, on_disk: bool| {
            let mut message = album_picture(id, None, "sender@example");
            let mut media = media(None, None);
            media.mime = "application/octet-stream".into();
            media.path = on_disk.then(|| PathBuf::from(format!("/cache/media/{id}")));
            message.content = Content::Document {
                media,
                file_name: file_name.into(),
                caption: None,
                pages: None,
            };
            message
        };
        let messages = [
            document("sheet", "Budget.xlsx", true),
            document("archive", "Backup.zip", true),
            document("report", "Report.pdf", true),
            document("slides", "Review.pptx", false),
            album_picture("photo", None, "sender@example"),
        ];
        let select = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();

        let (documents, waiting) =
            selected_documents(&messages, &select(&["report", "archive", "photo", "sheet"]));
        let titles: Vec<&str> = documents.iter().map(|found| found.title.as_str()).collect();
        assert_eq!(titles, ["Budget.xlsx", "Report.pdf"]);
        assert_eq!(waiting, 0);
        assert_eq!(
            selected_documents(&messages, &select(&["sheet", "slides"])).1,
            1
        );
        assert!(
            selected_documents(&messages, &select(&["sheet"]))
                .0
                .is_empty()
        );
    }

    /// Builds synthetic attachment metadata for media-state and album regression tests.
    pub(super) fn media(w: Option<u32>, h: Option<u32>) -> Media {
        Media {
            mime: "image/jpeg".into(),
            size: 1,
            width: w,
            height: h,
            album: None,
            path: None,
            state: MediaState::Idle,
        }
    }

    /// Builds a synthetic picture belonging to a specified protocol album.
    fn album_picture(id: &str, album: Option<&str>, sender: &str) -> Message {
        let mut attachment = media(Some(640), Some(480));
        attachment.album = album.map(str::to_owned);
        Message {
            id: id.into(),
            chat: "chat@example".into(),
            sender: sender.into(),
            sender_name: None,
            from_me: false,
            timestamp: 1,
            history_order: None,
            content: Content::Image {
                motion: None,
                caption: None,
                media: attachment,
            },
            status: Delivery::None,
            delivered_at: None,
            read_at: None,
            quoted: None,
            reactions: Vec::new(),
            edited: false,
            mentions: Vec::new(),
            forwarded: false,
            thumbnail: None,
        }
    }

    /// Checks that consecutive compatible media sharing an album parent are displayed together.
    #[test]
    fn consecutive_items_with_the_same_protocol_album_are_grouped() {
        let messages = vec![
            album_picture("one", Some("album-1"), "alice"),
            album_picture("two", Some("album-1"), "alice"),
            album_picture("three", Some("album-2"), "alice"),
        ];
        assert_eq!(album_run(&messages, 0).map(<[Message]>::len), Some(2));
        assert!(album_run(&messages, 2).is_none());
    }

    /// A protocol album splits at the local day boundary even when its identity stays the same.
    #[test]
    fn album_runs_stop_at_the_local_calendar_day_boundary() {
        let (_, midnight) = crate::util::day_bounds(jiff::civil::date(2026, 9, 20)).unwrap();
        let mut messages: Vec<_> = ["one", "two", "three", "four"]
            .iter()
            .map(|id| album_picture(id, Some("album-1"), "alice"))
            .collect();
        for (message, offset) in messages.iter_mut().zip([-2, -1, 1, 2]) {
            message.timestamp = midnight + offset;
        }
        assert_eq!(album_run(&messages, 0).map(<[Message]>::len), Some(2));
        assert_eq!(album_run(&messages, 2).map(<[Message]>::len), Some(2));
        assert!(album_run(&messages[1..3], 0).is_none());
    }

    /// Checks that grouping never combines unrelated pictures or messages from different senders.
    #[test]
    fn unrelated_or_different_sender_pictures_are_not_grouped() {
        let unrelated = vec![
            album_picture("one", None, "alice"),
            album_picture("two", None, "alice"),
        ];
        assert!(album_run(&unrelated, 0).is_none());
        let senders = vec![
            album_picture("one", Some("album-1"), "alice"),
            album_picture("two", Some("album-1"), "bob"),
        ];
        assert!(album_run(&senders, 0).is_none());
    }

    #[test]
    fn picture_placeholder_matches_decoded_dimensions() {
        for limit in [200.0, PICTURE_WIDTH] {
            for (width, height) in [(900, 1200), (600, 1600), (1600, 900)] {
                assert_eq!(
                    frame_size(
                        &media(Some(width), Some(height)),
                        None,
                        limit,
                        PICTURE_HEIGHT
                    ),
                    fit_picture(width as f32, height as f32, limit, PICTURE_HEIGHT),
                    "decoding a {width}x{height} photo must not shift the transcript"
                );
            }
        }
    }

    #[test]
    fn reaction_affordance_action_targets_the_message_it_belongs_to() {
        let action = open_reaction_picker_action("chat@example", "message-42");
        assert!(matches!(
            action,
            Action::OpenReactionPicker { chat, message, beside_menu: false }
                if chat == "chat@example" && message == "message-42"
        ));
    }

    #[test]
    fn reaction_button_label_names_whose_message_it_reacts_to() {
        assert_eq!(reaction_button_label(true, "Ada"), "React to your message");
        assert_eq!(
            reaction_button_label(false, "Ada"),
            "React to Ada's message"
        );
    }

    #[test]
    fn reaction_affordance_sits_beside_the_bubble_without_clipping() {
        let bounds = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 300.0));
        let incoming = Rect::from_min_max(pos2(20.0, 20.0), pos2(140.0, 80.0));
        let outgoing = Rect::from_min_max(pos2(260.0, 20.0), pos2(380.0, 80.0));

        let incoming_button = reaction_affordance_rect(incoming, bounds, false);
        let outgoing_button = reaction_affordance_rect(outgoing, bounds, true);

        assert!(incoming_button.left() > incoming.right());
        assert!(outgoing_button.right() < outgoing.left());
        assert!(bounds.contains_rect(incoming_button));
        assert!(bounds.contains_rect(outgoing_button));

        let edge = Rect::from_min_max(pos2(360.0, 260.0), pos2(398.0, 298.0));
        assert!(bounds.contains_rect(reaction_affordance_rect(edge, bounds, false)));
    }

    #[test]
    fn reaction_affordance_stays_visible_while_crossing_to_its_button() {
        let bubble = Rect::from_min_max(pos2(20.0, 20.0), pos2(140.0, 80.0));
        let button = Rect::from_min_max(pos2(146.0, 24.0), pos2(172.0, 50.0));

        assert!(reaction_affordance_visible(
            Some(bubble.center()),
            bubble,
            button
        ));
        assert!(reaction_affordance_visible(
            Some(button.center()),
            bubble,
            button
        ));
        assert!(!reaction_affordance_visible(
            Some(pos2(300.0, 200.0)),
            bubble,
            button
        ));
        assert!(!reaction_affordance_visible(None, bubble, button));
    }

    /// One pinned row, as the archive hands it over.
    fn pinned(chat: &str, id: &str) -> crate::archive::Pinned {
        crate::archive::Pinned {
            chat: chat.to_owned(),
            id: id.to_owned(),
            pinned_at: 1,
            expires_at: i64::MAX,
            text: format!("message {id}"),
            from_me: false,
            sent_at: 1,
            pinner: crate::archive::Pinner {
                by_me: true,
                sender: String::new(),
            },
        }
    }

    #[test]
    fn a_pin_notice_names_who_pinned_the_message() {
        let names = |id: &str, _: Option<&str>| id.split('@').next().unwrap_or(id).to_owned();
        let mut row = pinned("1@s.whatsapp.net", "m1");
        assert_eq!(
            pin_notice_label(crate::i18n::Locale::English, &row, &names),
            "You pinned a message"
        );

        row.pinner = crate::archive::Pinner {
            by_me: false,
            sender: "bob@s.whatsapp.net".to_owned(),
        };
        assert_eq!(
            pin_notice_label(crate::i18n::Locale::English, &row, &names),
            "bob pinned a message"
        );

        // An archive that does not say who pinned it still shows the pin.
        row.pinner.sender.clear();
        assert_eq!(
            pin_notice_label(crate::i18n::Locale::English, &row, &names),
            "A message was pinned"
        );
    }

    #[test]
    fn an_expired_pin_leaves_the_line_under_the_header() {
        let mut gone = pinned("1@s.whatsapp.net", "m2");
        gone.expires_at = 1_000;
        let mut live = pinned("1@s.whatsapp.net", "m1");
        live.expires_at = 2_000;

        let rows = live_pins(&[gone, live.clone()], 1_500);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "m1");
        assert!(
            live_pins(&[live], 2_000).is_empty(),
            "the moment it runs out, it leaves"
        );
    }

    #[test]
    fn an_open_pin_asks_for_a_frame_when_it_expires() {
        let directory = tempfile::tempdir().unwrap();
        let (mut app, _) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        let chat = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
        let mut row = pinned(&chat.id, "m1");
        row.expires_at = crate::util::now() + 30;
        app.chat_pins.insert(chat.id.clone(), vec![row]);
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            pin_banner(&mut app, ui, &chat, false);
        });
        output.textures_delta.clear();
        let delay = output
            .viewport_output
            .values()
            .map(|viewport| viewport.repaint_delay)
            .min()
            .unwrap_or(std::time::Duration::MAX);
        assert!(
            delay.as_secs() <= 31,
            "the banner wakes when the pin runs out"
        );
    }

    #[test]
    fn a_pin_notice_sits_above_the_message_that_followed_its_pin() {
        // `chat_pins` hands the newest pin over first. A pin at 100 and one at
        // 500 belong above the messages at 200 and 600, one each.
        let mut newest_first = vec![
            pinned("1@s.whatsapp.net", "c"),
            pinned("1@s.whatsapp.net", "a"),
        ];
        newest_first[0].pinned_at = 500;
        newest_first[1].pinned_at = 100;

        let ordered = pin_notices_in_time_order(&newest_first);
        assert_eq!(
            ordered.iter().map(|row| row.pinned_at).collect::<Vec<_>>(),
            [100, 500],
            "the list goes back into time order before it is placed"
        );
        assert_eq!(notices_above(&ordered[..], 200), 1, "one notice above 200");
        assert_eq!(notices_above(&ordered[1..], 600), 1, "and one above 600");

        // Handed over unsorted, both would pile above the later message, which
        // is the bug this keeps out.
        assert_eq!(notices_above(&newest_first[..], 200), 0);
    }

    #[test]
    fn the_pin_line_shows_the_newest_pin_and_a_click_walks_the_rest() {
        let rows = vec![
            pinned("1@s.whatsapp.net", "newest"),
            pinned("1@s.whatsapp.net", "middle"),
            pinned("1@s.whatsapp.net", "oldest"),
        ];
        // Nothing shown yet, or the shown pin gone: the newest.
        assert_eq!(shown_pin(&rows, None), 0);
        assert_eq!(shown_pin(&rows, Some("unpinned")), 0);
        assert_eq!(shown_pin(&rows, Some("middle")), 1);
        // Each click moves on to the next older pin and wraps to the newest.
        assert_eq!(next_pin(3, 0), 1);
        assert_eq!(next_pin(3, 1), 2);
        assert_eq!(next_pin(3, 2), 0);
        // One pin is its own next pin.
        assert_eq!(next_pin(1, 0), 0);
    }

    #[test]
    fn the_pin_arrows_stop_at_the_oldest_and_newest_pins() {
        assert_eq!(stepped_pin(3, 0, PinStep::Older), Some(1));
        assert_eq!(stepped_pin(3, 1, PinStep::Older), Some(2));
        assert_eq!(stepped_pin(3, 2, PinStep::Older), None);
        assert_eq!(stepped_pin(3, 2, PinStep::Newer), Some(1));
        assert_eq!(stepped_pin(3, 0, PinStep::Newer), None);
        assert_eq!(stepped_pin(1, 0, PinStep::Older), None);
        assert_eq!(stepped_pin(0, 0, PinStep::Newer), None);
    }

    #[test]
    fn the_pin_bar_has_a_segment_per_pin_inside_the_line() {
        for count in 1..=3 {
            let segments = pin_bar_segments(10.0, 28.0, count);
            assert_eq!(segments.len(), count);
            assert!((segments[0].0 - 10.0).abs() < 0.01);
            assert!((segments[count - 1].1 - 38.0).abs() < 0.01, "{segments:?}");
            for pair in segments.windows(2) {
                assert!(pair[1].0 > pair[0].1, "segments do not touch: {segments:?}");
            }
        }
    }

    #[test]
    fn a_click_on_the_pin_line_opens_the_pin_and_shows_the_next() {
        let directory = tempfile::tempdir().unwrap();
        let (mut app, _) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        let chat = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
        app.chat_pins.insert(
            chat.id.clone(),
            vec![pinned(&chat.id, "newest"), pinned(&chat.id, "older")],
        );
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 400.0));
        // Clicks a second apart, so none of them counts as a double click.
        let clock = std::cell::Cell::new(0.0);
        let frame = |events: Vec<egui::Event>, app: &mut App, step: f64| {
            clock.set(clock.get() + step);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(clock.get()),
                    events,
                    ..Default::default()
                },
                |ui| pin_banner(app, ui, &chat, false),
            );
            output.textures_delta.clear();
        };
        let at = pos2(300.0, PIN_ROW_HEIGHT / 2.0);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // The line has to be laid out once before it can take a click.
        frame(vec![egui::Event::PointerMoved(at)], &mut app, 1.0);
        let mut opened = Vec::new();
        for _ in 0..3 {
            frame(
                vec![egui::Event::PointerMoved(at), press(true)],
                &mut app,
                1.0,
            );
            frame(vec![press(false)], &mut app, 0.05);
            for action in app.actions.drain(..) {
                if let Action::OpenPinned { message, .. } = action {
                    opened.push(message);
                }
            }
        }
        assert_eq!(opened, ["newest", "older", "newest"]);
    }

    #[test]
    fn the_footer_takes_a_slot_only_for_the_marks_on_the_bubble() {
        let ctx = egui::Context::default();
        let mut clock = 0.0;
        let mut plain = 0.0;
        let mut pinned = 0.0;
        let mut both = 0.0;
        let mut pin_slot = 0.0;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 200.0))),
                ..Default::default()
            },
            |ui| {
                let message = crate::archive::tests::message("1@s.whatsapp.net", "m1", 0, false);
                clock = clock_width(ui, &message);
                plain = footer_width(ui, &message, false, false);
                pinned = footer_width(ui, &message, false, true);
                both = footer_width(ui, &message, true, true);
                pin_slot = pin_mark_slot(ui);
            },
        );
        output.textures_delta.clear();
        // Measured against the clock the reader's own format produces, not a
        // number that only holds on a 24-hour one: the same footer is a third
        // wider where the system shows "12:00 AM".
        assert!(
            (plain - clock).abs() < 0.01,
            "a message without a mark is just the clock, {plain} vs {clock}"
        );
        // The pin's slot holds its mark and the word beside it.
        assert!(pin_slot > FOOTER_MARK_SLOT);
        assert!(
            (pinned - clock - pin_slot).abs() < 0.5,
            "a pin takes its slot, {pinned} vs {clock}"
        );
        assert!(
            (both - clock - FOOTER_MARK_SLOT - pin_slot).abs() < 0.5,
            "a star and a pin take a slot each, {both} vs {clock}"
        );
    }

    #[test]
    fn the_footer_paints_a_pin_mark_when_the_message_is_pinned() {
        let ctx = egui::Context::default();
        with_still_view(|view| {
            let shapes = |pinned: bool| {
                let message = crate::archive::tests::message("1@s.whatsapp.net", "m1", 0, false);
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(400.0, 200.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        footer(ui, view, &message, None, false, pinned, &mut Vec::new());
                    },
                );
                output.textures_delta.clear();
                output.shapes
            };
            let pinned = shapes(true);
            assert_eq!(
                pinned.len(),
                shapes(false).len() + 2,
                "a pinned message paints its mark and a word"
            );
            assert!(
                pinned.iter().any(|shape| matches!(&shape.shape,
                    egui::Shape::Text(text) if text.galley.text() == PINNED_WORD)),
                "the word says it is pinned"
            );
        });
    }

    #[test]
    fn picture_frames_keep_their_shape_within_the_limit() {
        let landscape = frame_size(&media(Some(1600), Some(1200)), None, 340.0, PICTURE_HEIGHT);
        assert!((landscape.x - 340.0).abs() < 0.01);
        assert!((landscape.y - 255.0).abs() < 0.01);
        let tall = frame_size(&media(Some(600), Some(1200)), None, 340.0, PICTURE_HEIGHT);
        assert!(tall.y > 340.0 && tall.y <= PICTURE_HEIGHT);
        let exact = fit_picture(900.0, 1600.0, PICTURE_WIDTH, PICTURE_HEIGHT);
        assert!((exact.y - PICTURE_HEIGHT).abs() < 0.01);
        assert!(exact.x < PICTURE_WIDTH);
        let unknown = frame_size(&media(None, None), Some((16, 9)), 340.0, PICTURE_HEIGHT);
        assert!(unknown.x > unknown.y);
        let tiny = frame_size(&media(Some(40), Some(40)), None, 340.0, PICTURE_HEIGHT);
        assert!(tiny.x >= 120.0);
    }

    #[test]
    fn the_footer_reserves_a_slot_only_when_the_message_is_starred() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut clock = 0.0;
        let mut incoming = 0.0;
        let mut starred = 0.0;
        let mut own = 0.0;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 200.0))),
                ..Default::default()
            },
            |ui| {
                let from_them = crate::archive::tests::message("1@s.whatsapp.net", "m1", 0, false);
                let from_me = crate::archive::tests::message("1@s.whatsapp.net", "m1", 0, true);
                clock = clock_width(ui, &from_them);
                incoming = footer_width(ui, &from_them, false, false);
                starred = footer_width(ui, &from_them, true, false);
                own = footer_width(ui, &from_me, false, false);
            },
        );
        output.textures_delta.clear();
        // Measured against the clock the reader's own format produces, not a
        // number that only holds on a 24-hour one: the same footer is a third
        // wider where the system shows "12:00 AM".
        assert!(
            (incoming - clock).abs() < 0.01,
            "a plain incoming footer is just the clock, {incoming} vs {clock}"
        );
        assert!(
            (starred - clock - FOOTER_MARK_SLOT).abs() < 0.5,
            "a star adds one mark slot, {starred} vs {clock}"
        );
        assert!(
            (own - incoming - 19.0).abs() < 0.5,
            "our own messages add the delivery ticks, {own} vs {incoming}"
        );
    }

    /// Runs `check` with a still view of one plain chat, as a footer test
    /// needs one to paint into.
    pub(super) fn with_still_view(check: impl FnOnce(&View<'_>)) {
        let directory = tempfile::tempdir().unwrap();
        let (app, _events) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        let chat = Chat::new("1@s.whatsapp.net".into(), "Ada".into());
        let names_or = |id: &str, hint: Option<&str>| app.display_name_or(id, hint);
        let mention_names = |id: &str| app.mention_name(id);
        let avatars = HashMap::new();
        let keyboard_navigation = std::cell::Cell::new(false);
        let view = View {
            palette: Palette::dark(),
            chat_palette: Palette::dark(),
            locale: app.locale,
            chat: &chat,
            messages: &[],
            me: None,
            auto_download: app.settings.auto_download,
            connected: false,
            poll_voting: &app.poll_voting,
            interactive_pending: &app.interactive_sending,
            status_rows: None,
            anchor: None,
            open_menu: None,
            reaction: None,
            reaction_menu: false,
            reaction_emoji: &app.settings.reaction_emoji,
            keyboard_navigation: &keyboard_navigation,
            names_or: &names_or,
            mention_names: &mention_names,
            avatars: &avatars,
            contacts: &app.contacts,
            now: 0,
            animate: false,
            player: &app.player,
            voice_speed: app.settings.voice_speed,
            time_inside: app.settings.always_show_time,
            own_left: false,
            video: &app.video,
            account_receipts_off: false,
            copy_rows: Some(app.copy_rows.as_ref()),
            swipes: app.settings.swipes,
            rows: None,
            selecting: false,
            selected: &[],
            motion_playing: None,
            starred: None,
            pins: None,
            pin_notices: &[],
        };
        check(&view);
    }

    /// Settings' sample chat draws through the transcript's rows in every
    /// bubble style, inside its rect, and leaves the pointer as it found it.
    #[test]
    fn the_still_transcript_draws_inside_its_rect_in_every_bubble_style() {
        let directory = tempfile::tempdir().unwrap();
        let (mut app, _events) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        let chat = Chat::new("appearance-preview@g.us".into(), String::new());
        assert!(chat.is_group());
        let now = crate::util::now();
        let mut asked = crate::archive::tests::message(&chat.id, "asked", now - 600, false);
        asked.sender = "ava@s.whatsapp.net".into();
        asked.sender_name = Some("Ava".into());
        let mut reply = crate::archive::tests::message(&chat.id, "reply", now - 560, true);
        reply.sender = "me@s.whatsapp.net".into();
        reply.status = Delivery::Read;
        reply.quoted = Some(crate::model::Quoted {
            chat: None,
            id: asked.id.clone(),
            sender: asked.sender.clone(),
            sender_name: asked.sender_name.clone(),
            summary: "Hello".into(),
            labelled: Some(false),
            mentions: Vec::new(),
        });
        let messages = [asked, reply];
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let area = Rect::from_min_size(pos2(20.0, 30.0), vec2(360.0, 260.0));
        for style in [
            theme::BubbleStyle::WhatsApp,
            theme::BubbleStyle::Messages,
            theme::BubbleStyle::Nothing,
        ] {
            app.palette.bubbles = style;
            for _ in 0..2 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(400.0, 320.0),
                        )),
                        events: vec![egui::Event::PointerMoved(area.center())],
                        ..Default::default()
                    },
                    |ui| {
                        still_transcript(
                            ui,
                            &app,
                            area,
                            &chat,
                            &messages,
                            "me@s.whatsapp.net",
                            1.0,
                        );
                        assert_eq!(
                            ui.input(|input| input.pointer.latest_pos()),
                            Some(area.center()),
                            "the pointer comes back after the sample"
                        );
                    },
                );
                // Every row is clipped to the sample's rect.
                assert!(
                    output.shapes.iter().any(|clipped| {
                        clipped.clip_rect == area && !matches!(clipped.shape, egui::Shape::Noop)
                    }),
                    "{style:?} draws the sample"
                );
                // Textures the sample made are not painted here.
                output.textures_delta.clear();
            }
        }
    }

    #[test]
    fn the_footer_paints_a_star_mark_when_the_message_is_starred() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        with_still_view(|view| {
            let shapes = |starred: bool| {
                let message = crate::archive::tests::message("1@s.whatsapp.net", "m1", 0, false);
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(400.0, 200.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        footer(ui, view, &message, None, starred, false, &mut Vec::new());
                    },
                );
                output.textures_delta.clear();
                output.shapes.len()
            };
            assert_eq!(shapes(true), shapes(false) + 1, "a star paints one mark");
        });
    }

    #[test]
    fn a_picture_without_a_caption_paints_the_marks_it_carries() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        with_still_view(|view| {
            let shapes = |starred: bool, pinned: bool| {
                let message = crate::archive::tests::message("1@s.whatsapp.net", "m1", 0, false);
                let picture = Rect::from_min_size(egui::Pos2::ZERO, vec2(240.0, 180.0));
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(400.0, 200.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        footer_over_picture(
                            ui,
                            view,
                            &message,
                            picture,
                            starred,
                            pinned,
                            &mut Vec::new(),
                        );
                    },
                );
                output.textures_delta.clear();
                output.shapes.len()
            };
            assert_eq!(
                shapes(true, false),
                shapes(false, false) + 1,
                "a star on a picture paints one mark"
            );
            assert_eq!(
                shapes(false, true),
                shapes(false, false) + 2,
                "a pin on a picture paints its mark and word"
            );
            assert_eq!(
                shapes(true, true),
                shapes(false, false) + 3,
                "both marks on a picture paint both"
            );
        });
    }

    #[test]
    fn the_star_mark_tint_is_not_the_secondary() {
        let palette = Palette::dark();
        assert_ne!(theme::STAR, palette.secondary);
    }

    #[test]
    fn an_edited_bubble_keeps_its_size_until_the_text_outgrows_it() {
        // A short text keeps the body's drawn width, time beside it.
        let (width, inline) = inline_editor_width(40.0, 40.0, 110.0, 400.0, Some(50.0));
        assert_eq!(width, 110.0);
        assert!(inline);
        // Typing past it grows the bubble to the text and the time.
        let (width, inline) = inline_editor_width(150.0, 150.0, 110.0, 400.0, Some(50.0));
        assert_eq!(width, 150.0 + 8.0 + 50.0);
        assert!(inline);
        // Never past the widest bubble; the time moves under a full line.
        let (width, inline) = inline_editor_width(398.0, 398.0, 110.0, 400.0, Some(50.0));
        assert_eq!(width, 398.0);
        assert!(!inline);
        let (width, _) = inline_editor_width(420.0, 420.0, 110.0, 400.0, Some(50.0));
        assert_eq!(width, 400.0);
    }

    #[test]
    fn an_edit_opens_at_the_size_the_bubble_was_drawn() {
        // As `rich_body` sizes a line with the time beside it, and one with
        // the time on a row of its own: the first frame of the edit matches.
        let body = 40.0 + 8.0 + 50.0;
        assert_eq!(
            inline_editor_width(40.0, 40.0, body, 400.0, Some(50.0)),
            (body, true)
        );
        assert_eq!(
            inline_editor_width(360.0, 360.0, 360.0, 400.0, Some(50.0)),
            (360.0, false)
        );
        assert_eq!(
            inline_editor_width(380.0, 120.0, 380.0, 400.0, None),
            (380.0, false)
        );
    }

    /// Editing a sent message in its bubble draws the editor at the bubble's
    /// own size, on the layer above the scrim the rest of the chat recedes
    /// under, and Escape puts the row back once the scrim has faded.
    #[test]
    fn an_edit_in_place_keeps_its_bubble_and_lifts_it_over_the_chat() {
        let root = tempfile::tempdir().unwrap();
        // Measured in the WhatsApp look with Glass at Solid, where the time
        // sits in the bubble and the composer is not a pane of glass.
        crate::backdrop::set_glass(1.0);
        let mut app = crate::app::App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings {
                chat_theme: crate::chat_themes::ChatTheme::WhatsApp,
                ..crate::settings::Settings::default()
            },
        )
        .0;
        app.link = crate::backend::LinkStatus::Connected;
        app.window_focused = true;
        let chat = crate::model::Chat::new("123@s.whatsapp.net".into(), "Alice".into());
        app.chats.push(chat.clone());
        app.open_chat = Some(chat.id.clone());
        app.scroll_to_bottom = true;
        let now = crate::util::now();
        let text = "see you at the station";
        let mut conversation = crate::app::Conversation::default();
        conversation.messages.push(sample_message(
            &chat.id,
            "theirs",
            "where are you",
            now - 60,
        ));
        let mut own = sample_message(&chat.id, "own", text, now);
        own.from_me = true;
        conversation.messages.push(own);
        conversation.complete = true;
        app.conversations.insert(chat.id.clone(), conversation);

        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut time = 0.0;
        let mut frame = |app: &mut crate::app::App, events: Vec<egui::Event>| {
            time += 1.0 / 60.0;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| show(app, ui),
            );
            output.textures_delta.clear();
        };
        for _ in 0..8 {
            frame(&mut app, Vec::new());
        }
        let bubble = bubble_id(&chat.id, "own");
        let rect = || {
            ctx.data(|data| data.get_temp::<Rect>(bubble.with("rect")))
                .expect("the bubble was drawn")
        };
        let shown = rect();
        let body = ctx
            .data(|data| data.get_temp::<Rect>(bubble.with("body")))
            .expect("the body was drawn");
        // What a double-click on it does.
        let slot = inline_edit_slot(&chat.id);
        ctx.data_mut(|data| {
            data.insert_temp(slot, ("own".to_owned(), text.to_owned()));
            data.insert_temp(slot.with("size"), body.size());
        });
        frame(&mut app, Vec::new());
        let editing = rect();
        assert!(
            (editing.min - shown.min).length() < 0.01
                && (editing.size() - shown.size()).length() < 0.01,
            "the bubble keeps its place and size: {shown:?} became {editing:?}"
        );
        let (_, lifted) = edit_focus_layers(&chat.id);
        let editor = bubble.with("inline-editor");
        assert_eq!(
            ctx.read_response(editor).map(|response| response.layer_id),
            Some(lifted),
            "the editor is drawn above the scrim"
        );
        assert_eq!(
            ctx.data(|data| data.get_temp::<String>(slot.with("focus"))),
            Some("own".to_owned())
        );
        frame(&mut app, Vec::new());
        assert!(ctx.memory(|memory| memory.has_focus(editor)));
        // The label and the row stand together on the scrim, with nothing
        // between, so a panel opened over the chat covers them all.
        let (scrim, _) = edit_focus_layers(&chat.id);
        let label = egui::LayerId::new(scrim.order, editor.with("label"));
        let layers: Vec<_> = ctx.memory(|memory| memory.layer_ids().collect());
        let place = |layer| {
            let found = layers.iter().position(|found| *found == layer);
            found.expect("the edit's layers are drawn")
        };
        let mut above = [place(lifted) - place(scrim), place(label) - place(scrim)];
        above.sort_unstable();
        assert_eq!(above, [1, 2]);
        frame(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(
            ctx.data(|data| data.get_temp::<(String, String)>(slot))
                .is_none(),
            "Escape ends the edit"
        );
        for _ in 0..30 {
            frame(&mut app, Vec::new());
        }
        assert_eq!(
            ctx.data(|data| data.get_temp::<String>(slot.with("focus"))),
            None,
            "the scrim has gone"
        );
        assert!(
            ctx.read_response(bubble.with("body-text"))
                .is_some_and(|response| response.layer_id != lifted),
            "the row is back on the transcript"
        );
    }

    #[test]
    fn a_failed_footer_reserves_room_for_its_label() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut message = Message {
            id: "fixture".into(),
            chat: "1@s.whatsapp.net".into(),
            sender: "me@s.whatsapp.net".into(),
            sender_name: None,
            from_me: true,
            timestamp: 1000,
            content: Content::text("Fixture"),
            status: Delivery::Sent,
            delivered_at: None,
            read_at: None,
            quoted: None,
            reactions: Vec::new(),
            history_order: None,
            edited: false,
            mentions: Vec::new(),
            forwarded: false,
            thumbnail: None,
        };
        let mut widths = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            widths.push(footer_width(ui, &message, false, false));
            message.status = Delivery::Failed;
            widths.push(footer_width(ui, &message, false, false));
            // Only our own messages can fail to send. A sent one shows its
            // clock alone, as an incoming one does: no ticks, no word.
            message.from_me = false;
            widths.push(footer_width(ui, &message, false, false));
        });
        output.textures_delta.clear();
        assert!(widths[1] > widths[0] + 30.0, "{widths:?}");
        assert_eq!(widths[2], widths[0]);
    }

    #[test]
    fn a_bubble_narrower_than_its_time_row_lets_the_row_reach_left() {
        let bounds = egui::Rangef::new(0.0, 600.0);
        let wide = egui::Rangef::new(300.0, 500.0);
        assert_eq!(widen_to(wide, 60.0, bounds), wide, "a wide bubble is kept");
        let short = egui::Rangef::new(464.0, 500.0);
        let row = widen_to(short, 60.0, bounds);
        assert_eq!(row.max, 500.0, "still ends at the bubble's right edge");
        assert_eq!(row.span(), 60.0);
        let at_edge = egui::Rangef::new(0.0, 36.0);
        let row = widen_to(at_edge, 60.0, bounds);
        assert_eq!((row.min, row.max), (0.0, 60.0), "never past the view");
    }

    #[test]
    fn only_the_newest_message_after_a_pause_says_its_time_below() {
        // A line above the first message loaded, and after a long pause.
        assert!(time_line_above(None, 1_000));
        assert!(time_line_above(Some(0), TIME_LINE_GAP));
        assert!(!time_line_above(Some(0), TIME_LINE_GAP - 1));
        // Back to back, the newest says nothing.
        assert!(!says_time_below(
            true,
            Some(1_000),
            1_000 + TIME_RUN_GAP - 1
        ));
        // After a short pause the newest says its time, an older one never.
        assert!(says_time_below(true, Some(1_000), 1_000 + TIME_RUN_GAP));
        assert!(!says_time_below(false, Some(1_000), 1_000 + TIME_RUN_GAP));
        // Under a time line, the line says it.
        assert!(!says_time_below(true, Some(1_000), 1_000 + TIME_LINE_GAP));
        assert!(!says_time_below(true, None, 1_000));
    }

    fn one_frame(ctx: &egui::Context, draw: impl FnMut(&mut egui::Ui)) {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 400.0))),
                ..Default::default()
            },
            draw,
        );
        output.textures_delta.clear();
    }

    /// The typing bubble stands as tall as the one-line message it turns
    /// into, in every style, even in a row taller than itself.
    #[test]
    fn the_typing_bubble_is_as_tall_as_a_one_line_message() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        with_still_view(|view| {
            for style in [
                theme::BubbleStyle::WhatsApp,
                theme::BubbleStyle::Messages,
                theme::BubbleStyle::Nothing,
            ] {
                let mut palette = Palette::dark();
                palette.bubbles = style;
                let view = View {
                    palette,
                    chat_palette: palette,
                    time_inside: false,
                    ..*view
                };
                let message = crate::archive::tests::message("1@s.whatsapp.net", "m1", 0, false);
                let mut message_height = 0.0;
                one_frame(&ctx, |ui| {
                    message_height = bubble_frame(
                        ui,
                        &view,
                        &message,
                        None,
                        false,
                        false,
                        true,
                        true,
                        400.0,
                        &mut Vec::new(),
                    )
                    .rect
                    .height();
                });
                one_frame(&ctx, |ui| {
                    ui.allocate_ui_with_layout(
                        vec2(200.0, 60.0),
                        Layout::left_to_right(Align::Center),
                        |ui| typing_bubble(ui, &view),
                    );
                });
                let typing = ctx
                    .data(|data| data.get_temp::<TypingSeen>(typing_bubble_id(&view.chat.id)))
                    .expect("the typing bubble was drawn")
                    .rect;
                assert!(
                    (typing.height() - message_height).abs() < 0.5,
                    "{style:?}: typing {} against a message's {message_height}",
                    typing.height()
                );
            }
        });
    }

    /// A deleted message keeps its time beside its words, on one line, so
    /// its bubble is no taller than a one-line message's.
    #[test]
    fn a_deleted_message_is_one_line_tall() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        with_still_view(|view| {
            // With the time beside the words, as "Always show time" has it.
            let view = &View {
                time_inside: true,
                ..*view
            };
            let mut message = crate::archive::tests::message("1@s.whatsapp.net", "gone", 0, true);
            message.content = Content::Revoked;
            let mut height = 0.0;
            let mut line = 0.0;
            one_frame(&ctx, |ui| {
                line = one_line_bubble_height(ui, &view.palette);
                height = bubble_frame(
                    ui,
                    view,
                    &message,
                    None,
                    false,
                    false,
                    true,
                    true,
                    400.0,
                    &mut Vec::new(),
                )
                .rect
                .height();
            });
            assert!(height <= line + 0.5, "{height} against one line's {line}");
        });
    }

    #[test]
    fn visible_stickers_download_automatically_with_the_attachment_setting_off() {
        let mut sticker = media(Some(180), Some(180));
        assert!(auto_download_allowed(&sticker, true, false));
        assert!(!auto_download_allowed(&sticker, false, false));
        sticker.size = crate::model::ATTACHMENT_DOWNLOAD_LIMIT + 1;
        assert!(!auto_download_allowed(&sticker, true, false));
    }

    /// The typing dots animate at a fixed rate, not every frame of a
    /// high-refresh display (#1149).
    #[test]
    fn typing_dots_repaint_at_a_fixed_rate() {
        let ctx = crate::motion::tests::reading(false);
        let palette = crate::theme::Palette::dark();
        let mut output = ctx.run_ui(
            egui::RawInput {
                predicted_dt: 1.0 / 144.0,
                ..Default::default()
            },
            |ui| typing_dots(ui, &palette),
        );
        output.textures_delta.clear();
        let delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        assert!(
            delay.abs_diff(crate::motion::LOOP_FRAME) < std::time::Duration::from_millis(1),
            "{delay:?}"
        );
    }

    /// With a screen reader attached the dots ask for a frame a step later,
    /// and each stepped frame draws exactly what an every-frame one would at
    /// that moment, so the wave keeps its speed and only skips frames.
    #[test]
    fn typing_dots_step_with_a_screen_reader_and_keep_their_phase() {
        let palette = crate::theme::Palette::dark();
        let draw = |reader: bool, time: f64| {
            let ctx = crate::motion::tests::reading(reader);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ui| typing_dots(ui, &palette),
            );
            output.textures_delta.clear();
            let delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            let dots: Vec<_> = output
                .shapes
                .into_iter()
                .filter_map(|clipped| match clipped.shape {
                    egui::Shape::Circle(circle) => Some((circle.center, circle.fill)),
                    _ => None,
                })
                .collect();
            (delay, dots)
        };
        let mut seen = Vec::new();
        for step in 0..12 {
            let time = 5.0 + f64::from(step) * 0.1;
            let (plain_delay, plain) = draw(false, time);
            let (stepped_delay, stepped) = draw(true, time);
            assert!(
                plain_delay.abs_diff(crate::motion::LOOP_FRAME)
                    < std::time::Duration::from_millis(1),
                "{plain_delay:?}"
            );
            assert!(
                stepped_delay > std::time::Duration::from_millis(75)
                    && stepped_delay <= crate::motion::STEP,
                "{stepped_delay:?}"
            );
            assert_eq!(stepped.len(), 3);
            assert_eq!(plain, stepped, "at {time}");
            seen.push(format!("{stepped:?}"));
        }
        // Over one 1.2 s wave the steps show it moving: only while all three
        // dots rest at the bottom do two steps look alike.
        seen.sort();
        seen.dedup();
        assert!(seen.len() >= 9, "{} different steps", seen.len());
    }

    #[test]
    fn composer_triggers_only_start_at_word_boundaries() {
        assert_eq!(standalone_trigger(":", 1, ':'), Some(0));
        assert_eq!(standalone_trigger("hello :", 7, ':'), Some(6));
        assert_eq!(standalone_trigger("hello @", 7, '@'), Some(6));
        assert_eq!(standalone_trigger("19:30", 3, ':'), None);
        assert_eq!(standalone_trigger("mail@example.com", 5, '@'), None);
    }

    #[test]
    fn another_mention_trigger_starts_only_after_a_space() {
        assert_eq!(mention_trigger_at("/", 1, '/'), Some(0));
        assert_eq!(mention_trigger_at("hi /", 4, '/'), Some(3));
        assert_eq!(mention_trigger_at("hi\n+", 4, '+'), Some(3));
        assert_eq!(mention_trigger_at("http:/", 6, '/'), None);
        assert_eq!(mention_trigger_at("(#", 2, '#'), None);
        assert_eq!(mention_trigger_at("a/", 2, '/'), None);
        // `@` keeps its own rule: punctuation before it is fine.
        assert_eq!(mention_trigger_at("(@", 2, '@'), Some(1));
        assert_eq!(mention_trigger_at("mail@", 5, '@'), None);
    }

    #[test]
    fn a_mention_query_runs_from_any_trigger() {
        assert_eq!(active_mention("hi /ad", Some(3), 6), Some((6, "ad")));
        assert_eq!(active_mention("hi #Ada L", Some(3), 9), Some((9, "Ada L")));
    }

    #[test]
    fn mention_query_runs_from_the_at_to_the_cursor() {
        assert_eq!(active_mention("hello @mi", Some(6), 9), Some((9, "mi")));
        assert_eq!(active_mention("hello @mi\n", Some(6), 10), None);
        assert_eq!(active_mention("hello @mi", Some(99), 9), None);
    }

    #[test]
    fn emoji_query_ends_at_spaces_and_punctuation() {
        assert_eq!(active_emoji("hello :gri", Some(6), 10), Some((10, "gri")));
        assert_eq!(
            active_emoji("hello :gri_ning", Some(6), 15),
            Some((15, "gri_ning"))
        );
        assert_eq!(active_emoji("hello :gri ", Some(6), 11), None);
        assert_eq!(active_emoji("hello :gri!", Some(6), 11), None);
        assert_eq!(active_emoji("hello gri", Some(6), 9), None);
    }

    #[test]
    fn emoji_shortcodes_rank_ahead_of_name_matches() {
        let grinning = emojis::get("😀").expect("known emoji");
        assert_eq!(emoji_match_score(grinning, "grinning"), Some(0));
        assert_eq!(emoji_match_score(grinning, "grin"), Some(1));
        assert_eq!(emoji_match_score(grinning, "face"), Some(3));
        assert_eq!(emoji_match_score(grinning, "rocket"), None);
    }

    #[test]
    fn completion_offers_skin_tone_capable_emoji() {
        let directory = tempfile::tempdir().unwrap();
        let (app, _events) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        let offers = |query: &str, emoji: &str| {
            emoji_candidates(&app, query)
                .iter()
                .any(|suggestion| suggestion.emoji == emoji)
        };
        assert!(offers("pregnant", "🤰"));
        assert!(offers("thumbsup", "👍"));
    }
}

#[cfg(test)]
mod reaction_tests {
    use super::tests::{media, with_still_view};
    use super::*;

    #[test]
    fn reaction_change_needs_an_earlier_tally() {
        let one = vec![("👍".to_owned(), 1)];
        let two = vec![("👍".to_owned(), 2)];
        assert_eq!(reaction_change(None, &one), ReactionChange::None);
        assert_eq!(reaction_change(Some(&one), &one), ReactionChange::None);
        assert_eq!(reaction_change(Some(&one), &two), ReactionChange::Changed);
        assert_eq!(reaction_change(Some(&[]), &one), ReactionChange::Arrived);
    }

    #[test]
    fn earlier_state_counts_only_from_the_frame_before() {
        assert_eq!(seen_last_frame(Some((9, 'a')), 10), Some('a'));
        assert_eq!(seen_last_frame(Some((10, 'a')), 10), Some('a'));
        assert_eq!(seen_last_frame(Some((5, 'a')), 10), None);
        assert_eq!(seen_last_frame::<char>(None, 10), None);
    }

    #[test]
    fn first_reaction_and_own_pick_are_live_changes() {
        let none: Vec<(String, u32)> = Vec::new();
        let mine = vec![("❤️".to_owned(), 1)];
        // A message drawn with no pill, then our pick landing, pops.
        assert_eq!(reaction_change(Some(&none), &mine), ReactionChange::Arrived);
        // A tally last drawn long ago is not a live change.
        let stale = seen_last_frame(Some((1, none.clone())), 100);
        assert_eq!(
            reaction_change(stale.as_deref(), &mine),
            ReactionChange::None
        );
    }

    #[test]
    fn status_advance_is_silent_on_first_sight_and_failure() {
        assert!(!status_advanced(None, Delivery::Sent));
        assert!(status_advanced(Some(Delivery::Pending), Delivery::Sent));
        assert!(status_advanced(Some(Delivery::Delivered), Delivery::Read));
        assert!(!status_advanced(Some(Delivery::Sent), Delivery::Sent));
        assert!(!status_advanced(Some(Delivery::Pending), Delivery::Failed));
    }

    #[test]
    fn status_words_name_the_time_only_when_a_state_came_late() {
        use crate::i18n::Locale::English;
        let mut message = crate::archive::tests::message("1@s.whatsapp.net", "m1", 1_000, true);
        let text = |message: &Message, shown, _now: i64| status_text(English, message, shown);
        // Back to back: the word alone, whatever the clock says.
        message.delivered_at = Some(1_000 + 60);
        message.read_at = Some(1_000 + STATUS_STAMP_AFTER);
        assert_eq!(
            text(&message, Delivery::Delivered, 2_000).as_deref(),
            Some("Delivered")
        );
        assert_eq!(
            text(&message, Delivery::Read, 2_000).as_deref(),
            Some("Read")
        );
        // Later than five minutes: the word, a bullet and the time.
        message.delivered_at = Some(1_000 + STATUS_STAMP_AFTER + 1);
        message.read_at = Some(1_000 + 3_600);
        let late = |status, at: i64| {
            format!(
                "{} • {}",
                status_word(English, status).unwrap(),
                crate::util::clock(at)
            )
        };
        assert_eq!(
            text(&message, Delivery::Delivered, 9_999).as_deref(),
            Some(late(Delivery::Delivered, 1_000 + STATUS_STAMP_AFTER + 1).as_str())
        );
        assert_eq!(
            text(&message, Delivery::Read, 9_999).as_deref(),
            Some(late(Delivery::Read, 1_000 + 3_600).as_str())
        );
        // Sent says nothing, however long ago; nor do sending, failed, and
        // other people's messages.
        assert_eq!(text(&message, Delivery::Sent, 1_010), None);
        assert_eq!(
            text(&message, Delivery::Sent, 1_000 + STATUS_STAMP_AFTER + 1),
            None
        );
        assert_eq!(text(&message, Delivery::Pending, 1_010), None);
        assert_eq!(text(&message, Delivery::Failed, 1_010), None);
        message.from_me = false;
        assert_eq!(text(&message, Delivery::Read, 1_010), None);
    }

    #[test]
    fn a_state_is_said_once_under_the_newest_message_that_reached_it() {
        use crate::model::ChatKind::Direct;
        let ours = |id: &str, status| {
            let mut message = crate::archive::tests::message("1@s.whatsapp.net", id, 0, true);
            message.status = status;
            message
        };
        let ids = |messages: &[Message]| {
            let mut rows: Vec<String> = status_rows(messages, Direct, false, 1_000, false)
                .into_iter()
                .collect();
            rows.sort();
            rows
        };
        // All delivered: only the newest says so.
        let all = [
            ours("a", Delivery::Delivered),
            ours("b", Delivery::Delivered),
        ];
        assert_eq!(ids(&all), ["b"]);
        // The newest only sent: it says nothing, and the one before it keeps
        // "Delivered".
        let behind = [
            ours("a", Delivery::Delivered),
            ours("b", Delivery::Delivered),
            ours("c", Delivery::Sent),
        ];
        assert_eq!(ids(&behind), ["b"]);
        // Read further up, delivered at the end: each says its own once.
        let mixed = [
            ours("a", Delivery::Read),
            ours("b", Delivery::Read),
            ours("c", Delivery::Delivered),
        ];
        assert_eq!(ids(&mixed), ["b", "c"]);
        // A newer read message covers an older delivered one.
        let covered = [ours("a", Delivery::Delivered), ours("b", Delivery::Read)];
        assert_eq!(ids(&covered), ["b"]);
        // Read receipts off in a DM: read shows as delivered.
        let hidden = [ours("a", Delivery::Read), ours("b", Delivery::Delivered)];
        let mut rows: Vec<String> = status_rows(&hidden, Direct, true, 1_000, false)
            .into_iter()
            .collect();
        rows.sort();
        assert_eq!(rows, ["b"]);
        // Just sent: the older word gives way at once, and comes back if the
        // new message is still only sent after the hand-off.
        let fresh = [ours("a", Delivery::Read), ours("b", Delivery::Sent)];
        assert!(status_rows(&fresh, Direct, false, STATUS_HANDOFF, false).is_empty());
        let sending = [ours("a", Delivery::Read), ours("b", Delivery::Pending)];
        assert!(status_rows(&sending, Direct, false, 1, false).is_empty());
        assert_eq!(
            status_rows(&fresh, Direct, false, STATUS_HANDOFF + 1, false),
            HashSet::from(["a".to_owned()])
        );
    }

    #[test]
    fn a_reply_hides_the_status_word() {
        use crate::model::ChatKind::Direct;
        let ours = |id: &str, status| {
            let mut message = crate::archive::tests::message("1@s.whatsapp.net", id, 0, true);
            message.status = status;
            message
        };
        let theirs = |id: &str| crate::archive::tests::message("1@s.whatsapp.net", id, 1, false);
        let ids = |messages: &[Message]| {
            let mut rows: Vec<String> = status_rows(messages, Direct, false, 1_000, false)
                .into_iter()
                .collect();
            rows.sort();
            rows
        };
        // Their message after ours: nothing says its state.
        let replied = [ours("a", Delivery::Delivered), theirs("b")];
        assert!(ids(&replied).is_empty());
        // A reply before our newest message leaves that message's word.
        let before = [theirs("a"), ours("b", Delivery::Read)];
        assert_eq!(ids(&before), ["b"]);
        // Our later message covers the reply that landed between.
        let resumed = [
            ours("a", Delivery::Delivered),
            theirs("b"),
            ours("c", Delivery::Read),
        ];
        assert_eq!(ids(&resumed), ["c"]);
        // A call entry and a timer notice are not replies. A deleted
        // message is: it clears the word the way a reply does.
        let mut call = theirs("c");
        call.content = Content::Call {
            video: false,
            status: crate::model::CallStatus::Missed,
            duration: 0,
            group: false,
        };
        assert_eq!(ids(&[ours("a", Delivery::Delivered), call]), ["a"]);
        let mut gone = theirs("d");
        gone.content = Content::Revoked;
        assert!(ids(&[ours("a", Delivery::Delivered), gone]).is_empty());
        let mut timer = theirs("e");
        timer.content = Content::DisappearingTimer { seconds: 86_400 };
        assert_eq!(ids(&[ours("a", Delivery::Read), timer]), ["a"]);
        // After a pause our message says its time. A reply takes that line
        // away, and so does a reply that was deleted. A call or a timer
        // notice leaves it.
        let gap = 1_000;
        let sent = gap + TIME_RUN_GAP;
        let mut earlier = theirs("z");
        earlier.timestamp = gap;
        let mut mine = ours("t", Delivery::Read);
        mine.timestamp = sent;
        let under_ours = |later: Option<Message>| {
            let mut messages = vec![earlier.clone(), mine.clone()];
            if let Some(later) = later {
                messages.push(later);
            }
            message_says_time(&messages, 1, 1, Some(gap))
        };
        assert!(under_ours(None));
        let mut reply = theirs("reply");
        reply.timestamp = sent + 30;
        assert!(!under_ours(Some(reply)));
        let mut deleted = theirs("deleted");
        deleted.content = Content::Revoked;
        deleted.timestamp = sent + 30;
        assert!(!under_ours(Some(deleted)));
        let mut later_call = theirs("call");
        later_call.timestamp = sent + 30;
        later_call.content = Content::Call {
            video: false,
            status: crate::model::CallStatus::Missed,
            duration: 0,
            group: false,
        };
        assert!(under_ours(Some(later_call)));
        let mut later_timer = theirs("timer");
        later_timer.timestamp = sent + 30;
        later_timer.content = Content::DisappearingTimer { seconds: 86_400 };
        assert!(under_ours(Some(later_timer)));
    }

    #[test]
    fn typing_hides_the_status_word() {
        use crate::model::ChatKind::Direct;
        let mut message = crate::archive::tests::message("1@s.whatsapp.net", "a", 1_000, true);
        message.status = Delivery::Delivered;
        let messages = [message];
        // Settled, and a word is up. Typing takes it. The leave itself is
        // the row dropping out of this set.
        assert_eq!(
            status_rows(&messages, Direct, false, 1_005, false),
            HashSet::from(["a".to_owned()])
        );
        assert!(status_rows(&messages, Direct, false, 1_005, true).is_empty());
        assert!(status_rows(&messages, Direct, false, 2_000, true).is_empty());
    }

    #[test]
    fn the_first_status_word_waits_five_seconds() {
        use crate::model::ChatKind::Direct;
        let mut message = crate::archive::tests::message("1@s.whatsapp.net", "a", 1_000, true);
        message.status = Delivery::Delivered;
        let messages = [message];
        let rows = |now| status_rows(&messages, Direct, false, now, false);
        assert!(rows(1_000).is_empty());
        assert!(rows(1_004).is_empty());
        assert_eq!(rows(1_005), HashSet::from(["a".to_owned()]));
        assert_eq!(
            status_wake(&messages, Direct, false, 1_000, false),
            Some(1_005)
        );
        assert_eq!(
            status_wake(&messages, Direct, false, 1_004, false),
            Some(1_005)
        );
        assert_eq!(status_wake(&messages, Direct, false, 1_005, false), None);
        // Still only sent: there is no word to reveal, so no wake.
        let mut sent = crate::archive::tests::message("1@s.whatsapp.net", "s", 1_000, true);
        sent.status = Delivery::Sent;
        assert!(status_rows(&[sent.clone()], Direct, false, 1_000, false).is_empty());
        assert_eq!(status_wake(&[sent], Direct, false, 1_000, false), None);
    }

    #[test]
    fn a_second_send_takes_the_word_at_once() {
        use crate::model::ChatKind::Direct;
        let delivered = |id: &str, at: i64| {
            let mut message = crate::archive::tests::message("1@s.whatsapp.net", id, at, true);
            message.status = Delivery::Delivered;
            message
        };
        let sent = |id: &str, at: i64| {
            let mut message = crate::archive::tests::message("1@s.whatsapp.net", id, at, true);
            message.status = Delivery::Sent;
            message
        };
        let rows = |messages: &[Message], now| {
            let mut ids: Vec<String> = status_rows(messages, Direct, false, now, false)
                .into_iter()
                .collect();
            ids.sort();
            ids
        };
        // The first word is up. The next one, already delivered, takes it
        // on the frame it is sent. No five-second wait.
        let first = [delivered("a", 1_000)];
        assert_eq!(rows(&first, 1_005), ["a"]);
        let both = [delivered("a", 1_000), delivered("b", 1_100)];
        assert_eq!(rows(&both, 1_100), ["b"]);
        assert_eq!(status_wake(&both, Direct, false, 1_100, false), None);
        // Sent while that word is up: the old one gives way at once, and
        // comes back only after the hand-off if this one stays sent.
        let fresh = [delivered("a", 1_000), sent("b", 1_100)];
        assert!(rows(&fresh, 1_100).is_empty());
        assert!(rows(&fresh, 1_100 + STATUS_HANDOFF).is_empty());
        assert_eq!(rows(&fresh, 1_100 + STATUS_HANDOFF + 1), ["a"]);
        assert_eq!(
            status_wake(&fresh, Direct, false, 1_100, false),
            Some(1_100 + STATUS_HANDOFF + 1)
        );
        // A second send before the first word has appeared waits from its
        // own timestamp. The first does not pop in underneath it.
        let early = [delivered("a", 1_000), delivered("b", 1_002)];
        assert!(rows(&early, 1_005).is_empty());
        assert_eq!(rows(&early, 1_007), ["b"]);
        assert_eq!(
            status_wake(&early, Direct, false, 1_002, false),
            Some(1_007)
        );
    }

    use crate::model::{Delivery, Reaction};

    fn with_reactions(reactions: Vec<Reaction>) -> Message {
        Message {
            id: "m1".into(),
            chat: "a@s.whatsapp.net".into(),
            sender: "a@s.whatsapp.net".into(),
            sender_name: None,
            from_me: false,
            timestamp: 0,
            content: Content::text("hi"),
            status: Delivery::None,
            delivered_at: None,
            read_at: None,
            quoted: None,
            reactions,
            history_order: None,
            edited: false,
            mentions: Vec::new(),
            forwarded: false,
            thumbnail: None,
        }
    }

    fn reaction(from_me: bool, emoji: &str) -> Reaction {
        Reaction {
            sender: if from_me { "me" } else { "them" }.into(),
            from_me,
            emoji: emoji.into(),
        }
    }

    /// The tail goes to a run's last message, as Apple's does: one that a
    /// lone photo follows has none, since it would hang over the photo.
    #[test]
    fn the_tail_goes_to_the_last_message_of_a_run() {
        let photo = Message {
            id: "photo".into(),
            content: Content::Image {
                caption: None,
                media: crate::model::Media {
                    album: None,
                    mime: "image/jpeg".into(),
                    size: 1,
                    width: None,
                    height: None,
                    path: None,
                    state: crate::model::MediaState::Idle,
                },
                motion: None,
            },
            ..with_reactions(Vec::new())
        };
        let text = with_reactions(Vec::new());
        let mine = Message {
            from_me: true,
            ..with_reactions(Vec::new())
        };
        let messages = Palette::messages();
        let run = [text.clone(), photo.clone()];
        assert!(!last_of_run(&messages, &run, 0));
        // Text, text: only the second.
        let run = [text.clone(), text.clone()];
        assert!(!last_of_run(&messages, &run, 0));
        assert!(last_of_run(&messages, &run, 1));
        // Text, photo, then the other side: the photo ends the run.
        let run = [text.clone(), photo.clone(), mine, text.clone()];
        assert!(!last_of_run(&messages, &run, 0));
        assert!(last_of_run(&messages, &run, 1));
        // Its sender's picture stands level with the photo, which has no
        // tail, and with the tip of a bubble's.
        assert_eq!(tail_drop(&messages, &photo), 0.0);
        assert_eq!(tail_drop(&messages, &text), widgets::MESSAGES_TAIL_DROP);
        assert_eq!(tail_drop(&Palette::dark(), &text), 0.0);
    }

    /// Up to three emoji stand large on the chat without a balloon in the
    /// Messages style alone; words, a fourth emoji or a forward keep it.
    #[test]
    fn messages_draws_a_few_emoji_without_a_balloon() {
        let messages = Palette::messages();
        let says = |text: &str| Message {
            content: Content::Text {
                text: text.into(),
                preview: None,
            },
            ..with_reactions(Vec::new())
        };
        for text in ["\u{1F389}", "\u{1F389}\u{1F64C}\u{1F602}"] {
            assert!(bubbleless(&messages, &says(text)));
            assert!(!bubbleless(&Palette::dark(), &says(text)));
        }
        for text in ["ok \u{1F389}", "\u{1F389}\u{1F64C}\u{1F602}\u{1F525}"] {
            assert!(!bubbleless(&messages, &says(text)));
        }
        let forwarded = Message {
            forwarded: true,
            ..says("\u{1F389}")
        };
        assert!(!bubbleless(&messages, &forwarded));
        let [one, few] = emoji_sizes(&messages, &says("\u{1F389}"));
        assert!(one > few && few > BODY_SIZE * 2.4);
        // Emoji that keep a bubble keep the size the other styles use.
        let mut captioned = says("");
        captioned.content = Content::Image {
            caption: Some("\u{1F389}".into()),
            media: media(Some(1600), Some(900)),
            motion: None,
        };
        for message in [&forwarded, &captioned] {
            assert_eq!(
                emoji_sizes(&messages, message),
                markup::emoji_sizes(BODY_SIZE)
            );
        }
    }

    /// The avatar Messages puts beside a run goes to its last message,
    /// bubble or not, and a run ends with another sender or another day.
    #[test]
    fn a_run_ends_with_its_last_message() {
        let from = |sender: &str, timestamp: i64| Message {
            sender: sender.into(),
            timestamp,
            ..with_reactions(Vec::new())
        };
        let run = [
            from("a", 0),
            from("a", 60),
            from("b", 120),
            from("b", 2 * 86_400),
        ];
        let messages = Palette::messages();
        assert!(!last_of_run(&messages, &run, 0));
        assert!(last_of_run(&messages, &run, 1));
        // Another day starts another run, from the same sender too.
        assert!(last_of_run(&messages, &run, 2));
        assert!(last_of_run(&messages, &run, 3));
        // A reply whose quote stands over it is a run of its own; where the
        // quote is in the bubble it stays in its sender's.
        let mut reply = from("a", 120);
        reply.quoted = Some(crate::model::Quoted {
            labelled: Some(false),
            chat: None,
            id: "q".into(),
            sender: "b".into(),
            sender_name: None,
            summary: "hi".into(),
            mentions: Vec::new(),
        });
        let run = [from("a", 0), reply, from("a", 240)];
        for index in 0..run.len() {
            assert!(last_of_run(&messages, &run, index));
        }
        assert!(!last_of_run(&Palette::dark(), &run, 0));
        assert!(!last_of_run(&Palette::dark(), &run, 1));
    }

    /// Messages draws a photo alone in its message without a bubble, with
    /// a bubble's corners; anything else in the message keeps the bubble.
    /// WhatsApp's quotes use the macOS app's flat fills and blues; a palette
    /// file's take the quoted sender's colour. Messages stands them over the
    /// balloon (`only_messages_stands_the_quote_over_the_balloon`).
    #[test]
    fn quotes_in_bubbles_take_their_styles_colours() {
        let tint = Color32::from_rgb(0x80, 0x40, 0xc0);
        for palette in [Palette::dark(), Palette::light()] {
            let own = quote_colours(&palette.on_bubble(true), true, || tint);
            let theirs = quote_colours(&palette.on_bubble(false), false, || tint);
            let (own_fill, their_fill, blue, their_blue) = if palette.dark {
                (
                    Color32::from_rgb(0x1e, 0x3d, 0x2e),
                    Color32::from_rgb(0x1d, 0x1e, 0x1e),
                    Color32::from_rgb(0x70, 0xbb, 0xe6),
                    Color32::from_rgb(0x70, 0xbb, 0xe6),
                )
            } else {
                (
                    Color32::from_rgb(0xdc, 0xf3, 0xd3),
                    Color32::from_rgb(0xf6, 0xf6, 0xf6),
                    Color32::from_rgb(0x37, 0x7c, 0xb0),
                    Color32::from_rgb(0x02, 0x63, 0xcb),
                )
            };
            assert_eq!((own.fill, own.name, own.bar), (own_fill, blue, blue));
            assert_eq!(
                (theirs.fill, theirs.name, theirs.bar),
                (their_fill, their_blue, their_blue)
            );
        }
        // A palette file keeps WhatsApp's bubble shape and the old quote.
        let mut file = Palette::dark();
        file.whatsapp = false;
        let quoted = quote_colours(&file, true, || tint);
        assert_eq!((quoted.name, quoted.bar), (tint, tint));
        assert_eq!(quoted.fill, file.window.gamma_multiply(0.35));
    }

    /// A strip over the composer is the composer's own surface, hairline and
    /// all, and opaque: it lies over the newest messages.
    #[test]
    fn strips_match_the_composer_and_hide_what_is_under_them() {
        for palette in [
            Palette::dark(),
            Palette::light(),
            Palette::nothing_dark(),
            Palette::nothing_light(),
            Palette::messages(),
            Palette::messages_light(),
        ] {
            let (fill, edge) = composer_surface(&palette);
            let strip = strip_frame(&palette);
            assert!(strip.fill.is_opaque(), "{palette:?}");
            assert_eq!(strip.fill, palette.chat.blend(fill));
            assert_eq!(strip.stroke, edge);
        }
    }

    #[test]
    fn captioned_pictures_keep_zeus_even_ring_in_messages_and_whatsapp() {
        let mut photo = with_reactions(Vec::new());
        photo.content = Content::Image {
            caption: Some("Look".into()),
            media: crate::model::Media {
                album: None,
                mime: "image/jpeg".into(),
                size: 1,
                width: None,
                height: None,
                path: None,
                state: crate::model::MediaState::Idle,
            },
            motion: None,
        };
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for palette in [Palette::messages(), Palette::dark()] {
                let margin = bubble_margin(&palette, &photo, false);
                let bleed = picture_bleed(ui, &palette, &photo, true);
                // Nothing drawn above it: the ring is even on every side.
                assert_eq!(margin.top + bleed.top, CARD_RING);
                assert_eq!(margin.left + bleed.left, CARD_RING);
                assert_eq!(margin.right + bleed.right, CARD_RING);
                let bare = picture_bleed(ui, &palette, &photo, false);
                assert_eq!(margin.bottom + bare.bottom, CARD_RING);
            }
        });
        output.textures_delta.clear();
    }

    #[test]
    fn only_lone_pictures_stand_without_a_bubble_in_messages_and_whatsapp() {
        let photo = |caption: Option<&str>| Message {
            content: Content::Image {
                caption: caption.map(Into::into),
                media: crate::model::Media {
                    album: None,
                    mime: "image/jpeg".into(),
                    size: 1,
                    width: None,
                    height: None,
                    path: None,
                    state: crate::model::MediaState::Idle,
                },
                motion: None,
            },
            ..with_reactions(Vec::new())
        };
        let messages = Palette::messages();
        assert!(bare_picture(&messages, &photo(None)));
        assert_eq!(
            picture_radius(&messages, &photo(None)),
            f32::from(widgets::MESSAGES_BUBBLE_RADIUS)
        );
        assert!(bare_picture(&Palette::messages_light(), &photo(None)));
        // WhatsApp now draws a lone photo frameless too; Zeus keeps its ring.
        assert!(bare_picture(&Palette::dark(), &photo(None)));
        assert_eq!(
            picture_radius(&Palette::dark(), &photo(None)),
            f32::from(widgets::BUBBLE_RADIUS)
        );
        assert!(!bare_picture(&Palette::nothing_dark(), &photo(None)));
        // A caption or the forwarded label keeps the bubble.
        assert!(!bare_picture(&messages, &photo(Some("Look"))));
        let mut forwarded = photo(None);
        forwarded.forwarded = true;
        assert!(!bare_picture(&messages, &forwarded));
        let mut quoting = photo(None);
        quoting.quoted = Some(crate::model::Quoted {
            labelled: None,
            chat: None,
            id: "q".into(),
            sender: "a@s.whatsapp.net".into(),
            sender_name: None,
            summary: "hi".into(),
            mentions: Vec::new(),
        });
        // Messages stands the quote over the photo instead.
        assert!(bare_picture(&messages, &quoting));
        assert!(!bare_picture(&Palette::dark(), &quoting));
        assert!(!bare_picture(&messages, &with_reactions(Vec::new())));
    }

    #[test]
    fn only_our_own_reaction_counts_as_chosen() {
        let message = with_reactions(vec![reaction(false, "😂"), reaction(true, "❤️")]);
        assert_eq!(own_reaction(&message), Some("❤️"));
        assert_eq!(quick_reactions(&message, &[]), QUICK_REACTIONS.to_vec());
        assert_eq!(
            own_reaction(&with_reactions(vec![reaction(false, "😂")])),
            None
        );
    }

    #[test]
    fn quick_reactions_start_with_preferences_and_fill_with_unique_defaults() {
        let message = with_reactions(Vec::new());
        let preferred = vec![("🦀".into(), 5), ("👍".into(), 2), ("invalid".into(), 1)];
        let quick = quick_reactions(&message, &preferred);
        assert_eq!(&quick[..2], &["🦀", "👍"]);
        assert_eq!(quick.len(), 6);
        assert_eq!(quick.iter().filter(|&&emoji| emoji == "👍").count(), 1);
    }

    #[test]
    fn an_unusual_reaction_of_ours_joins_the_quick_row() {
        let message = with_reactions(vec![reaction(true, "🦀")]);
        let quick = quick_reactions(&message, &[]);
        assert_eq!(quick.len(), QUICK_REACTIONS.len() + 1);
        assert_eq!(quick.last(), Some(&"🦀"));
    }

    #[test]
    fn reaction_choice_toggles_or_replaces_our_emoji() {
        assert_eq!(reaction_choice(None, "🦀"), "🦀");
        assert_eq!(reaction_choice(Some("🦀"), "🦀"), "");
        assert_eq!(reaction_choice(Some("👍"), "🦀"), "🦀");
        assert_eq!(reaction_choice(Some("❤️"), "❤️"), "");
    }

    #[test]
    fn another_senders_custom_reaction_is_kept_on_the_message() {
        let message = with_reactions(vec![reaction(false, "🏆")]);
        assert_eq!(own_reaction(&message), None);
        assert_eq!(message.reactions[0].emoji, "🏆");
        assert!(!message.reactions[0].from_me);
        assert_eq!(quick_reactions(&message, &[]), QUICK_REACTIONS.to_vec());
    }

    /// A message as a list row draws its menu: starred or not, pinned or not.
    struct MenuRow {
        message: Message,
        marks: Marks,
        pinned: bool,
    }

    /// The accessible labels of the message menu for `row`, drawn in
    /// `locale` the way a right-click draws it.
    fn drawn_menu_labels(locale: crate::i18n::Locale, row: &MenuRow) -> Vec<String> {
        let message = &row.message;
        let directory = tempfile::tempdir().unwrap();
        let (mut app, _) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        app.locale = locale;
        if row.pinned {
            app.pins
                .insert(message.chat.clone(), HashSet::from([message.id.clone()]));
        }
        let chat = Chat::new(message.chat.clone(), "Ada".into());
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::install(&ctx);
        // With a document window open, a document can also join its tabs.
        ctx.data_mut(|data| data.insert_temp(crate::ui::documents::open_id(), true));
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            list_menu(&app, ui, &chat, message, row.marks, &mut actions);
        });
        output.textures_delta.clear();
        let tree = output
            .platform_output
            .accesskit_update
            .expect("accessibility tree");
        tree.nodes
            .iter()
            .filter_map(|(_, node)| node.label().map(str::to_owned))
            .collect()
    }

    /// The labels of the message menu made of words: quick reactions are emoji.
    fn drawn_menu_words(locale: crate::i18n::Locale, row: &MenuRow) -> Vec<String> {
        drawn_menu_labels(locale, row)
            .into_iter()
            .filter(|label| label.chars().any(|c| c.is_alphabetic()))
            .collect()
    }

    /// Rows whose menus between them show every entry a list row can: our
    /// own fresh delivered text, starred and pinned, photos with and without
    /// their file and one downloading, a video and a sticker.
    fn menu_fixtures(file: &Path) -> Vec<MenuRow> {
        use MediaState::{Downloading, Idle};
        let mut own = with_reactions(Vec::new());
        own.from_me = true;
        own.timestamp = crate::util::now();
        own.status = Delivery::Delivered;
        let path = Some(file.to_path_buf());
        let media = |mime: &str, path: Option<PathBuf>, state| Media {
            mime: mime.into(),
            size: 1,
            width: None,
            height: None,
            album: None,
            path,
            state,
        };
        let row = |content: Content| {
            let mut message = with_reactions(Vec::new());
            message.content = content;
            MenuRow {
                message,
                marks: Marks { starred: false },
                pinned: false,
            }
        };
        let photo = |path: Option<PathBuf>, state| {
            row(Content::Image {
                caption: None,
                media: media("image/jpeg", path, state),
                motion: None,
            })
        };
        vec![
            MenuRow {
                message: own,
                marks: Marks { starred: true },
                pinned: true,
            },
            photo(path.clone(), Idle),
            photo(None, Idle),
            photo(None, Downloading),
            // A link, which the reader can open.
            row(Content::text("Look: https://example.com/storm")),
            row(Content::Video {
                caption: None,
                media: media("video/mp4", path.clone(), Idle),
                seconds: None,
                gif: false,
                note: false,
            }),
            row(Content::Sticker {
                media: media("image/webp", path.clone(), Idle),
                animated: false,
                audio: None,
            }),
            // A downloaded PDF also opens in a window or its default app.
            row(Content::Document {
                media: media("application/pdf", path, Idle),
                file_name: "Report.pdf".into(),
                caption: None,
                pages: None,
            }),
        ]
    }

    #[test]
    fn the_message_menu_speaks_the_interface_language() {
        // #552: the menu came out in English whatever the language.
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("photo.jpg");
        std::fs::write(&file, b"jpeg").unwrap();
        let mut labels = Vec::new();
        for row in menu_fixtures(&file) {
            let spanish = drawn_menu_words(crate::i18n::Locale::Spanish, &row);
            for english in drawn_menu_words(crate::i18n::Locale::English, &row) {
                assert!(!spanish.contains(&english), "{english} in {spanish:?}");
            }
            labels.extend(spanish);
        }
        for spanish in [
            "Copiar texto",
            "Eliminar",
            "Copiar imagen",
            "Mostrar en la carpeta",
            "Descargar",
        ] {
            assert!(
                labels.iter().any(|label| label == spanish),
                "{spanish} in {labels:?}"
            );
        }
    }

    #[test]
    fn every_message_menu_label_can_be_translated() {
        const TEMPLATE: &str = include_str!("../../assets/i18n/zapfast.pot");
        // Line by line: a Windows checkout may end the template's lines in CRLF.
        let translatable = |text: &str| {
            let msgid = format!("msgid \"{text}\"");
            TEMPLATE.lines().any(|line| line == msgid)
        };
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("photo.jpg");
        std::fs::write(&file, b"jpeg").unwrap();
        let mut labels: Vec<String> = menu_fixtures(&file)
            .iter()
            .flat_map(|row| drawn_menu_words(crate::i18n::Locale::English, row))
            .collect();
        // The menu is as wide as the longest label it measures.
        let measured = message_menu_labels(crate::i18n::Locale::English);
        for label in &labels {
            assert!(measured.contains(label), "menu width leaves out {label}");
        }
        // Private replies and history reload are only available inside the chat.
        // Delete's choices are its submenu's, which sizes itself.
        let undrawn: Vec<&str> = measured
            .iter()
            .map(String::as_str)
            .filter(|label| !labels.iter().any(|drawn| drawn == label))
            .collect();
        assert_eq!(undrawn, ["Reply privately", "Reload earlier messages"]);
        // Hover texts are not in the accessibility tree.
        labels.extend(["React with any emoji".into(), "Remove your reaction".into()]);
        labels.sort();
        labels.dedup();
        let untranslatable: Vec<_> = labels.iter().filter(|label| !translatable(label)).collect();
        assert!(
            untranslatable.is_empty(),
            "not translatable: {untranslatable:?}"
        );
        for label in message_menu_labels(crate::i18n::Locale::English) {
            assert!(
                translatable(&label),
                "menu width uses untranslatable {label}"
            );
        }
    }

    #[test]
    fn the_selection_delete_menu_speaks_the_interface_language() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::install(&ctx);
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            selection_delete_items(
                ui,
                &crate::theme::Palette::dark(),
                crate::i18n::Locale::Spanish,
                "chat",
                true,
                &["message".to_owned()],
                &mut actions,
            );
        });
        output.textures_delta.clear();
        let tree = output
            .platform_output
            .accesskit_update
            .expect("accessibility tree");
        let labels: Vec<_> = tree
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label())
            .collect();
        assert!(labels.contains(&"Eliminar para todos"), "{labels:?}");
        assert!(labels.contains(&"Eliminar para mí"), "{labels:?}");
    }

    #[test]
    fn a_wide_staged_picture_is_shown_whole_not_squeezed() {
        // A wide screenshot in a narrow window: the tile is held at its
        // least height, and the picture inside keeps its own ratio.
        let native = vec2(1200.0, 180.0);
        let tile = staged_media_size(native, vec2(320.0, 440.0), None, vec2(300.0, 160.0))
            .max(Vec2::splat(PENDING_TILE));
        let media = Rect::from_min_size(egui::pos2(10.0, 10.0), tile);
        let shown = contained(native, media);
        assert!((shown.width() / shown.height() - native.x / native.y).abs() < 0.01);
        assert!(media.contains_rect(shown));
        assert!((shown.center() - media.center()).length() < 0.01);
    }

    /// A picture staged in the composer is drawn at the size its message
    /// will have once sent, in every style, with a caption or without, so
    /// it flies to its row without growing or shrinking.
    #[test]
    fn a_staged_picture_is_drawn_at_the_size_its_message_will_be() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let place = RunPlace {
            show_sender: false,
            show_avatar: false,
            tailed: true,
            first_in_run: true,
            last_in_run: true,
            last_outgoing: true,
            shows_time: false,
        };
        let mut cases = Vec::new();
        for style in [
            theme::BubbleStyle::WhatsApp,
            theme::BubbleStyle::Messages,
            theme::BubbleStyle::Nothing,
        ] {
            for captioned in [false, true] {
                for size in [(1600, 900), (600, 1600), (200, 150), (40, 40)] {
                    for screen in [1000.0, 400.0] {
                        cases.push((style, captioned, size, screen));
                    }
                }
            }
        }
        with_still_view(|view| {
            for (style, captioned, (width, height), screen) in cases {
                let mut palette = view.palette;
                palette.bubbles = style;
                let view = View {
                    palette,
                    chat_palette: palette,
                    ..*view
                };
                let mut message = crate::archive::tests::message(&view.chat.id, "sent", 0, true);
                message.content = Content::Image {
                    caption: captioned.then(|| "Caption fixture".to_owned()),
                    media: media(Some(width), Some(height)),
                    motion: None,
                };
                let native = vec2(width as f32, height as f32);
                let mut staged = Vec2::ZERO;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(screen, 1000.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        let bubble = own_bubble_width(&palette, ui.available_width());
                        let bounds = own_picture_bounds(&palette, bubble, captioned, false);
                        staged = staged_media_size(native, bounds, None, Vec2::splat(10_000.0));
                        bubble_row(ui, &view, &message, None, place, true, &mut Vec::new());
                    },
                );
                output.textures_delta.clear();
                let id = bubble_id(&view.chat.id, "sent").with("picture");
                let sent = ctx
                    .data(|data| data.get_temp::<Rect>(id))
                    .expect("the picture is drawn");
                assert!(
                    (sent.size() - staged).length() < 0.5,
                    "{style:?}, captioned {captioned}, {width}x{height} in {screen}: {staged:?}"
                );
            }
        });
        // A small picture is not grown.
        let small = staged_media_size(
            vec2(200.0, 150.0),
            vec2(320.0, 440.0),
            None,
            Vec2::splat(1000.0),
        );
        assert_eq!(small, vec2(200.0, 150.0));
    }

    /// A text's flight from the composer goes to the text, not to a
    /// picture that arrives before it.
    #[test]
    fn a_text_flight_is_not_taken_by_a_picture() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let place = RunPlace {
            show_sender: false,
            show_avatar: false,
            tailed: true,
            first_in_run: true,
            last_in_run: true,
            last_outgoing: true,
            shows_time: false,
        };
        with_still_view(|view| {
            let view = View {
                animate: true,
                ..*view
            };
            let flight = SendFlight {
                chat: view.chat.id.clone(),
                from: Rect::from_min_size(egui::pos2(20.0, 560.0), vec2(120.0, 20.0)),
                field: Color32::GRAY,
                ink: Color32::WHITE,
                sent: 0.0,
                wall: crate::util::now(),
                message: None,
            };
            ctx.data_mut(|data| data.insert_temp(send_flight_id(), vec![flight]));
            let draw = |message: &Message| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(600.0, 600.0),
                        )),
                        time: Some(0.1),
                        ..Default::default()
                    },
                    |ui| {
                        bubble_arriving(ui, &view, message, None, place, false, &mut Vec::new());
                    },
                );
                output.textures_delta.clear();
            };
            let now = crate::util::now();
            let mut picture = crate::archive::tests::message(&view.chat.id, "picture", now, true);
            picture.content = Content::Image {
                caption: None,
                media: media(Some(800), Some(600)),
                motion: None,
            };
            draw(&picture);
            assert_eq!(flying_to(&ctx), None, "the picture leaves the flight alone");
            draw(&crate::archive::tests::message(
                &view.chat.id,
                "text",
                now,
                true,
            ));
            assert_eq!(flying_to(&ctx).as_deref(), Some("text"));
        });
    }

    /// An attachment leaves from its tile in the strip, at the tile's size,
    /// rises and slides across without passing its column, and lands in its
    /// place at its own size.
    #[test]
    fn an_attachment_flies_from_its_tile_to_its_place() {
        let to = Rect::from_min_size(egui::pos2(300.0, 100.0), vec2(200.0, 100.0));
        let from = Rect::from_min_size(egui::pos2(20.0, 500.0), vec2(100.0, 50.0));
        let at = |elapsed: f64| flight_transform(from, to, elapsed).mul_rect(to);
        let near = |a: Rect, b: Rect| (a.min - b.min).length() + (a.max - b.max).length() < 1.0;
        assert!(near(at(0.0), from), "{:?}", at(0.0));
        let between = at(0.1).center();
        assert!(between.x > from.center().x && between.x < to.center().x);
        let settled = SEND_RISE.settle_time().max(SEND_ACROSS.settle_time()) + 0.1;
        assert!(near(at(settled), to), "{:?}", at(settled));
        // A tile the size of its place only moves.
        let level = flight_transform(to.translate(vec2(-200.0, 300.0)), to, 0.0);
        assert!((level.scaling - 1.0).abs() < 1e-4);
    }

    #[test]
    fn the_message_menu_measures_star_and_unstar() {
        let labels = message_menu_labels(crate::i18n::Locale::German);
        assert!(labels.iter().any(|label| label == "Markierung entfernen"));
        assert!(labels.iter().any(|label| label == "Markieren"));
    }
}

/// Pending attachment tiles above the composer, as they move.
fn pending_strip(app: &mut App, ui: &mut egui::Ui, chat: &str, calm: bool) {
    let palette = app.palette;
    let mut remove = None;
    let mut open = None;
    let reduce_motion = crate::motion::reduced(ui.ctx());
    let animation_time = if reduce_motion {
        0.0
    } else {
        theme::MOTION_QUICK
    };
    let motions_id = tile_motions_id(chat);
    let now = ui.input(|input| input.time);
    let pass = ui.ctx().cumulative_pass_nr();
    // Drawn in the pass before for the same chat, the tiles move on; else
    // they are in place at once.
    let before = ui
        .ctx()
        .data(|data| data.get_temp::<TileMotions>(motions_id))
        .filter(|motions| !calm && motions.chat == chat && motions.pass + 1 >= pass);
    let dt = before
        .as_ref()
        .map_or(0.0, |motions| (now - motions.time).max(0.0));
    let origin = ui.cursor().min;
    let layer = ui.layer_id();
    // Under the tiles: those leaving fade where they were.
    let leaving_slot = ui.painter().add(egui::Shape::Noop);
    let mut tiles = Vec::new();
    let mut ghosts = Vec::new();
    let mut added = 0;
    let mut moving = false;
    // A picture or clip is shown at the size it will have once sent, so it
    // flies to its row without growing; several share the width in pairs,
    // and pictures that go as an album show as its square tiles. The
    // picture's own ratio decides the shape.
    let spacing = 8.0;
    let available = ui.available_width();
    let count = app.pending.len();
    let screen_height = ui.ctx().content_rect().height();
    // Each tile adds a 4 pt frame round its picture, so the bounds leave room
    // for it: a picture as wide as the panel would otherwise push the strip
    // past the composer's edge in a narrow window.
    let frame = 8.0;
    let bubble = ui
        .ctx()
        .data(|data| data.get_temp::<f32>(own_bubble_width_id(chat)))
        .unwrap_or_else(|| own_bubble_width(&palette, available));
    let captioned = !app.composer.trim().is_empty();
    let mut files = Vec::new();
    let mut documents = false;
    for staged in &app.pending {
        match &staged.item {
            crate::app::Pending::File(path) => files.push(path.as_path()),
            crate::app::Pending::Document(_) => documents = true,
            crate::app::Pending::Picture { .. } => {}
        }
    }
    // An album's bubble is its first member's.
    let first_clip = files
        .first()
        .is_some_and(|path| crate::image_preview::is_video(path));
    let album = !documents && crate::model::forms_album(files);
    let album_side = album_tile_side(&palette, bubble, captioned, first_clip);
    let shared = (count > 1).then(|| {
        let side = ((available - spacing) / 2.0 - frame).clamp(120.0, 220.0);
        Vec2::splat(side)
    });
    let room = vec2(
        (available - frame).max(PENDING_TILE),
        (screen_height * 0.45).max(PENDING_TILE),
    );
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(spacing, spacing);
        for (index, item) in app.pending.iter_mut().enumerate() {
            // A picture can be cropped before it goes out. Anything else
            // cannot, and does not pretend to be clickable.
            let editable = match &item.item {
                crate::app::Pending::Picture { .. } => true,
                crate::app::Pending::File(path) => crate::app::Pending::is_picture_file(path),
                // A document goes as the file it is, so it is not edited here.
                crate::app::Pending::Document(_) => false,
            };
            let sense = if editable {
                Sense::click()
            } else {
                Sense::hover()
            };
            // A document shows as the file it arrives as, even a picture.
            let document = matches!(item.item, crate::app::Pending::Document(_));
            // What can be drawn as the picture itself, and how big it is.
            let ctx = ui.ctx().clone();
            let (poster, native) = match &item.item {
                crate::app::Pending::Picture { width, height, .. } => {
                    (None, Some(vec2(*width as f32, *height as f32)))
                }
                crate::app::Pending::File(path) if crate::app::Pending::is_picture_file(path) => {
                    (None, pending_picture_size(&ctx, path))
                }
                crate::app::Pending::File(path) if crate::image_preview::is_video(path) => {
                    let poster = pending_poster(&ctx, path);
                    // Until the frame arrives the clip holds a landscape slot.
                    let native = poster
                        .as_ref()
                        .map_or(vec2(16.0, 9.0), |handle| handle.size_vec2());
                    (poster, Some(native))
                }
                _ => (None, None),
            };
            // An album's member is one of its tiles.
            let tiled = album && matches!(item.item, crate::app::Pending::File(_));
            let target = match native {
                Some(_) if tiled => Vec2::splat(album_side + frame),
                Some(native) if !document => {
                    let video = match &item.item {
                        crate::app::Pending::File(path) => crate::image_preview::is_video(path),
                        _ => false,
                    };
                    let bounds = own_picture_bounds(&palette, bubble, captioned, video);
                    staged_media_size(native, bounds, shared, room) + Vec2::splat(frame)
                }
                // A file is a card with its name, type and size, and a sound
                // its player, the size its message's card will be, and never
                // past the strip.
                _ => {
                    let room = available - frame;
                    staged_card_size(ui, &palette, bubble, &item.item, room) + Vec2::splat(frame)
                }
            };
            let size = vec2(
                ctx.animate_value_with_time(
                    ui.id().with(("pending-w", item.id)),
                    target.x,
                    animation_time,
                ),
                ctx.animate_value_with_time(
                    ui.id().with(("pending-h", item.id)),
                    target.y,
                    animation_time,
                ),
            );
            if size != target {
                ctx.request_repaint();
            }
            let start = super::swipe::mark(ui);
            let mut face_end = start;
            let mut textures: Vec<egui::TextureHandle> = poster.iter().cloned().collect();
            let (rect, response) = ui.allocate_exact_size(size, sense);
            // Where its picture or card is drawn, for it to fly from.
            let mut face = rect;
            if ui.is_rect_visible(rect) {
                // Flat on the chat like a bubble, with a bubble's corners;
                // a large picture takes the control radius so the corners
                // are in proportion to it.
                let radius = CornerRadius::same(if size.min_elem() > 120.0 {
                    theme::RADIUS_CONTROL
                } else {
                    widgets::BUBBLE_RADIUS
                });
                let inner_radius = if size.min_elem() > 120.0 {
                    theme::RADIUS_SMALL
                } else {
                    theme::RADIUS_SMALL.min(widgets::BUBBLE_RADIUS)
                };
                ui.painter().rect_filled(rect, radius, palette.surface);
                let media = rect.shrink(4.0);
                // An album's tile is filled, cropping the longer side; else
                // a picture is shown whole, in its own shape, so a tile held
                // at its least height for a wide screenshot shows it
                // smaller, not squeezed.
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                let (shown, uv) = match native {
                    Some(native) if tiled => (media, cover_uv(native, media.size())),
                    Some(native) => (contained(native, media), whole),
                    None => (media, whole),
                };
                match &mut item.item {
                    crate::app::Pending::Picture {
                        width,
                        height,
                        rgba,
                        texture,
                    } => {
                        let handle = texture.get_or_insert_with(|| {
                            // Limit thumbnails to the GPU's maximum texture size.
                            let image = if *width > 2048 || *height > 2048 {
                                let scale = 2048.0 / (*width).max(*height) as f32;
                                let (w, h) = (
                                    ((*width as f32 * scale) as u32).max(1),
                                    ((*height as f32 * scale) as u32).max(1),
                                );
                                // Borrowed: a copy of a 4K bitmap is 33 MB.
                                match image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(
                                    *width as u32,
                                    *height as u32,
                                    rgba.as_slice(),
                                ) {
                                    Some(full) => {
                                        let small = image::imageops::resize(
                                            &full,
                                            w,
                                            h,
                                            image::imageops::FilterType::Triangle,
                                        );
                                        egui::ColorImage::from_rgba_unmultiplied(
                                            [w as usize, h as usize],
                                            &small,
                                        )
                                    }
                                    None => egui::ColorImage::example(),
                                }
                            } else {
                                egui::ColorImage::from_rgba_unmultiplied([*width, *height], rgba)
                            };
                            ui.ctx().load_texture(
                                format!("pending-picture-{index}"),
                                image,
                                egui::TextureOptions::LINEAR,
                            )
                        });
                        egui::Image::from_texture((handle.id(), shown.size()))
                            .corner_radius(inner_radius)
                            .paint_at(ui, shown);
                        textures.push(handle.clone());
                        face = shown;
                    }
                    crate::app::Pending::File(path) | crate::app::Pending::Document(path) => {
                        if !document && crate::app::Pending::is_picture_file(path) {
                            widgets::fitted_image(ui, path, shown.size())
                                .fit_to_exact_size(shown.size())
                                .uv(uv)
                                .corner_radius(inner_radius)
                                .paint_at(ui, shown);
                            face = shown;
                        } else if !document && crate::image_preview::is_video(path) {
                            ui.painter().rect_filled(
                                media,
                                inner_radius,
                                palette.shadow.gamma_multiply(1.4),
                            );
                            if let Some(handle) = &poster {
                                egui::Image::from_texture((handle.id(), shown.size()))
                                    .uv(uv)
                                    .corner_radius(inner_radius)
                                    .paint_at(ui, shown);
                            }
                            face = media;
                            // A clip says it is one, as it does in the chat.
                            let disc = Rect::from_center_size(media.center(), Vec2::splat(42.0));
                            ui.painter().circle_filled(
                                disc.center(),
                                21.0,
                                Color32::from_black_alpha(130),
                            );
                            theme::paint_icon(ui, Icon::Play, disc, 22.0, Color32::WHITE);
                        } else {
                            paint_staged_card(ui, &palette, media, path, document);
                            face = media;
                        }
                    }
                }
                face_end = super::swipe::mark(ui);
                if editable && response.hovered() {
                    // A picture that can be cropped says so, rather than
                    // looking like every other tile.
                    let dim = palette.shadow.gamma_multiply(1.4);
                    ui.painter().rect_filled(rect, radius, dim);
                    theme::paint_icon(
                        ui,
                        Icon::Pencil,
                        Rect::from_center_size(rect.center(), Vec2::splat(22.0)),
                        20.0,
                        palette.text,
                    );
                }
                // Remove button in the corner.
                let close =
                    Rect::from_center_size(rect.right_top() + vec2(-14.0, 14.0), Vec2::splat(22.0));
                let close_response =
                    ui.interact(close, ui.id().with(("unstage", item.id)), Sense::click());
                ui.painter()
                    .circle_filled(close.center(), 11.0, palette.overlay);
                theme::paint_icon(ui, Icon::X, close, 14.0, palette.text);
                if close_response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    remove = Some(index);
                } else if response.clicked() {
                    open = Some(item.id);
                }
            }
            let end = super::swipe::mark(ui);
            // Where it lies now against where it lay: one that moved slides
            // from where it was drawn, and one new to a strip already open
            // pops in after those added just before it.
            let place = rect.translate(-origin.to_vec2());
            let previous = before
                .as_ref()
                .and_then(|motions| motions.tiles.iter().find(|tile| tile.id == item.id));
            let mut tile = match (&before, previous) {
                (Some(_), Some(previous)) => TileMotion {
                    place,
                    offset: previous.offset + (previous.place.min - place.min),
                    ..*previous
                },
                (Some(motions), None) if !motions.tiles.is_empty() => {
                    let pops = now + TILE_STAGGER * added.min(TILE_STAGGER_MAX) as f64;
                    added += 1;
                    TileMotion {
                        id: item.id,
                        place,
                        offset: Vec2::ZERO,
                        velocity: Vec2::ZERO,
                        pops: Some(pops),
                    }
                }
                _ => TileMotion {
                    id: item.id,
                    place,
                    offset: Vec2::ZERO,
                    velocity: Vec2::ZERO,
                    pops: None,
                },
            };
            let (x, vx) = spring_toward(STRIP_OPEN, tile.offset.x, tile.velocity.x, 0.0, dt);
            let (y, vy) = spring_toward(STRIP_OPEN, tile.offset.y, tile.velocity.y, 0.0, dt);
            (tile.offset, tile.velocity) = (vec2(x, y), vec2(vx, vy));
            let (scale, opacity) = match tile.pops {
                Some(at) if now < at => (TILE_POP_FROM, 0.0),
                Some(at) if TILE_POP.settled(now - at) => {
                    tile.pops = None;
                    (1.0, 1.0)
                }
                Some(at) => (
                    TILE_POP_FROM + (1.0 - TILE_POP_FROM) * TILE_POP.value(now - at),
                    theme::ease_out(((now - at) / TILE_FADE_IN).min(1.0) as f32),
                ),
                None => (1.0, 1.0),
            };
            let transform = egui::emath::TSTransform::from_translation(tile.offset)
                * scale_about(rect.center(), scale);
            if tile.offset != Vec2::ZERO || tile.pops.is_some() {
                moving = true;
                ctx.graphics_mut(|graphics| {
                    let list = graphics.entry(layer);
                    for index in start.0..end.0 {
                        list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                            clipped.shape.transform(transform);
                            fade_shape(&mut clipped.shape, opacity);
                        });
                    }
                });
            }
            let shapes = ctx.graphics(|graphics| {
                graphics.get(layer).map_or_else(Vec::new, |list| {
                    list.all_entries()
                        .skip(start.0)
                        .take(face_end.0.saturating_sub(start.0))
                        .map(|clipped| {
                            let mut shape = clipped.shape.clone();
                            shape.translate(-origin.to_vec2());
                            shape
                        })
                        .collect()
                })
            });
            ghosts.push(TileGhost {
                id: item.id,
                place: transform.mul_rect(rect).translate(-origin.to_vec2()),
                face: transform.mul_rect(face).translate(-origin.to_vec2()),
                shapes,
                _textures: textures,
            });
            tiles.push(tile);
        }
    });
    if let Some(index) = remove {
        app.actions.push(Action::RemovePending(index));
    }
    if let Some(target) = open {
        app.actions.push(Action::EditPicture(target));
    }
    ui.add_space(crate::theme::SPACE_XS);
    // Tiles removed since the pass before fade and shrink where they were,
    // taking no room, while the rest slide into what they left.
    let mut leaving = before
        .as_ref()
        .map_or_else(Vec::new, |motions| motions.leaving.clone());
    if let Some(before) = &before {
        for ghost in before
            .ghosts
            .iter()
            .filter(|ghost| !app.pending.iter().any(|staged| staged.id == ghost.id))
        {
            leaving.push((ghost.clone(), now));
        }
    }
    let leave = f64::from(theme::MOTION_PANEL);
    leaving.retain(|(_, since)| now - since < leave);
    if !leaving.is_empty() {
        moving = true;
        let shapes: Vec<egui::Shape> = leaving
            .iter()
            .flat_map(|(ghost, since)| {
                let gone = theme::ease_out(((now - since) / leave) as f32);
                let scale = 1.0 - (1.0 - theme::CLOSE_SCALE) * gone;
                let transform = scale_about(ghost.place.center() + origin.to_vec2(), scale)
                    * egui::emath::TSTransform::from_translation(origin.to_vec2());
                ghost.shapes.iter().map(move |shape| {
                    let mut shape = shape.clone();
                    shape.transform(transform);
                    fade_shape(&mut shape, 1.0 - gone);
                    shape
                })
            })
            .collect();
        ui.painter().set(leaving_slot, egui::Shape::Vec(shapes));
    }
    if moving {
        crate::motion::request_frame(ui.ctx());
    }
    let height = ui.cursor().min.y - origin.y;
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            motions_id,
            TileMotions {
                chat: chat.to_owned(),
                tiles,
                ghosts: std::sync::Arc::new(ghosts),
                leaving,
                height,
                origin,
                time: now,
                pass,
            },
        );
    });
}

/// A photo's view-once choice stays beside its caption and Send, with the
/// same dashed-circle mark as on the phone. Its state is exposed to readers
/// and keyboard users as a checkbox, even though it is drawn as an icon.
fn view_once_button(app: &App, ui: &mut egui::Ui, shown: f32) -> egui::Response {
    let palette = app.palette;
    let selected = app.pending_view_once;
    // `shown` of the way into the row: its room and the space after it
    // open together, so the row takes exactly that share of both.
    let spacing = ui.spacing().item_spacing.x;
    let width = ((COMPOSER_CONTROL + spacing) * shown - spacing).clamp(0.0, COMPOSER_CONTROL);
    let (rect, response) = ui.allocate_exact_size(vec2(width, COMPOSER_CONTROL), Sense::click());
    theme::reveal_focus(&response);
    theme::focus_outline(ui, response.id, rect, COMPOSER_CONTROL / 2.0);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Checkbox,
            ui.is_enabled(),
            selected,
            crate::i18n::gettext(app.locale, "View once"),
        )
    });
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered() || response.has_focus();
        let fill = if selected {
            if hovered {
                palette.accent_hover
            } else {
                palette.accent_fill
            }
        } else if hovered {
            palette.surface_hover
        } else {
            Color32::TRANSPARENT
        };
        // From a little under its size, fading in as it grows.
        let scale = 0.9 + 0.1 * shown;
        let old_opacity = ui.opacity();
        ui.multiply_opacity(shown);
        ui.painter()
            .circle_filled(rect.center(), COMPOSER_CONTROL / 2.0 * scale, fill);
        let color = if selected {
            palette.on_accent
        } else {
            palette.secondary
        };
        theme::paint_icon(ui, Icon::ViewOnce, rect, 24.0 * scale, color);
        ui.set_opacity(old_opacity);
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(crate::i18n::gettext(
            app.locale,
            "The recipient can open this photo only once, on their phone.",
        ))
}
