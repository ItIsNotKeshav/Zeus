//! Windows of documents popped out of the main one (`app::documents`). Each
//! holds tabs, a PDF, a Markdown file or an Office file apiece, drawn by its
//! viewer as on the card, and can be split into panes with tabs of their own:
//! beside or above one another, and again inside those.
//!
//! A pane is a row of tabs over a rounded card with the document on show. The
//! pane with the keyboard has an accent outline while there is more than one,
//! and a handle in the gap between two resizes them, double-clicked to even
//! them out, as in the chat's split view.
//!
//! A tab is picked up by dragging it. Its card follows the pointer, and what
//! it is over makes way: a row of tabs opens a place for it, the middle of a
//! document takes it as a tab, and an edge lights up the half it would split
//! off. Let go outside every document window, it becomes a window of its own.
//! The platform gives a drag to the window it began in, wherever the pointer
//! goes, so places in other windows are found by where they are on screen;
//! where a platform does not say (Wayland), the tab's menu moves it instead.
//!
//! Like the chat pop-out, each window is an immediate viewport drawn with the
//! main window's frame. Where Zeus draws its own title bar, these windows have
//! it too (`super::frame`): the top row of tabs is their title bar.

use std::collections::HashMap;

use egui::{
    CornerRadius, Key, Modifiers, Pos2, Rect, Sense, Stroke, UiBuilder, Vec2, ViewportId, pos2,
    vec2,
};

use super::widgets::{self, FrostedPopup};
use crate::app::App;
use crate::app::documents::{
    Doc, DocCommand, DocWindow, Edge, GAP, Grip, MAX_DOC_WINDOWS, MIN_PANE, Pane, Spot, pdf_command,
};
use crate::i18n::Locale;
use crate::model::Action;
use crate::theme::{self, Icon, Palette};

/// The least a window shrinks to.
const MIN_SIZE: Vec2 = vec2(380.0, 420.0);
/// The row of tabs, and the room between it and the card under it.
const STRIP: f32 = 32.0;
const STRIP_GAP: f32 = 6.0;
/// How wide a tab grows and shrinks to share its row; past the least, the
/// row scrolls.
const TAB_WIDEST: f32 = 210.0;
const TAB_LEAST: f32 = 88.0;
const TAB_GAP: f32 = 4.0;
const TAB_ICON: f32 = 14.0;
const TAB_CLOSE: f32 = 22.0;
/// The Split button at the end of the row.
const SPLIT_BUTTON: f32 = 28.0;
/// A pane's corners, whose curve its toolbar is tall enough for.
const CARD_RADIUS: u8 = theme::RADIUS_CARD;
/// The most blocks a text has and still follows its pane as it resizes.
const FOLLOW_BLOCKS: usize = 120;
/// How far into a document, as a share of it, an edge takes a dropped tab.
const EDGE_REACH: f32 = 0.24;
/// How far the handle between panes reaches into them.
const GRIP_REACH: f32 = 3.0;

/// What a window keeps between frames about how it was drawn.
#[derive(Default)]
pub struct WindowView {
    /// Where each pane was drawn, for the next arrangement to start from.
    drawn: HashMap<u64, Rect>,
    /// Where each pane is settled: its row of tabs and its card.
    settled: Vec<Place>,
    /// The panes as last arranged, and the move to that arrangement.
    order: Vec<u64>,
    from: HashMap<u64, Rect>,
    moved_at: f64,
    /// How far each pane's row of tabs is scrolled, and the tab it was last
    /// scrolled to show.
    scroll: HashMap<u64, (f32, u64)>,
    /// The tabs drawn last frame, and those closed since, fading out.
    tabs: Vec<Seen>,
    gone: Vec<(Seen, f64)>,
}

/// A pane on screen.
#[derive(Clone, Copy, Debug)]
struct Place {
    pane: u64,
    strip: Rect,
    card: Rect,
    /// A tab's width with its gap, and where the row starts, scrolled.
    step: f32,
    start: f32,
    /// How many tabs the row holds besides the one being carried.
    count: usize,
}

/// A tab as it was drawn.
#[derive(Clone)]
struct Seen {
    tab: u64,
    title: String,
    rect: Rect,
}

/// A tab following the pointer.
#[derive(Clone)]
struct Carried {
    tab: u64,
    title: String,
    /// The window it was picked up in, whose pointer moves it.
    window: u64,
    /// Where on the tab it was picked up, and the tab's width.
    grab: Vec2,
    width: f32,
    /// The pointer in that window's own coordinates.
    pointer: Pos2,
    /// Where it would go, let go now.
    over: Option<Spot>,
    since: f64,
}

fn carried_id() -> egui::Id {
    egui::Id::new("document-tab-carried")
}

pub(crate) fn open_id() -> egui::Id {
    egui::Id::new("document-windows-open")
}

fn viewport(window: u64) -> ViewportId {
    ViewportId::from_hash_of(("zeus-document", window))
}

/// Whether a document window is open, so a document can open in its tabs.
pub(crate) fn any_open(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(open_id()).unwrap_or(false))
}

/// What drawing a window needs besides the window.
struct Draw<'a> {
    palette: Palette,
    locale: Locale,
    now: f64,
    carried: &'a mut Option<Carried>,
    commands: &'a mut Vec<DocCommand>,
    /// The other windows, by number and the title each shows.
    others: Vec<(u64, u64, String)>,
    /// Whether one more window may open.
    room: bool,
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let open = !app.doc_windows.is_empty();
    ctx.data_mut(|data| data.insert_temp(open_id(), open));
    if !open {
        ctx.data_mut(|data| data.remove::<Carried>(carried_id()));
        return;
    }
    let mut windows = std::mem::take(&mut app.doc_windows);
    let mut commands = Vec::new();
    let mut out = Vec::new();
    let mut toasts = Vec::new();
    let mut carried = ctx.data(|data| data.get_temp::<Carried>(carried_id()));
    carry(ctx, &windows, &mut carried, &mut commands);
    let titles: Vec<(u64, u64, String)> = windows
        .iter()
        .filter_map(|window| {
            let pane = window.focused()?;
            let title = pane.active_tab()?.doc.title().to_owned();
            Some((window.id, pane.id, title))
        })
        .collect();
    for window in &mut windows {
        let id = window.id;
        let title = titles
            .iter()
            .find(|(held, ..)| *held == id)
            .map_or("", |(.., title)| title.as_str());
        let least = window.root.least() + vec2(2.0 * GAP, 2.0 * GAP);
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size(window.size)
            .with_min_inner_size(least.max(MIN_SIZE));
        if let Some(at) = window.at {
            builder = builder.with_position(at);
        }
        let builder = super::frame::document_window(builder);
        let focus = std::mem::take(&mut window.focus);
        let mut draw = Draw {
            palette: app.palette,
            locale: app.locale,
            now: ctx.input(|input| input.time),
            carried: &mut carried,
            commands: &mut commands,
            others: titles
                .iter()
                .filter(|(held, ..)| *held != id)
                .cloned()
                .collect(),
            room: titles.len() < MAX_DOC_WINDOWS,
        };
        let mut front = false;
        ctx.show_viewport_immediate(viewport(id), builder, |ui, class| {
            let ctx = ui.ctx().clone();
            if class == egui::ViewportClass::Immediate
                && ctx.input(|input| input.viewport().close_requested())
            {
                draw.commands.push(DocCommand::CloseWindow(id));
                return;
            }
            if focus {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            front = ctx.input(|input| input.viewport().focused == Some(true));
            keys(&ctx, window, &mut draw);
            super::frame::begin_document(app, ui, title_row(ui.max_rect()));
            contents(ui, window, &mut draw, &mut out, &mut toasts);
            super::frame::finish_document(app, ui, title);
        });
        if front {
            app.doc_window_last = id;
        }
    }
    // Nothing adds a window while they are drawn: actions apply afterwards.
    windows.append(&mut app.doc_windows);
    app.doc_windows = windows;
    app.actions.extend(out);
    app.actions
        .extend(commands.into_iter().map(Action::DocumentWindow));
    for toast in toasts {
        app.pdf_toast(toast);
    }
    ctx.data_mut(|data| match carried {
        Some(carried) => {
            data.insert_temp(carried_id(), carried);
        }
        None => data.remove::<Carried>(carried_id()),
    });
}

// -- the window --------------------------------------------------------------

/// A window's top row of tabs with the margin over it, across the window: its
/// title bar, where Zeus draws that.
fn title_row(whole: Rect) -> Rect {
    whole.with_max_y((whole.top() + GAP - 2.0 + STRIP).min(whole.bottom()))
}

/// A pane's row of tabs beside the title bar's buttons, which take `room` at
/// each end of the window's top row. A pane gliding to or from the top gives
/// way as far as it reaches into that row.
fn beside_buttons(strip: Rect, area: Rect, whole: Rect, room: [f32; 2]) -> Rect {
    let share = (1.0 - (strip.top() - area.top()) / STRIP).clamp(0.0, 1.0);
    let left = (whole.left() + room[0] + TAB_GAP - strip.left()).max(0.0);
    let right = (strip.right() - (whole.right() - room[1] - TAB_GAP)).max(0.0);
    let left = if room[0] > 0.0 { left * share } else { 0.0 };
    let right = if room[1] > 0.0 { right * share } else { 0.0 };
    let min = (strip.left() + left).min(strip.right());
    Rect::from_min_max(
        pos2(min, strip.top()),
        pos2((strip.right() - right).max(min), strip.bottom()),
    )
}

fn contents(
    ui: &mut egui::Ui,
    window: &mut DocWindow,
    draw: &mut Draw,
    out: &mut Vec<Action>,
    toasts: &mut Vec<crate::app::documents::PdfToast>,
) {
    let palette = draw.palette;
    let ctx = ui.ctx().clone();
    let whole = ui.max_rect();
    ui.painter()
        .rect_filled(whole, 0.0, palette.column().to_opaque());
    let area = Rect::from_min_max(
        whole.min + vec2(GAP, GAP - 2.0),
        whole.max - Vec2::splat(GAP),
    );
    let buttons = super::frame::tab_row_room(&ctx);
    let (mut panes, mut grips) = (Vec::new(), Vec::new());
    window.root.layout(area, &mut panes, &mut grips);

    // Panes glide to a new arrangement from wherever they were drawn: one
    // split off grows out of its edge, and what stood beside one that closed
    // grows over its room.
    let order: Vec<u64> = panes.iter().map(|(id, _)| *id).collect();
    let view = &mut window.view;
    if order != view.order {
        view.from = std::mem::take(&mut view.drawn);
        view.moved_at = if view.order.is_empty() {
            f64::NEG_INFINITY
        } else {
            draw.now
        };
        view.order = order;
        view.scroll.retain(|pane, _| view.order.contains(pane));
    }
    let seconds = theme::motion_time(&ctx, theme::MOTION_PANEL);
    let t = if seconds > 0.0 {
        ((draw.now - view.moved_at) as f32 / seconds).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let moving = t < 1.0;
    if moving {
        ctx.request_repaint();
    }
    let t = theme::ease_out(t);
    view.drawn.clear();
    view.settled.clear();
    let mut places = Vec::with_capacity(panes.len());
    for (id, target) in panes {
        let from = view
            .from
            .get(&id)
            .copied()
            .unwrap_or_else(|| match window.arrived {
                Some((pane, edge)) if pane == id => edge.sliver(target),
                _ => target,
            });
        let rect = Rect::from_min_max(from.min.lerp(target.min, t), from.max.lerp(target.max, t));
        view.drawn.insert(id, rect);
        places.push((id, rect, target));
    }

    // A press anywhere in a pane gives it the keyboard.
    let pressed = ctx.input(|input| {
        input
            .pointer
            .primary_pressed()
            .then(|| input.pointer.press_origin())
            .flatten()
    });
    if let Some(origin) = pressed
        && ctx
            .layer_id_at(origin)
            .is_none_or(|layer| layer.order <= egui::Order::Middle)
        && let Some((id, ..)) = places.iter().find(|(_, rect, _)| rect.contains(origin))
    {
        window.pane = *id;
    }

    let split = places.len() > 1;
    let focused = window.pane;
    let number = window.id;
    let count = window.count();
    let mut seen = Vec::new();
    for (id, rect, target) in places {
        let DocWindow { root, view, .. } = &mut *window;
        let Some(pane) = root.pane_mut(id) else {
            continue;
        };
        let strip = Rect::from_min_size(rect.min, vec2(rect.width(), STRIP.min(rect.height())));
        let strip = beside_buttons(strip, area, whole, buttons);
        let card = Rect::from_min_max(
            pos2(
                rect.left(),
                (rect.top() + STRIP + STRIP_GAP).min(rect.bottom()),
            ),
            rect.max,
        );
        // A pane that grows shows its page as it will be from the start, in
        // the card's middle; one that shrinks takes its page along, unless
        // that would lay a long document out again on every frame.
        let settled = target.size() - vec2(0.0, STRIP + STRIP_GAP);
        let size = if pane.active_tab().is_some_and(|tab| follows(&tab.doc)) {
            settled.max(card.size())
        } else {
            settled
        };
        let page = Rect::from_min_size(pos2(card.center().x - size.x / 2.0, card.top()), size);
        let keyed = focused == id;
        document(
            ui, pane, card, page, keyed, split, draw, number, out, toasts,
        );
        let mut place = Place {
            pane: id,
            strip,
            card,
            step: 1.0,
            start: strip.left(),
            count: 0,
        };
        tabs(
            ui,
            pane,
            view,
            &mut place,
            Row {
                window: number,
                keyed: keyed || !split,
                alone: count == 1,
            },
            draw,
            &mut seen,
        );
        view.settled.push(place);
    }
    fade_gone(ui, window, seen, draw);
    if !moving {
        for grip in grips {
            handle(ui, window, grip, &palette);
        }
    }
    landing(ui, window, draw);
    ghost(&ctx, window.id, draw);
}

/// Whether a document is laid out quickly enough to follow its pane through a
/// change of size: a PDF, whose pages only scale, or a short text.
fn follows(doc: &Doc) -> bool {
    match doc {
        Doc::Pdf(_) => true,
        Doc::Markdown(reader) => reader.document.blocks.len() <= FOLLOW_BLOCKS,
    }
}

/// The document on show in `pane`: its viewer on the pane's `card`, laid out
/// over `page`.
#[allow(clippy::too_many_arguments)]
fn document(
    ui: &mut egui::Ui,
    pane: &mut Pane<Doc>,
    card: Rect,
    page: Rect,
    focused: bool,
    split: bool,
    draw: &mut Draw,
    window: u64,
    out: &mut Vec<Action>,
    toasts: &mut Vec<crate::app::documents::PdfToast>,
) {
    let palette = draw.palette;
    let ctx = ui.ctx().clone();
    let corners = CornerRadius::same(CARD_RADIUS);
    ui.painter()
        .rect_filled(card, corners, palette.overlay.to_opaque());
    let appear = |tab: u64| egui::Id::new(("document-tab-appear", tab));
    let active = pane.active;
    for tab in &mut pane.tabs {
        let number = tab.id;
        if number != active {
            theme::forget_motion(&ctx, appear(number));
            if let Doc::Pdf(viewer) = &mut tab.doc {
                viewer.rest(&ctx, draw.now);
            }
            continue;
        }
        if !card.is_positive() {
            continue;
        }
        let mut ui = ui.new_child(
            UiBuilder::new()
                .max_rect(page)
                .id(egui::Id::new(("document-tab", number))),
        );
        ui.set_clip_rect(card.intersect(ui.clip_rect()));
        // One tab gives way to the next with a short fade.
        ui.set_opacity(theme::appear(&ctx, appear(number), theme::MOTION_QUICK));
        let mut actions = Vec::new();
        let radius = f32::from(CARD_RADIUS);
        if focused {
            document_keys(&ctx, &tab.doc, &mut actions);
        }
        match &mut tab.doc {
            Doc::Pdf(viewer) => super::pdf::window(
                &mut ui,
                viewer,
                page,
                radius,
                focused,
                &palette,
                draw.locale,
                draw.now,
                &mut actions,
            ),
            Doc::Markdown(reader) => {
                if std::mem::take(&mut reader.fresh) {
                    reader.glide = None;
                }
                super::markdown::window(
                    &mut ui,
                    reader,
                    page,
                    radius,
                    focused,
                    &palette,
                    draw.locale,
                    draw.now,
                    &mut actions,
                );
            }
        }
        // The tab's own commands apply to its own viewer; the rest leave for
        // the app when they name their own target.
        for action in actions {
            match (action, &mut tab.doc) {
                (Action::ClosePdf | Action::CloseMarkdown, _) => {
                    draw.commands.push(DocCommand::CloseTab(number));
                }
                (
                    action @ (Action::FindInPdf
                    | Action::ClosePdfSearch
                    | Action::CopyPdfText
                    | Action::SelectAllPdfText
                    | Action::ZoomPdf(_)),
                    Doc::Pdf(viewer),
                ) => toasts.push(pdf_command(viewer, &action, &ctx)),
                (Action::ToggleMarkdownSource, Doc::Markdown(reader)) => {
                    if reader.office.is_none() {
                        reader.show_source = !reader.show_source;
                    }
                }
                (Action::ZoomMarkdown(factor), Doc::Markdown(reader)) => reader.zoom_by(factor),
                (Action::FindInMarkdown, Doc::Markdown(reader)) => reader.find(&ctx),
                (Action::CloseMarkdownSearch, Doc::Markdown(reader)) => reader.close_search(),
                // A file linked from a document opens beside it.
                (
                    Action::ViewDocument {
                        path,
                        title,
                        mime,
                        chat,
                        message,
                    },
                    _,
                ) => out.push(Action::OpenDocumentWindow {
                    path,
                    title,
                    mime,
                    chat,
                    message,
                    new_window: false,
                }),
                (action, _) if App::document_window_allows(&action) => out.push(action),
                _ => {}
            }
        }
    }
    // The card fades where its only tab has been picked up.
    let away = draw
        .carried
        .as_ref()
        .is_some_and(|held| held.window == window && held.tab == active);
    let veil = theme::animate(
        &ctx,
        egui::Id::new(("document-pane-away", pane.id)),
        away && pane.tabs.len() == 1,
        theme::MOTION_QUICK,
    );
    let painter = ui.painter().with_clip_rect(card.intersect(ui.clip_rect()));
    if veil > 0.0 {
        painter.rect_filled(
            card,
            corners,
            palette.column().to_opaque().gamma_multiply(0.6 * veil),
        );
    }
    let keyed = theme::animate(
        &ctx,
        egui::Id::new(("document-pane-focus", pane.id)),
        focused && split,
        theme::MOTION_QUICK,
    );
    super::rounded_clip::card(&ctx, card, corners);
    painter.rect_stroke(
        card,
        corners,
        Stroke::new(
            1.25 + 0.5 * keyed,
            palette
                .outline
                .lerp_to_gamma(palette.accent.gamma_multiply(0.9), keyed),
        ),
        egui::StrokeKind::Inside,
    );
}

/// The handle between two panes: dragged, it moves the split; double-clicked,
/// it evens it out.
fn handle(ui: &mut egui::Ui, window: &mut DocWindow, grip: Grip, palette: &Palette) {
    let id = egui::Id::new(("document-grip", grip.split));
    let (reach, cursor, room, start) = if grip.sideways {
        (
            vec2(GRIP_REACH, 0.0),
            egui::CursorIcon::ResizeHorizontal,
            grip.area.width(),
            grip.area.left(),
        )
    } else {
        (
            vec2(0.0, GRIP_REACH),
            egui::CursorIcon::ResizeVertical,
            grip.area.height(),
            grip.area.top(),
        )
    };
    let response = ui
        .interact(grip.gap.expand2(reach), id, Sense::click_and_drag())
        .on_hover_cursor(cursor);
    if response.dragged() {
        ui.ctx().set_cursor_icon(cursor);
        if let Some(pointer) = response.interact_pointer_pos() {
            let at = if grip.sideways { pointer.x } else { pointer.y };
            let ratio = (at - start - GAP / 2.0) / (room - GAP).max(1.0);
            window.root.set_ratio(grip.split, room, ratio);
        }
    }
    if response.double_clicked() {
        window.root.set_ratio(grip.split, room, 0.5);
    }
    let near = theme::animate(
        ui.ctx(),
        id.with("near"),
        response.hovered() || response.dragged(),
        theme::MOTION_QUICK,
    );
    let (long, thick) = (44.0 + 14.0 * near, 4.0 + near);
    let size = if grip.sideways {
        vec2(thick, long)
    } else {
        vec2(long, thick)
    };
    let colour = palette
        .text
        .gamma_multiply(0.18)
        .lerp_to_gamma(palette.accent, near);
    ui.painter()
        .rect_filled(Rect::from_center_size(grip.gap.center(), size), 2.5, colour);
}

// -- the tabs ----------------------------------------------------------------

/// What a row of tabs is told about its pane.
struct Row {
    window: u64,
    /// Its pane has the keyboard, or is the only one.
    keyed: bool,
    /// It holds the window's only tab.
    alone: bool,
}

/// The row of tabs over a pane's card, and the Split button at its end.
fn tabs(
    ui: &mut egui::Ui,
    pane: &Pane<Doc>,
    view: &mut WindowView,
    place: &mut Place,
    row: Row,
    draw: &mut Draw,
    seen: &mut Vec<Seen>,
) {
    let ctx = ui.ctx().clone();
    let strip = place.strip;
    let room = Rect::from_min_max(
        strip.min,
        pos2(
            (strip.right() - SPLIT_BUTTON - TAB_GAP).max(strip.left()),
            strip.bottom(),
        ),
    );
    let away = draw.carried.as_ref().map(|held| held.tab);
    let shown: Vec<_> = pane
        .tabs
        .iter()
        .filter(|tab| Some(tab.id) != away)
        .collect();
    // The place a carried tab would take is kept open for it.
    let gap = draw.carried.as_ref().and_then(|held| match held.over {
        Some(Spot::Tabs {
            pane: at, index, ..
        }) if at == pane.id => Some(index),
        _ => None,
    });
    let slots = shown.len() + usize::from(gap.is_some());
    let share = (room.width() + TAB_GAP) / slots.max(1) as f32 - TAB_GAP;
    let width = share.clamp(TAB_LEAST.min(room.width()), TAB_WIDEST);
    let step = width + TAB_GAP;
    let most = (slots as f32 * step - TAB_GAP - room.width()).max(0.0);

    // More tabs than fit scroll, by the wheel over them and to the one shown.
    let (scroll, revealed) = view.scroll.entry(pane.id).or_insert((0.0, 0));
    if ctx.input(|input| {
        input
            .pointer
            .hover_pos()
            .is_some_and(|pointer| strip.contains(pointer))
    }) {
        let wheel = ctx.input(|input| input.smooth_scroll_delta());
        *scroll -= wheel.x + wheel.y;
    }
    if *revealed != pane.active
        && let Some(at) = shown.iter().position(|tab| tab.id == pane.active)
    {
        *revealed = pane.active;
        let left = at as f32 * step;
        *scroll = scroll.clamp((left + width - room.width()).min(left), left);
    }
    *scroll = scroll.clamp(0.0, most);
    let eased = crate::motion::spring_to(
        &ctx,
        egui::Id::new(("document-tabs-scroll", pane.id)),
        *scroll,
        crate::motion::Spring::settling_in(f64::from(theme::MOTION_QUICK)),
    );
    place.step = step;
    place.start = room.left() - eased;
    place.count = shown.len();

    let spring = crate::motion::Spring::settling_in(f64::from(theme::MOTION_PANEL));
    for (index, tab) in shown.iter().enumerate() {
        let slot = index + usize::from(gap.is_some_and(|gap| index >= gap));
        let id = egui::Id::new(("document-tab-button", pane.id, tab.id));
        // Tabs slide to their place, and a new one opens out.
        let x = crate::motion::spring_to(&ctx, id.with("x"), slot as f32 * step, spring);
        let wide = crate::motion::spring_from(&ctx, id.with("w"), width, 0.0, spring);
        let rect = Rect::from_min_size(
            pos2(place.start + x, strip.top()),
            vec2(wide.max(1.0), strip.height()),
        );
        seen.push(Seen {
            tab: tab.id,
            title: tab.doc.title().to_owned(),
            rect,
        });
        tab_button(ui, pane, tab.id, tab.doc.title(), rect, room, &row, draw);
    }

    let button = Rect::from_center_size(
        pos2(strip.right() - SPLIT_BUTTON / 2.0, strip.center().y),
        Vec2::splat(SPLIT_BUTTON),
    );
    if strip.width() > SPLIT_BUTTON + TAB_LEAST {
        let mut corner = ui.new_child(
            UiBuilder::new()
                .max_rect(button)
                .id(egui::Id::new(("document-split", pane.id))),
        );
        let hint = crate::i18n::gettext(draw.locale, "Split (Ctrl+\\)");
        let response = theme::icon_button(
            &mut corner,
            Icon::Columns,
            SPLIT_BUTTON - theme::ICON_BUTTON_PAD,
            draw.palette.secondary,
            draw.palette.text,
            &hint,
        );
        let active = pane.active;
        let gettext = |text| crate::i18n::gettext(draw.locale, text);
        let labels = Edge::ALL.map(|edge| gettext(split_label(edge)));
        let detach = gettext("Move to new window");
        let mut names: Vec<&str> = labels.iter().map(|label| label.as_ref()).collect();
        names.push(&detach);
        let width = widgets::menu_width(ui, &names, true).max(180.0);
        egui::Popup::menu(&response)
            .width(width)
            .align(egui::RectAlign::BOTTOM_END)
            .frame(widgets::menu_frame(&draw.palette))
            .show_frosted(&ctx, |ui| {
                for (edge, label) in Edge::ALL.into_iter().zip(&labels) {
                    let icon = (edge == Edge::Right).then_some(Icon::Columns);
                    let clicked = match icon {
                        Some(_) => widgets::menu_item(ui, &draw.palette, icon, label),
                        None => widgets::menu_item_inset(ui, &draw.palette, label),
                    };
                    if clicked {
                        draw.commands.push(DocCommand::Split { tab: active, edge });
                        ui.close();
                    }
                }
                if !row.alone && draw.room {
                    widgets::menu_separator(ui, &draw.palette);
                    if widgets::menu_item(ui, &draw.palette, Some(Icon::PictureInPicture), &detach)
                    {
                        draw.commands.push(DocCommand::Move {
                            tab: active,
                            to: Spot::Window { at: None },
                        });
                        ui.close();
                    }
                }
            });
    }
}

fn split_label(edge: Edge) -> &'static str {
    match edge {
        Edge::Right => "Split right",
        Edge::Left => "Split left",
        Edge::Bottom => "Split down",
        Edge::Top => "Split up",
    }
}

/// One tab: click to show it, the middle button or its X to close it, the
/// right button for its menu, and a drag to carry it away.
#[allow(clippy::too_many_arguments)]
fn tab_button(
    ui: &mut egui::Ui,
    pane: &Pane<Doc>,
    tab: u64,
    title: &str,
    rect: Rect,
    room: Rect,
    row: &Row,
    draw: &mut Draw,
) {
    let palette = draw.palette;
    let ctx = ui.ctx().clone();
    let id = egui::Id::new(("document-tab-button", pane.id, tab));
    let clip = room.expand2(vec2(0.0, 2.0)).intersect(ui.clip_rect());
    let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).id(id.with("ui")));
    ui.set_clip_rect(clip);
    let active = pane.active == tab;
    let response = ui.interact(rect.intersect(clip), id, Sense::click_and_drag());
    theme::reveal_focus_in(&ui, &response);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            active,
            title,
        )
    });
    let hovered = response.contains_pointer() && draw.carried.is_none();
    let lit = theme::animate(
        &ctx,
        id.with("lit"),
        hovered || response.has_focus(),
        theme::MOTION_QUICK,
    );
    let on = theme::animate(&ctx, id.with("on"), active, theme::MOTION_QUICK);
    let keyed = theme::animate(
        &ctx,
        id.with("keyed"),
        active && row.keyed,
        theme::MOTION_QUICK,
    );
    let face = Face {
        rect,
        on,
        lit,
        keyed,
        // The X shows on the tab under the pointer and on the one shown.
        close: on.max(lit),
    };
    paint_tab(&mut ui, &palette, title, &face);
    theme::focus_outline(&ui, id, rect, f32::from(theme::RADIUS_CONTROL));

    let x = close_rect(rect);
    let close = ui
        .interact(x.intersect(clip), id.with("close"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let close_label = crate::i18n::gettext(draw.locale, "Close tab (Ctrl+W)");
    close.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &*close_label)
    });
    let over = theme::animate(
        &ctx,
        id.with("close-lit"),
        close.hovered() || close.has_focus(),
        theme::MOTION_QUICK,
    );
    if face.close > 0.0 {
        ui.painter()
            .rect_filled(x, 7.0, palette.tint(0.12).gamma_multiply(over));
        theme::paint_icon(
            &ui,
            Icon::X,
            x,
            13.0,
            palette
                .secondary
                .lerp_to_gamma(palette.text, over)
                .gamma_multiply(face.close),
        );
    }
    if close.clicked() || response.middle_clicked() {
        draw.commands.push(DocCommand::CloseTab(tab));
        return;
    }
    close.on_hover_text(&*close_label);
    if response.clicked() && !active {
        draw.commands.push(DocCommand::Show(tab));
    }
    if response.drag_started_by(egui::PointerButton::Primary)
        && draw.carried.is_none()
        && let Some(pointer) = ctx.input(|input| input.pointer.press_origin())
    {
        if !active {
            draw.commands.push(DocCommand::Show(tab));
        }
        *draw.carried = Some(Carried {
            tab,
            title: title.to_owned(),
            window: row.window,
            grab: pointer - rect.min,
            width: rect.width(),
            pointer,
            over: None,
            since: draw.now,
        });
    }
    tab_menu(&ui, &response, pane, tab, row, draw);
    if draw.carried.is_none() {
        response.on_hover_text(title);
    }
}

fn tab_menu(
    ui: &egui::Ui,
    response: &egui::Response,
    pane: &Pane<Doc>,
    tab: u64,
    row: &Row,
    draw: &mut Draw,
) {
    let palette = draw.palette;
    let locale = draw.locale;
    let gettext = |text| crate::i18n::gettext(locale, text);
    let close = gettext("Close tab");
    let others = gettext("Close other tabs");
    let labels = Edge::ALL.map(|edge| gettext(split_label(edge)));
    let detach = gettext("Move to new window");
    let windows: Vec<(u64, u64, String)> = draw
        .others
        .iter()
        .map(|(window, pane, title)| {
            // A long name would make a menu as wide as the window.
            let mut name: String = title.chars().take(28).collect();
            if name.len() < title.len() {
                name.push('…');
            }
            let label = gettext("Move to “{window}”").replace("{window}", &name);
            (*window, *pane, label)
        })
        .collect();
    let mut names: Vec<&str> = vec![&close, &others, &detach];
    names.extend(labels.iter().map(|label| label.as_ref()));
    names.extend(windows.iter().map(|(.., label)| label.as_str()));
    let width = widgets::menu_width(ui, &names, true).max(180.0);
    egui::Popup::context_menu(response)
        .width(width)
        .frame(widgets::menu_frame(&palette))
        .show_frosted(ui.ctx(), |ui| {
            let mut command = None;
            if widgets::menu_item(ui, &palette, Some(Icon::X), &close) {
                command = Some(DocCommand::CloseTab(tab));
            }
            if pane.tabs.len() > 1 && widgets::menu_item_inset(ui, &palette, &others) {
                command = Some(DocCommand::CloseOthers(tab));
            }
            widgets::menu_separator(ui, &palette);
            for (edge, label) in Edge::ALL.into_iter().zip(&labels) {
                let clicked = if edge == Edge::Right {
                    widgets::menu_item(ui, &palette, Some(Icon::Columns), label)
                } else {
                    widgets::menu_item_inset(ui, &palette, label)
                };
                if clicked {
                    command = Some(DocCommand::Split { tab, edge });
                }
            }
            let detaches = !row.alone && draw.room;
            if detaches || !windows.is_empty() {
                widgets::menu_separator(ui, &palette);
            }
            if detaches && widgets::menu_item(ui, &palette, Some(Icon::PictureInPicture), &detach) {
                command = Some(DocCommand::Move {
                    tab,
                    to: Spot::Window { at: None },
                });
            }
            for (window, pane, label) in &windows {
                if widgets::menu_item_inset(ui, &palette, label) {
                    command = Some(DocCommand::Move {
                        tab,
                        to: Spot::Tabs {
                            window: *window,
                            pane: *pane,
                            index: usize::MAX,
                        },
                    });
                }
            }
            if let Some(command) = command {
                draw.commands.push(command);
                ui.close();
            }
        });
}

/// How a tab is drawn this frame.
struct Face {
    rect: Rect,
    /// How much it is the one shown, is under the pointer, and has the
    /// keyboard in its pane.
    on: f32,
    lit: f32,
    keyed: f32,
    /// How much of its X shows, whose room the title then leaves.
    close: f32,
}

fn close_rect(tab: Rect) -> Rect {
    Rect::from_center_size(
        pos2(tab.right() - TAB_CLOSE / 2.0 - 5.0, tab.center().y),
        Vec2::splat(TAB_CLOSE),
    )
}

fn paint_tab(ui: &mut egui::Ui, palette: &Palette, title: &str, face: &Face) {
    let rect = face.rect;
    let radius = CornerRadius::same(theme::RADIUS_CONTROL);
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        radius,
        palette
            .tint(theme::TINT_HOVER)
            .gamma_multiply(face.lit * (1.0 - face.on)),
    );
    if face.on > 0.0 {
        painter.rect(
            rect,
            radius,
            palette.overlay.to_opaque().gamma_multiply(face.on),
            Stroke::new(1.0, palette.outline.gamma_multiply(face.on)),
            egui::StrokeKind::Inside,
        );
    }
    let colour = palette
        .secondary
        .lerp_to_gamma(palette.text, face.on.max(0.6 * face.lit));
    let icon = Rect::from_center_size(
        pos2(rect.left() + 12.0 + TAB_ICON / 2.0, rect.center().y),
        Vec2::splat(TAB_ICON),
    );
    let mut inner = ui.new_child(UiBuilder::new().max_rect(rect));
    inner.set_clip_rect(rect.shrink2(vec2(4.0, 0.0)).intersect(ui.clip_rect()));
    theme::paint_icon(
        &inner,
        Icon::FileText,
        icon,
        TAB_ICON,
        palette.secondary.lerp_to_gamma(palette.accent, face.keyed),
    );
    let left = icon.right() + 7.0;
    let right = egui::lerp(
        rect.right() - 10.0..=close_rect(rect).left() - 2.0,
        face.close,
    );
    if right - left > 8.0 {
        let line = widgets::line(
            &inner,
            title,
            theme::medium(theme::TEXT_CONTROL),
            colour,
            right - left,
            1,
        );
        line.paint(
            &inner,
            pos2(left, rect.center().y - line.size().y / 2.0),
            colour,
        );
    }
}

/// Tabs closed since the last frame close up and fade where they stood.
fn fade_gone(ui: &mut egui::Ui, window: &mut DocWindow, seen: Vec<Seen>, draw: &Draw) {
    let carried = draw.carried.as_ref().map(|held| held.tab);
    let seconds = f64::from(theme::motion_time(ui.ctx(), theme::MOTION_QUICK));
    let before = std::mem::replace(&mut window.view.tabs, seen);
    for tab in before {
        if !window.holds(tab.tab) && Some(tab.tab) != carried {
            window.view.gone.push((tab, draw.now));
        }
    }
    window
        .view
        .gone
        .retain(|(_, at)| draw.now - at < seconds && draw.now >= *at);
    for (tab, at) in &window.view.gone {
        let left = 1.0 - theme::ease_out(((draw.now - at) / seconds) as f32);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(tab.rect));
        ui.set_opacity(left);
        let rect = Rect::from_min_size(
            tab.rect.min,
            vec2(tab.rect.width() * left, tab.rect.height()),
        );
        paint_tab(
            &mut ui,
            &draw.palette,
            &tab.title,
            &Face {
                rect,
                on: 0.0,
                lit: 1.0,
                keyed: 0.0,
                close: 0.0,
            },
        );
        ui.ctx().request_repaint();
    }
}

// -- carrying a tab ----------------------------------------------------------

/// Moves the carried tab with its window's pointer, finds what it is over,
/// and lets it go there once the button is up.
fn carry(
    ctx: &egui::Context,
    windows: &[DocWindow],
    carried: &mut Option<Carried>,
    commands: &mut Vec<DocCommand>,
) {
    let Some(held) = carried.as_mut() else {
        return;
    };
    let source = viewport(held.window);
    if !windows
        .iter()
        .any(|window| window.id == held.window && window.holds(held.tab))
    {
        *carried = None;
        return;
    }
    let (pointer, down) = ctx.input_for(source, |input| {
        (input.pointer.interact_pos(), input.pointer.primary_down())
    });
    if let Some(pointer) = pointer {
        held.pointer = pointer;
    }
    held.over =
        spot(ctx, windows, held).filter(|spot| App::document_tab_moves(windows, held.tab, *spot));
    if !down {
        if let Some(to) = held.over {
            commands.push(DocCommand::Move { tab: held.tab, to });
        }
        *carried = None;
    }
    ctx.request_repaint();
}

/// A window's place on the screen in pixels, and how many a point takes:
/// windows on screens of different scales share only those.
fn on_screen(ctx: &egui::Context, window: u64) -> Option<(Pos2, Vec2, f32)> {
    ctx.input_for(viewport(window), |input| {
        let scale = input.pixels_per_point();
        input
            .viewport()
            .inner_rect
            .map(|rect| ((rect.min.to_vec2() * scale).to_pos2(), rect.size(), scale))
    })
}

/// The pointer of the carried tab in the coordinates of `window`, when the
/// platform says where windows are.
fn pointer_in(ctx: &egui::Context, held: &Carried, window: u64) -> Option<Pos2> {
    if window == held.window {
        return Some(held.pointer);
    }
    let (from, _, scale) = on_screen(ctx, held.window)?;
    let (to, _, other) = on_screen(ctx, window)?;
    Some(((from + held.pointer.to_vec2() * scale - to) / other).to_pos2())
}

/// What the carried tab is over: the window it came from first, which is in
/// front, then the others.
fn spot(ctx: &egui::Context, windows: &[DocWindow], held: &Carried) -> Option<Spot> {
    let (own, rest): (Vec<_>, Vec<_>) = windows.iter().partition(|window| window.id == held.window);
    for window in own.into_iter().chain(rest) {
        let Some(pointer) = pointer_in(ctx, held, window.id) else {
            continue;
        };
        let size = ctx.input_for(viewport(window.id), |input| input.content_rect());
        if !size.contains(pointer) {
            continue;
        }
        let place = window
            .view
            .settled
            .iter()
            .find(|place| place.strip.union(place.card).contains(pointer))?;
        // The carried tab's middle, which is what the eye places.
        let middle = pointer.x - held.grab.x + held.width / 2.0;
        let edges = Edge::ALL.map(|edge| splits(ctx, window, place.pane, edge).is_some());
        return Some(spot_in(window.id, place, pointer, middle, edges));
    }
    let at = on_screen(ctx, held.window).map(|(corner, _, scale)| {
        // The tab lands under the pointer, below the new window's title bar.
        (corner.to_vec2() / scale + held.pointer.to_vec2() - held.grab - vec2(GAP, GAP + 30.0))
            .to_pos2()
    });
    Some(Spot::Window { at })
}

/// What `pointer` is over in a pane. `middle` is the carried tab's own, and
/// `edges` says which of [`Edge::ALL`] have room for a new pane.
fn spot_in(window: u64, place: &Place, pointer: Pos2, middle: f32, edges: [bool; 4]) -> Spot {
    let pane = place.pane;
    if pointer.y < place.card.top() {
        let index = ((middle - place.start) / place.step).floor().max(0.0) as usize;
        return Spot::Tabs {
            window,
            pane,
            index: index.min(place.count),
        };
    }
    let card = place.card;
    let x = (pointer.x - card.left()) / card.width().max(1.0);
    let y = (pointer.y - card.top()) / card.height().max(1.0);
    let near = Edge::ALL
        .into_iter()
        .zip(edges)
        .filter(|(_, room)| *room)
        .map(|(edge, _)| {
            let depth = match edge {
                Edge::Left => x,
                Edge::Right => 1.0 - x,
                Edge::Top => y,
                Edge::Bottom => 1.0 - y,
            };
            (edge, depth)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .filter(|(_, depth)| *depth < EDGE_REACH);
    match near {
        Some((edge, _)) => Spot::Edge { window, pane, edge },
        None => Spot::Tabs {
            window,
            pane,
            index: place.count,
        },
    }
}

/// Whether a pane has room for another on its `edge`: `Some(None)` when it
/// does, `Some` of the size its window must grow to when that would do, and
/// `None` when the screen has no room for it.
fn splits(ctx: &egui::Context, window: &DocWindow, pane: u64, edge: Edge) -> Option<Option<Vec2>> {
    let Some(place) = window.view.settled.iter().find(|place| place.pane == pane) else {
        // Not drawn yet: nothing says there is no room.
        return Some(None);
    };
    let held = place.strip.union(place.card).size();
    let (size, monitor, fixed) = ctx.input_for(viewport(window.id), |input| {
        let info = input.viewport();
        (
            input.content_rect().size(),
            info.monitor_size,
            info.maximized == Some(true) || info.fullscreen == Some(true),
        )
    });
    let along = |size: Vec2| if edge.sideways() { size.x } else { size.y };
    let short = 2.0 * along(MIN_PANE) + GAP - along(held);
    if short <= 1.0 {
        return Some(None);
    }
    // The pane takes a share of what the window gains.
    let grown = along(size) + (short * along(size) / along(held).max(1.0)).ceil();
    let most = monitor.map_or(f32::INFINITY, |monitor| along(monitor) - 40.0);
    (!fixed && grown <= most).then(|| {
        Some(if edge.sideways() {
            vec2(grown, size.y)
        } else {
            vec2(size.x, grown)
        })
    })
}

/// Grows a window whose `pane` is too small to share with one on its `edge`.
pub(crate) fn make_room(ctx: &egui::Context, window: &DocWindow, pane: u64, edge: Edge) {
    if let Some(Some(size)) = splits(ctx, window, pane, edge) {
        ctx.send_viewport_cmd_to(viewport(window.id), egui::ViewportCommand::InnerSize(size));
    }
}

/// Lights up where the carried tab would land: the half of a pane it would
/// split off, or the whole document it would join as a tab. It glides from
/// one to the next.
fn landing(ui: &egui::Ui, window: &DocWindow, draw: &Draw) {
    let ctx = ui.ctx();
    let id = egui::Id::new(("document-landing", window.id));
    let target = draw.carried.as_ref().and_then(|held| {
        let (pane, edge) = match held.over? {
            Spot::Edge {
                window: at,
                pane,
                edge,
            } if at == window.id => (pane, Some(edge)),
            Spot::Tabs {
                window: at, pane, ..
            } if at == window.id => (pane, None),
            _ => return None,
        };
        let place = window
            .view
            .settled
            .iter()
            .find(|place| place.pane == pane)?;
        let pointer = pointer_in(ctx, held, window.id)?;
        let rect = match edge {
            Some(edge) => edge.half(place.card),
            // Over the tabs, the place opening between them says it.
            None if place.card.contains(pointer) => place.card,
            None => return None,
        };
        Some(rect.shrink(6.0))
    });
    let sides = [id.with("l"), id.with("t"), id.with("r"), id.with("b")];
    let last = id.with("last");
    if let Some(rect) = target {
        ctx.data_mut(|data| data.insert_temp(last, rect));
    }
    let shown = theme::animate(ctx, id, target.is_some(), theme::MOTION_QUICK);
    if shown <= 0.0 {
        for side in sides {
            crate::motion::forget(ctx, side);
        }
        return;
    }
    let Some(rect) = target.or_else(|| ctx.data(|data| data.get_temp::<Rect>(last))) else {
        return;
    };
    let spring = crate::motion::Spring::settling_in(f64::from(theme::MOTION_PANEL));
    let ease = |side: usize, value: f32| crate::motion::spring_to(ctx, sides[side], value, spring);
    let rect = Rect::from_min_max(
        pos2(ease(0, rect.left()), ease(1, rect.top())),
        pos2(ease(2, rect.right()), ease(3, rect.bottom())),
    );
    let accent = draw.palette.accent;
    let radius = CornerRadius::same(theme::RADIUS_CARD);
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, id));
    painter.rect(
        rect,
        radius,
        accent.gamma_multiply(0.16 * shown),
        Stroke::new(1.5, accent.gamma_multiply(0.8 * shown)),
        egui::StrokeKind::Inside,
    );
}

/// The carried tab under the pointer, in whichever window it is over.
fn ghost(ctx: &egui::Context, window: u64, draw: &Draw) {
    let Some(held) = draw.carried.as_ref() else {
        return;
    };
    let Some(pointer) = pointer_in(ctx, held, window) else {
        return;
    };
    if window == held.window {
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    let rect = Rect::from_min_size(pointer - held.grab, vec2(held.width, STRIP));
    if !rect.intersects(ctx.content_rect()) {
        return;
    }
    let seconds = theme::motion_time(ctx, theme::MOTION_QUICK);
    let lift = if seconds > 0.0 {
        theme::ease_out(((draw.now - held.since) as f32 / seconds).clamp(0.0, 1.0))
    } else {
        1.0
    };
    egui::Area::new(egui::Id::new(("document-tab-ghost", window)))
        .order(egui::Order::Tooltip)
        .fixed_pos(rect.min)
        .constrain(false)
        .interactable(false)
        .fade_in(false)
        .show(ctx, |ui| {
            ui.painter().add(
                draw.palette
                    .float_shadow()
                    .as_shape(rect, CornerRadius::same(theme::RADIUS_CONTROL)),
            );
            ui.set_opacity(0.75 + 0.2 * lift);
            paint_tab(
                ui,
                &draw.palette,
                &held.title,
                &Face {
                    rect,
                    on: 1.0,
                    lit: 0.0,
                    keyed: 1.0,
                    close: 0.0,
                },
            );
        });
}

// -- keys --------------------------------------------------------------------

/// A document window's keys for its tabs and panes: Ctrl+W closes the tab,
/// Ctrl+Tab and Ctrl+Page Down step to the next and with Shift, or Ctrl+Page
/// Up, to the one before, Ctrl+1 to 8 pick one and Ctrl+9 the last. Ctrl+\
/// splits the pane to the right and with Shift below, F6 goes to the next
/// pane, and Escape puts a carried tab back.
fn keys(ctx: &egui::Context, window: &mut DocWindow, draw: &mut Draw) {
    if draw
        .carried
        .as_ref()
        .is_some_and(|held| held.window == window.id)
        && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
    {
        *draw.carried = None;
    }
    let Some(pane) = window.focused() else {
        return;
    };
    let commands = &mut *draw.commands;
    let mut step = 0;
    ctx.input_mut(|input| {
        let shifted = Modifiers::COMMAND | Modifiers::SHIFT;
        let control = Modifiers::CTRL;
        if input.consume_key(Modifiers::COMMAND, Key::W) {
            commands.push(DocCommand::CloseTab(pane.active));
        }
        let back = input.consume_key(control | Modifiers::SHIFT, Key::Tab)
            || input.consume_key(control, Key::PageUp);
        let on = input.consume_key(control, Key::Tab) || input.consume_key(control, Key::PageDown);
        if (back || on)
            && let Some(tab) = pane.neighbour(if back { -1 } else { 1 })
        {
            commands.push(DocCommand::Show(tab));
        }
        let numbers = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
        ];
        for (index, key) in numbers.into_iter().enumerate() {
            if input.consume_key(Modifiers::COMMAND, key)
                && let Some(tab) = pane.tabs.get(index)
            {
                commands.push(DocCommand::Show(tab.id));
            }
        }
        if input.consume_key(Modifiers::COMMAND, Key::Num9)
            && let Some(tab) = pane.tabs.last()
        {
            commands.push(DocCommand::Show(tab.id));
        }
        // Shift may turn the key into the bar above it.
        let below =
            input.consume_key(shifted, Key::Backslash) || input.consume_key(shifted, Key::Pipe);
        if below || input.consume_key(Modifiers::COMMAND, Key::Backslash) {
            commands.push(DocCommand::Split {
                tab: pane.active,
                edge: if below { Edge::Bottom } else { Edge::Right },
            });
        }
        if input.consume_key(Modifiers::SHIFT, Key::F6) {
            step = -1;
        } else if input.consume_key(Modifiers::NONE, Key::F6) {
            step = 1;
        }
    });
    if step != 0 {
        let ids: Vec<u64> = window.root.panes().iter().map(|pane| pane.id).collect();
        if let Some(at) = ids.iter().position(|id| *id == window.pane) {
            let next = (at as isize + step).rem_euclid(ids.len() as isize) as usize;
            window.pane = ids[next];
        }
    }
}

/// The keys of the document that has the keyboard: +, - and 0 zoom, with Ctrl
/// or alone while nothing typed takes them, as in the media viewer; in a
/// PDF, Escape closes the search, Ctrl+F searches and Ctrl+A and Ctrl+C
/// select and copy the text; in Markdown (and a Word, Excel or PowerPoint
/// file), Escape closes the search, Ctrl+F searches and Ctrl+U shows the
/// source.
fn document_keys(ctx: &egui::Context, doc: &Doc, actions: &mut Vec<Action>) {
    let typing = ctx.text_edit_focused();
    ctx.input_mut(|input| {
        match doc {
            Doc::Pdf(viewer) => {
                if viewer.search.open && input.consume_key(Modifiers::NONE, Key::Escape) {
                    actions.push(Action::ClosePdfSearch);
                }
                if input.consume_key(Modifiers::COMMAND, Key::F) {
                    actions.push(Action::FindInPdf);
                }
                if !typing {
                    if viewer.selection().is_some()
                        && input
                            .events
                            .iter()
                            .any(|event| matches!(event, egui::Event::Copy))
                    {
                        actions.push(Action::CopyPdfText);
                        // Text swept in another pane is not copied over it.
                        input
                            .events
                            .retain(|event| !matches!(event, egui::Event::Copy));
                    }
                    if input.consume_key(Modifiers::COMMAND, Key::A) {
                        actions.push(Action::SelectAllPdfText);
                    }
                }
                actions.extend(
                    super::viewer_bar::zoom_keys(input, typing)
                        .into_iter()
                        .map(super::viewer_bar::pdf_zoom),
                );
            }
            Doc::Markdown(reader) => {
                if reader.search.open && input.consume_key(Modifiers::NONE, Key::Escape) {
                    actions.push(Action::CloseMarkdownSearch);
                }
                if input.consume_key(Modifiers::COMMAND, Key::F) {
                    actions.push(Action::FindInMarkdown);
                }
                if input.consume_key(Modifiers::COMMAND, Key::U) {
                    actions.push(Action::ToggleMarkdownSource);
                }
                actions.extend(
                    super::viewer_bar::zoom_keys(input, typing)
                        .into_iter()
                        .map(super::viewer_bar::markdown_zoom),
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place() -> Place {
        Place {
            pane: 7,
            strip: Rect::from_min_size(pos2(8.0, 6.0), vec2(800.0, STRIP)),
            card: Rect::from_min_size(pos2(8.0, 44.0), vec2(800.0, 900.0)),
            step: 214.0,
            start: 8.0,
            count: 2,
        }
    }

    fn tabs(index: usize) -> Spot {
        Spot::Tabs {
            window: 1,
            pane: 7,
            index,
        }
    }

    #[test]
    fn a_row_of_tabs_leaves_the_title_bars_buttons_their_room() {
        let whole = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let area = Rect::from_min_max(pos2(8.0, 6.0), pos2(792.0, 592.0));
        let row = |left, top, right| Rect::from_min_max(pos2(left, top), pos2(right, top + STRIP));
        let room = [0.0, 138.0];
        // Alone, or the right one of two, it ends before the buttons.
        let alone = beside_buttons(row(8.0, 6.0, 792.0), area, whole, room);
        assert_eq!(alone.x_range(), egui::Rangef::new(8.0, 658.0));
        let right = beside_buttons(row(404.0, 6.0, 792.0), area, whole, room);
        assert_eq!(right.x_range(), egui::Rangef::new(404.0, 658.0));
        // The left one, one lower down, and one under hidden buttons keep
        // their whole row.
        for (strip, room) in [
            (row(8.0, 6.0, 396.0), room),
            (row(8.0, 300.0, 792.0), room),
            (row(8.0, 6.0, 792.0), [0.0; 2]),
        ] {
            assert_eq!(beside_buttons(strip, area, whole, room), strip);
        }
    }

    #[test]
    fn a_carried_tab_goes_between_the_tabs_it_is_over() {
        let over = |middle| spot_in(1, &place(), pos2(middle, 20.0), middle, [true; 4]);
        assert_eq!(over(20.0), tabs(0));
        assert_eq!(over(300.0), tabs(1));
        // Past the last tab, and off the row's left end.
        assert_eq!(over(790.0), tabs(2));
        assert_eq!(over(-40.0), tabs(0));
    }

    #[test]
    fn an_edge_splits_and_the_middle_joins() {
        let over = |x, y, room| spot_in(1, &place(), pos2(x, y), x, room);
        let edge = |edge| Spot::Edge {
            window: 1,
            pane: 7,
            edge,
        };
        assert_eq!(over(30.0, 500.0, [true; 4]), edge(Edge::Left));
        assert_eq!(over(790.0, 500.0, [true; 4]), edge(Edge::Right));
        assert_eq!(over(400.0, 60.0, [true; 4]), edge(Edge::Top));
        assert_eq!(over(400.0, 930.0, [true; 4]), edge(Edge::Bottom));
        assert_eq!(over(400.0, 500.0, [true; 4]), tabs(2));
        // An edge without room for another pane takes it as a tab.
        assert_eq!(over(790.0, 500.0, [false; 4]), tabs(2));
    }
}
