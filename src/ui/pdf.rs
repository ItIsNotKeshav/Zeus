//! The PDF viewer, a peek: a large card that flies out of the document's
//! message over the dimmed window, and back into it when closed.
//! Its pages run one under another under a frosted toolbar with the page
//! being read, zoom, search, Save as and Open in another app. Search floats
//! in a frosted card under the toolbar and lights every match on the pages,
//! the current one most. Dragging over the pages selects their text, to
//! copy with Ctrl+C or the right button's menu.
//!
//! Only the pages on screen are drawn and asked for (see [`crate::pdf`]);
//! a page still rendering is a white sheet that its picture fades into.

use egui::{Align, Align2, Color32, CornerRadius, Layout, Rect, UiBuilder, Vec2, pos2, vec2};

use super::viewer_bar::{self, Back, Bar, Tool, Zoom};
use super::widgets::{self, FrostedPopup};
use crate::app::App;
use crate::model::Action;
use crate::pdf::{Failure, Layout as Pages, Load, Selection, Spot, Viewer};
use crate::theme::{self, Icon, Palette};

/// Height of the toolbar across the top of `window`: the viewers' shared
/// header, one row, or two in a narrow window.
pub(crate) fn header_height(window: Rect) -> f32 {
    super::viewer_bar::height(window.width())
}

/// Where a viewer is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// On the card over the chats.
    Card,
    /// In a tab of a document window (`ui::documents`). Only the focused
    /// pane's tab takes the keys.
    Tab { focused: bool },
}

impl Place {
    /// Height of the header across `area`.
    pub fn header(self, area: Rect) -> f32 {
        match self {
            Place::Card => header_height(area),
            Place::Tab { .. } => viewer_bar::TAB_HEADER,
        }
    }

    /// Whether the viewer takes the keys that scroll it.
    pub fn takes_keys(self) -> bool {
        matches!(self, Place::Card | Place::Tab { focused: true })
    }

    pub fn on_card(self) -> bool {
        self == Place::Card
    }
}
/// The search card's size and its distance from the header and the edge.
const SEARCH_WIDTH: f32 = 380.0;
const SEARCH_HEIGHT: f32 = 48.0;
const SEARCH_INSET: f32 = 12.0;
/// A page's corners.
const PAGE_RADIUS: u8 = 3;
/// A highlighter's yellow for the matches, and orange for the current one.
/// Pages are white in the Dark and Light themes alike, and a theme's accent
/// can be white or grey, so the marks keep their own colour.
pub(crate) const HIT: Color32 = Color32::from_rgba_premultiplied(110, 92, 0, 110);
pub(crate) const CURRENT_HIT: Color32 = Color32::from_rgb(255, 140, 0);
/// Selected text: a system-like blue, for the same reason.
const SELECTED: Color32 = Color32::from_rgba_premultiplied(0, 70, 160, 90);
/// The card's flight, as the media viewer's picture flies: a shade of
/// bounce, so it settles instead of stopping.
const FLIGHT_SECONDS: f64 = 0.4;
const FLIGHT_BOUNCE: f64 = 0.12;
/// Points one arrow key scrolls.
const LINE: f32 = 64.0;

/// What the view keeps between frames: where it is scrolled, the zoom it
/// was laid out at, and a scroll easing toward a place.
#[derive(Clone, Copy)]
struct View {
    offset: Vec2,
    zoom: f32,
    /// How wide the pages were laid out, 0 until they are.
    width: f32,
    /// Where a zoom keeps still on screen, when the pointer chose.
    anchor: Option<egui::Pos2>,
    glide: Option<Glide>,
    /// Whether a hit has been brought into view for the current query.
    revealed: bool,
}

#[derive(Clone, Copy)]
struct Glide {
    from: Vec2,
    to: Vec2,
    start: f64,
}

fn view_id(viewer: &Viewer) -> egui::Id {
    egui::Id::new((
        "pdf-view",
        viewer.path.as_path(),
        viewer.message.as_str(),
        viewer.window,
    ))
}

fn layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Foreground, egui::Id::new("pdf-viewer"))
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let now = ctx.input(|input| input.time);
    let palette = app.palette;
    let locale = app.locale;
    // A closed viewer flies back into its message, and is let go (its
    // pages with it) once it has landed.
    if let Some((closed, retired)) = app.pdf_retired.as_mut() {
        let mut ignored = Vec::new();
        let landed = peek(ctx, retired, &palette, locale, false, now, &mut ignored);
        if landed || now - *closed > 1.0 {
            forget(ctx, retired);
            app.pdf_retired = None;
        }
    }
    let Some(mut viewer) = app.pdf_viewer.take() else {
        return;
    };
    let mut actions = Vec::new();
    peek(ctx, &mut viewer, &palette, locale, true, now, &mut actions);
    app.pdf_viewer = Some(viewer);
    app.actions.extend(actions);
}

/// Where the card settles: most of the window, the margin around it growing
/// with the window, and never wider than a comfortable reading desk.
pub(crate) fn card_rect(window: Rect) -> Rect {
    let x = (window.width() * 0.06)
        .clamp(16.0, 96.0)
        .max((window.width() - 1280.0) / 2.0);
    let y = (window.height() * 0.05).clamp(12.0, 48.0);
    window.shrink2(vec2(x, y))
}

/// Where a document's card flies from: its card in its message, when it is
/// on screen.
pub(crate) fn source_rect(ctx: &egui::Context, chat: &str, message: &str) -> Option<Rect> {
    let id = super::conversation::bubble_id(chat, message).with("card");
    ctx.data(|data| data.get_temp::<Rect>(id))
        .filter(|rect| rect.is_positive() && ctx.content_rect().intersects(*rect))
}

/// How a document's card flies: the layer it draws on, the spring that
/// carries it, and the message card it leaves from.
pub(crate) struct Flight {
    pub layer: egui::LayerId,
    pub spring: egui::Id,
    pub source: Option<Rect>,
}

/// What became of a flying card this frame.
#[derive(Default)]
pub(crate) struct Landing {
    /// A closing card is home.
    pub landed: bool,
    /// Escape was pressed over the open card.
    pub escape: bool,
    /// The dimmed window around the open card was clicked.
    pub backdrop: bool,
}

/// Draws a document's card over the dimmed window, flying out of its
/// message as it opens (`open`) and back into it as it closes; `fresh`
/// starts a new flight from the message. `body` draws what is on the card,
/// given the card's settled rect and its corner radius: mid-flight it is
/// laid out at full size and scaled into place. The PDF viewer and the
/// Markdown reader share it, so both open and close alike.
pub(crate) fn fly(
    ctx: &egui::Context,
    flight: Flight,
    fresh: bool,
    palette: &Palette,
    open: bool,
    body: impl FnOnce(&mut egui::Ui, Rect, f32),
) -> Landing {
    // A new card's flight starts from the message. The spring otherwise
    // remembers where it last rested, and when: from there, a reopening
    // minutes later would have caught up at once and skipped the flight.
    if open && fresh {
        crate::motion::forget(ctx, flight.spring);
    }
    // Turning round mid-flight with the speed it has.
    let t = crate::motion::spring_from(
        ctx,
        flight.spring,
        if open { 1.0 } else { 0.0 },
        0.0,
        crate::motion::Spring::new(FLIGHT_SECONDS, FLIGHT_BOUNCE),
    );
    if !open && t <= 0.001 {
        crate::motion::forget(ctx, flight.spring);
        return Landing {
            landed: true,
            ..Landing::default()
        };
    }
    // The bounce may carry the flight past its ends; what fades does not.
    let shown = t.clamp(0.0, 1.0);
    let window = ctx.content_rect();
    let card = card_rect(super::frame::under_caption(ctx, window));
    // The card is laid out at its full size and drawn scaled into where the
    // flight has it: from the message's card to the settled one.
    let flying = match flight.source {
        Some(from) => Rect::from_min_max(from.min.lerp(card.min, t), from.max.lerp(card.max, t)),
        None => Rect::from_center_size(
            card.center(),
            card.size() * (theme::CLOSE_SCALE + (1.0 - theme::CLOSE_SCALE) * t),
        ),
    };
    let scale = (flying.width() / card.width()).max(0.01);
    let clip = Rect::from_center_size(card.center(), vec2(card.width(), flying.height() / scale));
    let radius = egui::lerp(10.0..=f32::from(theme::RADIUS_MENU), shown) / scale;
    let layer = flight.layer;
    let mut backdrop_shapes = 0;
    let mut backdrop_clicked = false;
    let response = egui::Modal::new(layer.id)
        .area(
            egui::Area::new(layer.id)
                .order(egui::Order::Foreground)
                .fixed_pos(window.min),
        )
        .frame(egui::Frame::new())
        .backdrop_color(Color32::TRANSPARENT)
        .show(ctx, |ui| {
            ui.set_min_size(window.size());
            // The window behind dims as the card arrives. It is not frosted:
            // a frost the size of the window held about 75 MB of render
            // targets for as long as the card was open.
            ui.painter()
                .rect_filled(window, 0.0, palette.shadow.gamma_multiply(shown));
            let (_, backdrop) = ui.allocate_exact_size(window.size(), egui::Sense::click());
            backdrop_shapes = ui
                .ctx()
                .graphics(|graphics| graphics.get(layer).map_or(0, |list| list.next_idx().0));
            let mut card_ui = ui.new_child(UiBuilder::new().max_rect(card));
            card_ui.set_clip_rect(clip);
            if !open {
                card_ui.disable();
            }
            // Clicks on the card stay on it.
            card_ui.interact(card, layer.id.with("card"), egui::Sense::click());
            let corners = CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8);
            card_ui
                .painter()
                .add(palette.float_shadow().as_shape(clip, corners));
            card_ui
                .painter()
                .rect_filled(clip, corners, palette.overlay);
            body(&mut card_ui, card, radius);
            card_ui.painter().rect_stroke(
                clip,
                corners,
                palette.glass_edge(),
                egui::StrokeKind::Inside,
            );
            backdrop_clicked = open && backdrop.clicked();
        });
    // Mid-flight, everything on the card is scaled into place; the
    // backdrop under it stays where it is.
    if (scale - 1.0).abs() > 0.001 || flying.center() != card.center() {
        let transform = egui::emath::TSTransform::new(
            flying.center().to_vec2() - card.center().to_vec2() * scale,
            scale,
        );
        ctx.graphics_mut(|graphics| {
            if let Some(list) = graphics.get_mut(layer) {
                for index in backdrop_shapes..list.next_idx().0 {
                    list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                        clipped.transform(transform);
                    });
                }
            }
        });
    }
    // Until the flight rests.
    if (t - if open { 1.0 } else { 0.0 }).abs() > 0.0005 {
        ctx.request_repaint();
    }
    Landing {
        landed: false,
        escape: open && response.should_close(),
        backdrop: backdrop_clicked,
    }
}

/// Draws `viewer` as a card over the dimmed window, flying out of
/// its message as it opens (`open`) and back into it as it closes. Returns
/// whether a closing card has landed.
fn peek(
    ctx: &egui::Context,
    viewer: &mut Viewer,
    palette: &Palette,
    locale: crate::i18n::Locale,
    open: bool,
    now: f64,
    actions: &mut Vec<Action>,
) -> bool {
    let fresh = open && std::mem::take(&mut viewer.fresh);
    let flight = Flight {
        layer: layer(),
        spring: egui::Id::new("pdf-peek"),
        source: source_rect(ctx, &viewer.chat, &viewer.message),
    };
    let id = view_id(viewer);
    let mut view = load_view(ctx, viewer);
    let landing = fly(ctx, flight, fresh, palette, open, |ui, card, radius| {
        contents(
            ui,
            viewer,
            &mut view,
            palette,
            locale,
            card,
            radius,
            Place::Card,
            now,
            actions,
        );
    });
    if landing.landed {
        return true;
    }
    if landing.backdrop {
        actions.push(Action::ClosePdf);
    }
    if landing.escape {
        actions.push(if viewer.search.open {
            Action::ClosePdfSearch
        } else {
            Action::ClosePdf
        });
    }
    ctx.data_mut(|data| data.insert_temp(id, view));
    false
}

fn load_view(ctx: &egui::Context, viewer: &Viewer) -> View {
    ctx.data(|data| data.get_temp::<View>(view_id(viewer)))
        .unwrap_or(View {
            offset: viewer.restore.unwrap_or(Vec2::ZERO),
            zoom: viewer.zoom,
            width: viewer.laid_width,
            anchor: None,
            glide: None,
            revealed: false,
        })
}

/// What a viewer shows inside `card`: the pages (or why not, or a spinner
/// until they are known), the header over them and the search card.
#[allow(clippy::too_many_arguments)]
fn contents(
    ui: &mut egui::Ui,
    viewer: &mut Viewer,
    view: &mut View,
    palette: &Palette,
    locale: crate::i18n::Locale,
    card: Rect,
    radius: f32,
    place: Place,
    now: f64,
    actions: &mut Vec<Action>,
) {
    // In the Light theme the field is a shade darker than the white
    // pages, so their edges show.
    if !palette.dark {
        let corners = CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8);
        ui.painter()
            .rect_filled(ui.clip_rect().intersect(card), corners, palette.tint(0.07));
    }
    let failure = match &viewer.load {
        Load::Failed(failure) => Some(*failure),
        Load::Opening | Load::Ready(_) => None,
    };
    // Until the pages are known, only the worker's answer is awaited.
    if viewer.pages().is_empty() {
        viewer.exchange(ui.ctx(), &[], 0..0, now);
    }
    let current = if !viewer.pages().is_empty() {
        stage(ui, viewer, view, palette, locale, card, place, now, actions)
    } else if let Some(failure) = failure {
        failed(ui, palette, locale, viewer, failure, card, place, actions);
        0
    } else {
        let middle = Rect::from_center_size(card.center(), Vec2::splat(32.0));
        theme::paint_spinner(ui, middle, 28.0, palette.secondary);
        0
    };
    header(
        ui, viewer, palette, locale, card, radius, current, place, actions,
    );
    search_card(ui, viewer, view, palette, locale, card, place, current);
}

/// Draws `viewer` filling `rect` of a document window (a popped-out PDF's
/// tab): the same pages, header and search as on the card.
#[allow(clippy::too_many_arguments)]
pub(crate) fn window(
    ui: &mut egui::Ui,
    viewer: &mut Viewer,
    rect: Rect,
    radius: f32,
    focused: bool,
    palette: &Palette,
    locale: crate::i18n::Locale,
    now: f64,
    actions: &mut Vec<Action>,
) {
    viewer.wake();
    let id = view_id(viewer);
    let mut view = load_view(ui.ctx(), viewer);
    // Named by the tab, so its scroll follows it to another pane or window.
    let mut inner = ui.new_child(UiBuilder::new().max_rect(rect).id(id.with("tab")));
    contents(
        &mut inner,
        viewer,
        &mut view,
        palette,
        locale,
        rect,
        radius,
        Place::Tab { focused },
        now,
        actions,
    );
    ui.ctx().data_mut(|data| data.insert_temp(id, view));
}

/// Forgets where the view of `viewer` was, for the next time it opens.
pub fn forget(ctx: &egui::Context, viewer: &Viewer) {
    let id = view_id(viewer);
    ctx.data_mut(|data| data.remove::<View>(id));
}

/// The pages, under the header: scrolled, zoomed, searched and selected.
/// Returns the page being read.
#[allow(clippy::too_many_arguments)]
fn stage(
    ui: &mut egui::Ui,
    viewer: &mut Viewer,
    view: &mut View,
    palette: &Palette,
    locale: crate::i18n::Locale,
    window: Rect,
    place: Place,
    now: f64,
    actions: &mut Vec<Action>,
) -> usize {
    let sizes = viewer.pages().to_vec();
    let width = window.width();
    let viewport_height = window.height();
    let enabled = ui.is_enabled();
    let header = place.header(window);
    // The wheel with Ctrl or Cmd, and a pinch, zoom about the pointer.
    if enabled && let Some((factor, anchor)) = zoom_input(ui, window, crate::pdf::ZOOM_STEP) {
        viewer.set_zoom(viewer.zoom * factor, now);
        view.anchor = Some(anchor);
    }
    let layout = Pages::new(&sizes, width, viewer.zoom, header);
    // Back where the document was left, once its pages are laid out.
    let mut offset = viewer.restore.take();
    let zoomed = (view.zoom - viewer.zoom).abs() > f32::EPSILON;
    let laid = if view.width > 0.0 { view.width } else { width };
    if zoomed || (laid - width).abs() > 0.5 {
        let before = Pages::new(&sizes, laid, view.zoom, header);
        // A resize (a window's, or a pane's as a split opens) keeps the line
        // at the top of the pages where it was, a zoom what it is about.
        let (from, to) = if zoomed {
            let anchor = view.anchor.take().unwrap_or(window.center()) - window.min;
            (anchor, anchor)
        } else {
            (vec2(laid / 2.0, header), vec2(width / 2.0, header))
        };
        let place = offset.unwrap_or(view.offset);
        offset = Some(rezoom(&sizes, &before, &layout, place, from, to));
        view.zoom = viewer.zoom;
        view.glide = None;
    }
    view.width = width;
    viewer.laid_width = width;
    let max_offset = (layout.size - window.size()).max(Vec2::ZERO);
    // A search hit, or a key, eases the pages to a place.
    if let Some((page, fraction)) = viewer.scroll_to.take()
        && page < sizes.len()
    {
        let rect = layout.page_rect(&sizes, page);
        let y = rect.top() + rect.height() * fraction - (viewport_height - header) * 0.35 - header;
        let mut to = view.offset;
        to.y = y;
        glide_to(view, to.clamp(Vec2::ZERO, max_offset), now);
    }
    if enabled
        && place.takes_keys()
        && let Some(to) = key_scroll(ui, view, viewport_height - header, layout.size.y)
    {
        glide_to(view, to.clamp(Vec2::ZERO, max_offset), now);
    }
    if let Some(glide) = view.glide {
        let seconds = theme::motion_time(ui.ctx(), theme::MOTION_PANEL);
        let t = if seconds > 0.0 {
            ((now - glide.start) as f32 / seconds).clamp(0.0, 1.0)
        } else {
            1.0
        };
        offset = Some(glide.from + (glide.to - glide.from) * theme::ease_out(t));
        if t >= 1.0 {
            view.glide = None;
        } else {
            ui.ctx().request_repaint();
        }
    }
    let mut scroll = egui::ScrollArea::both()
        .id_salt(view_id(viewer).with("pages"))
        .auto_shrink(false)
        .scroll_bar_rect(Rect::from_min_max(
            pos2(window.left(), window.top() + header),
            window.max,
        ));
    if let Some(offset) = offset {
        scroll = scroll.scroll_offset(offset.clamp(Vec2::ZERO, max_offset));
    }
    let mut stage_ui = ui.new_child(UiBuilder::new().max_rect(window));
    let ppp = ui.ctx().pixels_per_point();
    let max_side = ui.ctx().input(|input| input.max_texture_side);
    let output = scroll.show_viewport(&mut stage_ui, |ui, viewport| {
        ui.set_min_size(layout.size);
        let origin = ui.max_rect().min.to_vec2();
        let visible = layout.visible(&sizes, viewport.top(), viewport.bottom());
        let middle = layout.page_at(viewport.top() + header + (viewport.height() - header) / 2.0);
        for page in visible.clone() {
            let rect = layout.page_rect(&sizes, page).translate(origin);
            paint_page(ui, viewer, palette, locale, page, rect);
        }
        if viewer.search.open {
            paint_hits(ui, viewer, &layout, &sizes, visible.clone(), origin);
        }
        paint_selection(ui, viewer, &layout, &sizes, visible.clone(), origin);
        if enabled {
            let pages = OnScreen {
                layout: &layout,
                sizes: &sizes,
                origin,
            };
            let below_header =
                Rect::from_min_max(pos2(window.left(), window.top() + header), window.max);
            select_text(ui, viewer, &pages, below_header, palette, locale, actions);
        }
        let plan = |page: usize| {
            let points = sizes[page].x * layout.scale;
            crate::pdf::Plan::new(points, ppp, sizes[page].y / sizes[page].x, max_side)
        };
        let mut wanted = crate::pdf::wanted_pages(visible.clone(), sizes.len(), middle, plan);
        // Zoomed past what a whole page is rendered at, the part of each page
        // on screen comes sharp, after the pages on screen and before those
        // ahead.
        let details = visible.clone().filter_map(|page| {
            let plan = plan(page);
            plan.detailed().then(|| {
                let detail = crate::pdf::detail_region(
                    layout.page_rect(&sizes, page),
                    viewport,
                    plan.full,
                    sizes[page].y / sizes[page].x,
                )?;
                Some(crate::pdf::Want {
                    page,
                    width: plan.full,
                    detail: Some(detail),
                })
            })?
        });
        let at = visible.len().min(wanted.len());
        wanted.splice(at..at, details.collect::<Vec<_>>());
        (visible, middle, wanted)
    });
    view.offset = output.state.offset;
    viewer.offset = view.offset;
    // A copy asked for before its text was read, now that it is.
    if viewer.copy_ready() {
        actions.push(Action::CopyPdfText);
    }
    let (visible, middle, wanted) = output.inner;
    viewer.exchange(ui.ctx(), &wanted, visible, now);
    middle
}

/// Where to scroll after a zoom or a resize so the point that was under
/// `from` (from the stage's corner) is under `to`.
fn rezoom(
    sizes: &[Vec2],
    before: &Pages,
    after: &Pages,
    offset: Vec2,
    from: Vec2,
    to: Vec2,
) -> Vec2 {
    let point = offset + from;
    let page = before.page_at(point.y).min(sizes.len().saturating_sub(1));
    let ratio = after.scale / before.scale;
    let y = if sizes.is_empty() {
        point.y
    } else {
        let down = (point.y - before.tops[page]) / (sizes[page].y * before.scale);
        after.tops[page] + down * sizes[page].y * after.scale
    };
    let x = after.size.x / 2.0 + (point.x - before.size.x / 2.0) * ratio;
    (pos2(x, y) - to).to_vec2().max(Vec2::ZERO)
}

fn glide_to(view: &mut View, to: Vec2, now: f64) {
    view.glide = Some(Glide {
        from: view.offset,
        to,
        start: now,
    });
}

/// The keys that move through the pages, while nothing typed takes them:
/// the arrows a line, Page Up and Down and Space a screen, Home and End to
/// either end.
fn key_scroll(ui: &egui::Ui, view: &View, screen: f32, height: f32) -> Option<Vec2> {
    if ui.ctx().text_edit_focused() {
        return None;
    }
    let base = view.glide.map_or(view.offset, |glide| glide.to);
    ui.input_mut(|input| {
        use egui::{Key, Modifiers};
        let page = screen * 0.9;
        let mut to = None;
        if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
            to = Some(base.y + LINE);
        }
        if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
            to = Some(base.y - LINE);
        }
        if input.consume_key(Modifiers::NONE, Key::PageDown)
            || input.consume_key(Modifiers::NONE, Key::Space)
        {
            to = Some(base.y + page);
        }
        if input.consume_key(Modifiers::NONE, Key::PageUp)
            || input.consume_key(Modifiers::SHIFT, Key::Space)
        {
            to = Some(base.y - page);
        }
        if input.consume_key(Modifiers::NONE, Key::Home) {
            to = Some(0.0);
        }
        if input.consume_key(Modifiers::NONE, Key::End) {
            to = Some(height);
        }
        to.map(|y| vec2(base.x, y))
    })
}

/// The zoom a Ctrl or Cmd wheel or a pinch asks for over the stage, and the
/// point it is about. Each wheel notch is one `step`.
pub(crate) fn zoom_input(ui: &egui::Ui, area: Rect, step: f32) -> Option<(f32, egui::Pos2)> {
    let (touch, hover) = ui.input(|input| {
        (
            input.multi_touch().map(|touch| touch.center_pos),
            input.pointer.hover_pos(),
        )
    });
    let anchor = touch.or(hover)?;
    if !area.contains(anchor) {
        return None;
    }
    let (zoom_speed, line_speed) = ui.ctx().options(|options| {
        let input = &options.input_options;
        (input.scroll_zoom_speed, input.line_scroll_speed)
    });
    let factor = ui.input(|input| {
        let pinch = input.multi_touch().is_some()
            || input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Zoom(_)));
        let factor = input.zoom_delta();
        if pinch || factor == 1.0 {
            factor
        } else {
            // egui turns a Ctrl wheel into exp(speed * points); this makes
            // a notch one step.
            factor.powf(step.ln() / (zoom_speed * line_speed))
        }
    });
    (factor != 1.0).then_some((factor, anchor))
}

/// One page: a white sheet lifted off the field, its picture fading in once
/// rendered, a spinner until then, or a note if it could not be.
fn paint_page(
    ui: &egui::Ui,
    viewer: &Viewer,
    palette: &Palette,
    locale: crate::i18n::Locale,
    page: usize,
    rect: Rect,
) {
    let painter = ui.painter();
    let radius = CornerRadius::same(PAGE_RADIUS);
    painter.add(
        egui::epaint::Shadow {
            offset: [0, 2],
            blur: 14,
            spread: 0,
            color: palette.shadow.gamma_multiply(0.45),
        }
        .as_shape(rect, radius),
    );
    painter.rect_filled(rect, radius, Color32::WHITE);
    let id = view_id(viewer).with(("page", page));
    match viewer.texture(page) {
        Some(held) => {
            let shown = theme::animate(ui.ctx(), id, true, theme::MOTION_QUICK);
            egui::Image::from_texture((held.texture.id(), rect.size()))
                .corner_radius(radius)
                .tint(Color32::WHITE.gamma_multiply(shown))
                .paint_at(ui, rect);
            // The part on screen, sharp, over the page it sharpens.
            if let Some(detail) = viewer.detail(page) {
                let place = Rect::from_min_max(
                    rect.min + detail.place.min.to_vec2() * rect.size(),
                    rect.min + detail.place.max.to_vec2() * rect.size(),
                );
                let round = |left: bool, top: bool| {
                    let x = if left {
                        detail.place.min.x
                    } else {
                        1.0 - detail.place.max.x
                    };
                    let y = if top {
                        detail.place.min.y
                    } else {
                        1.0 - detail.place.max.y
                    };
                    if x <= 0.0 && y <= 0.0 { PAGE_RADIUS } else { 0 }
                };
                egui::Image::from_texture((detail.texture.id(), place.size()))
                    .corner_radius(CornerRadius {
                        nw: round(true, true),
                        ne: round(false, true),
                        sw: round(true, false),
                        se: round(false, false),
                    })
                    .tint(Color32::WHITE.gamma_multiply(shown))
                    .paint_at(ui, place);
            }
        }
        None if viewer.page_failed(page) => {
            theme::paint_icon(
                ui,
                Icon::CircleAlert,
                Rect::from_center_size(rect.center() - vec2(0.0, 12.0), Vec2::splat(24.0)),
                24.0,
                Color32::from_gray(150),
            );
            painter.text(
                rect.center() + vec2(0.0, 18.0),
                Align2::CENTER_CENTER,
                crate::i18n::gettext(locale, "This page could not be shown"),
                theme::regular(theme::TEXT_CAPTION),
                Color32::from_gray(110),
            );
        }
        None => {
            theme::animate(ui.ctx(), id, false, 0.0);
            let spinner = Rect::from_center_size(rect.center(), Vec2::splat(24.0));
            if ui.is_rect_visible(spinner) {
                theme::paint_spinner(ui, spinner, 20.0, Color32::from_gray(170));
            }
        }
    }
}

/// Lights the search's hits on the pages on screen; the current one more,
/// with an edge.
fn paint_hits(
    ui: &egui::Ui,
    viewer: &Viewer,
    layout: &Pages,
    sizes: &[Vec2],
    visible: std::ops::Range<usize>,
    origin: Vec2,
) {
    let hits = &viewer.search.hits;
    let first = hits.partition_point(|hit| hit.page < visible.start);
    let lit = theme::animate(
        ui.ctx(),
        view_id(viewer).with(("hit", viewer.search.current)),
        true,
        theme::MOTION_QUICK,
    );
    for (index, hit) in hits.iter().enumerate().skip(first) {
        if hit.page >= visible.end {
            break;
        }
        let page = layout.page_rect(sizes, hit.page).translate(origin);
        let current = index == viewer.search.current;
        for rect in &hit.rects {
            let rect = Rect::from_min_max(
                page.min + rect.min.to_vec2() * page.size(),
                page.min + rect.max.to_vec2() * page.size(),
            )
            .expand(1.5);
            let fill = if current {
                CURRENT_HIT.gamma_multiply(0.3 + 0.12 * lit)
            } else {
                HIT
            };
            ui.painter().rect_filled(rect, 3.0, fill);
            if current {
                ui.painter().rect_stroke(
                    rect,
                    3.0,
                    egui::Stroke::new(1.5, CURRENT_HIT.gamma_multiply(lit)),
                    egui::StrokeKind::Outside,
                );
            }
        }
    }
}

/// Where the pages lie in the scrolled content: what turns a point on
/// screen into a place on a page.
struct OnScreen<'a> {
    layout: &'a Pages,
    sizes: &'a [Vec2],
    /// The content's top left corner on screen.
    origin: Vec2,
}

impl OnScreen<'_> {
    /// The page under `point`, or the nearest one, and where on it.
    fn spot(&self, point: egui::Pos2) -> Option<Spot> {
        if self.sizes.is_empty() {
            return None;
        }
        let page = self
            .layout
            .page_at(point.y - self.origin.y)
            .min(self.sizes.len() - 1);
        let rect = self
            .layout
            .page_rect(self.sizes, page)
            .translate(self.origin);
        let at = ((point - rect.min) / rect.size()).to_pos2();
        Some(Spot { page, at })
    }
}

/// Dragging over the pages selects their text, a double click a word, and
/// a click elsewhere lets the selection go; the right button offers Copy
/// and Select all. The text is read the first time something is selected.
/// Dragging near the top or bottom of the pages scrolls them.
fn select_text(
    ui: &mut egui::Ui,
    viewer: &mut Viewer,
    pages: &OnScreen,
    area: Rect,
    palette: &Palette,
    locale: crate::i18n::Locale,
    actions: &mut Vec<Action>,
) {
    let content = Rect::from_min_size(pages.origin.to_pos2(), pages.layout.size);
    let area = content.intersect(area);
    if !area.is_positive() {
        return;
    }
    let response = ui.interact(
        area,
        view_id(viewer).with("select"),
        egui::Sense::click_and_drag(),
    );
    let pointer = response.interact_pointer_pos();
    if response.drag_started_by(egui::PointerButton::Primary) {
        let origin = ui.input(|input| input.pointer.press_origin()).or(pointer);
        if let Some(anchor) = origin.and_then(|point| pages.spot(point)) {
            viewer.select(Selection::Span {
                anchor,
                focus: anchor,
            });
        }
    }
    if response.dragged_by(egui::PointerButton::Primary)
        && let Some(point) = pointer
    {
        if let Some(focus) = pages.spot(point) {
            viewer.extend_selection(focus);
        }
        // Past the top or bottom edge, the pages scroll toward the pointer,
        // faster the further it is.
        const EDGE: f32 = 32.0;
        let over = if point.y < area.top() + EDGE {
            point.y - (area.top() + EDGE)
        } else if point.y > area.bottom() - EDGE {
            point.y - (area.bottom() - EDGE)
        } else {
            0.0
        };
        if over != 0.0 {
            let dt = ui.input(|input| input.stable_dt).min(0.1);
            ui.scroll_with_delta(vec2(0.0, -over.clamp(-200.0, 200.0) * dt * 12.0));
            ui.ctx().request_repaint();
        }
    }
    if response.double_clicked() {
        if let Some(spot) = pointer.and_then(|point| pages.spot(point)) {
            viewer.select(Selection::Word(spot));
        }
    } else if response.clicked() {
        viewer.clear_selection();
    }
    if let Some(hover) = response.hover_pos()
        && pages.spot(hover).is_some_and(|spot| viewer.over_text(spot))
    {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    let selected = viewer.selection().is_some();
    let gettext = |text| crate::i18n::gettext(locale, text);
    let (copy, all) = (gettext("Copy text"), gettext("Select all"));
    // Rows fill the menu, so it must be told how wide its labels are.
    let width = widgets::menu_width(ui, &[&copy, &all], true).max(180.0);
    egui::Popup::context_menu(&response)
        .width(width)
        .frame(widgets::menu_frame(palette))
        .show_frosted(ui.ctx(), |ui| {
            if widgets::menu_item_enabled(ui, palette, Some(Icon::Copy), &copy, selected) {
                actions.push(Action::CopyPdfText);
                ui.close();
            }
            if widgets::menu_item_inset(ui, palette, &all) {
                actions.push(Action::SelectAllPdfText);
                ui.close();
            }
        });
}

/// Lights the selected text on the pages on screen.
fn paint_selection(
    ui: &egui::Ui,
    viewer: &Viewer,
    layout: &Pages,
    sizes: &[Vec2],
    visible: std::ops::Range<usize>,
    origin: Vec2,
) {
    if viewer.selection().is_none() {
        return;
    }
    for page in visible {
        let rect = layout.page_rect(sizes, page).translate(origin);
        for line in viewer.selection_rects(page) {
            let line = Rect::from_min_max(
                rect.min + line.min.to_vec2() * rect.size(),
                rect.min + line.max.to_vec2() * rect.size(),
            );
            ui.painter().rect_filled(line, 2.0, SELECTED);
        }
    }
}

/// Why the document is not shown, and the way to read it anyway.
#[allow(clippy::too_many_arguments)]
fn failed(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: crate::i18n::Locale,
    viewer: &Viewer,
    failure: Failure,
    window: Rect,
    place: Place,
    actions: &mut Vec<Action>,
) {
    let (icon, title) = match failure {
        Failure::Locked => (
            Icon::Lock,
            crate::i18n::gettext(locale, "This PDF is protected with a password"),
        ),
        Failure::Unreadable => (
            Icon::CircleAlert,
            crate::i18n::gettext(locale, "This PDF can't be shown here"),
        ),
    };
    let body = Rect::from_center_size(window.center(), vec2(window.width().min(420.0), 200.0));
    let mut ui = ui.new_child(
        UiBuilder::new()
            .max_rect(body)
            .layout(Layout::top_down(Align::Center)),
    );
    theme::icon(&mut ui, icon, 40.0, palette.dim);
    ui.add_space(theme::SPACE_S);
    theme::text(
        &mut ui,
        title.as_ref(),
        theme::semibold(theme::TEXT_BODY + 2.0),
        palette.text,
    );
    ui.add_space(4.0);
    theme::text(
        &mut ui,
        crate::i18n::gettext(locale, "Open it in another app to read it.").as_ref(),
        theme::regular(theme::TEXT_BODY),
        palette.secondary,
    );
    ui.add_space(theme::SPACE_M);
    if theme::soft_button(
        &mut ui,
        palette,
        Some(Icon::ExternalLink),
        &crate::i18n::gettext(locale, "Open in another app"),
        false,
    )
    .clicked()
    {
        if place.on_card() {
            actions.push(Action::ClosePdf);
        }
        actions.push(Action::OpenFile(viewer.path.clone()));
    }
}

/// The frosted bar across the top, with the media viewer's controls: the way
/// back at the left, then the zoom, the document's name over the page being
/// read in the middle, and at the right search, then Save as, Open in another
/// app and (on the card) Pop out.
#[allow(clippy::too_many_arguments)]
fn header(
    ui: &mut egui::Ui,
    viewer: &mut Viewer,
    palette: &Palette,
    locale: crate::i18n::Locale,
    window: Rect,
    radius: f32,
    current: usize,
    place: Place,
    actions: &mut Vec<Action>,
) {
    let rect = Rect::from_min_max(
        window.min,
        pos2(window.right(), window.top() + place.header(window)),
    );
    let top = radius.round().clamp(0.0, 255.0) as u8;
    let corners = CornerRadius {
        nw: top,
        ne: top,
        sw: 0,
        se: 0,
    };
    ui.painter().add(super::glass::rounded(rect, radius));
    ui.painter()
        .rect_filled(rect, corners, palette.menu_glass());
    ui.painter()
        .hline(rect.x_range(), rect.bottom() - 0.5, palette.glass_edge());
    let gettext = |text| crate::i18n::gettext(locale, text).into_owned();
    let ready = !viewer.pages().is_empty();
    let zoom = ready.then(|| zoom_control(viewer, window.width(), locale));
    let searching = viewer.search.open;
    let find = if ready {
        vec![Tool {
            icon: Icon::Search,
            hint: gettext("Find in document (Ctrl+F)"),
            busy: false,
            active: searching,
            actions: vec![if searching {
                Action::ClosePdfSearch
            } else {
                Action::FindInPdf
            }],
        }]
    } else {
        Vec::new()
    };
    let mut open = Vec::new();
    if place.on_card() {
        open.push(Action::ClosePdf);
    }
    open.push(Action::OpenFile(viewer.path.clone()));
    let mut file = vec![
        Tool::new(
            Icon::Download,
            gettext("Save as…"),
            vec![Action::SaveAttachmentAs {
                path: viewer.path.clone(),
                name: viewer.title.clone(),
            }],
        ),
        Tool::new(Icon::ExternalLink, gettext("Open in default app"), open),
    ];
    if place.on_card() {
        file.push(Tool::new(
            Icon::PictureInPicture,
            gettext("Pop out (Shift+click for a new window)"),
            vec![Action::PopOutDocument],
        ));
    }
    let byline = match viewer.pages().len() {
        0 => None,
        count => Some(
            crate::i18n::gettext(locale, "Page {page} of {count}")
                .replace("{page}", &(current + 1).min(count).to_string())
                .replace("{count}", &count.to_string()),
        ),
    };
    let bar = Bar {
        inset: viewer_bar::EDGE,
        back: place.on_card().then(|| back(locale, Action::ClosePdf)),
        zoom,
        groups: vec![find, file],
        title: if place.on_card() {
            viewer.title.clone()
        } else {
            String::new()
        },
        byline,
        field: palette.overlay,
    };
    let mut row = ui.new_child(UiBuilder::new().max_rect(rect));
    viewer_bar::show(&mut row, palette, locale, bar, actions);
}

/// The round button that leaves a document's card, back to the chat.
pub(crate) fn back(locale: crate::i18n::Locale, close: Action) -> Back {
    Back {
        icon: Icon::ChevronLeft,
        hint: crate::i18n::gettext(locale, "Close (Esc)").into_owned(),
        actions: vec![close],
    }
}

/// The PDF's zoom capsule, as the media viewer's: its level reads Fit while
/// the pages fit the window and the scale they are drawn at otherwise, and
/// switches between fitting them and their original size.
fn zoom_control(viewer: &Viewer, width: f32, locale: crate::i18n::Locale) -> Zoom {
    let gettext = |text| crate::i18n::gettext(locale, text).into_owned();
    let actual = Pages::actual_zoom(viewer.pages(), width);
    let (label, hint, toggle) = if crate::pdf::is_fit(viewer.zoom) {
        (
            gettext("Fit"),
            gettext("Show at original size"),
            Action::ZoomPdf(actual / viewer.zoom),
        )
    } else {
        (
            format!("{:.0}%", viewer.zoom / actual * 100.0),
            gettext("Fit to the window (0)"),
            Action::ZoomPdf(0.0),
        )
    };
    Zoom {
        label,
        hint,
        toggle: Some(toggle),
        zoom_out: Action::ZoomPdf(1.0 / crate::pdf::ZOOM_STEP),
        zoom_in: Action::ZoomPdf(crate::pdf::ZOOM_STEP),
    }
}

/// The search card under the header, sliding and fading in as it opens and
/// out as it closes: the field, how many matches, and the way between them.
#[allow(clippy::too_many_arguments)]
fn search_card(
    ui: &mut egui::Ui,
    viewer: &mut Viewer,
    view: &mut View,
    palette: &Palette,
    locale: crate::i18n::Locale,
    window: Rect,
    place: Place,
    current: usize,
) {
    let open = theme::animate(
        ui.ctx(),
        view_id(viewer).with("search-open"),
        viewer.search.open,
        theme::MOTION_PANEL,
    );
    if open <= 0.0 {
        view.revealed = false;
        return;
    }
    // New text or a new query: count again, and bring the first match at
    // or after the page being read into view. A closing search has let its
    // text go and counts nothing.
    let changed = viewer.search.open && viewer.recount();
    if changed {
        view.revealed = false;
    }
    if !view.revealed && !viewer.search.hits.is_empty() && viewer.search.open {
        let hits = &viewer.search.hits;
        viewer.search.current = hits.partition_point(|hit| hit.page < current) % hits.len();
        viewer.reveal_current();
        view.revealed = true;
    }
    let (read, pages) = viewer.text_progress();
    let count = viewer.search.hits.len();
    let status = if !viewer.search.open || crate::pdf::fold_query(&viewer.search.query).is_empty() {
        String::new()
    } else if count > 0 {
        crate::i18n::gettext(locale, "{current} of {count}")
            .replace("{current}", &(viewer.search.current + 1).to_string())
            .replace("{count}", &count.to_string())
    } else if read < pages {
        crate::i18n::gettext(locale, "Searching…").into_owned()
    } else {
        crate::i18n::gettext(locale, "No matches").into_owned()
    };
    let card = SearchCard {
        id: view_id(viewer).with("search-field"),
        open: viewer.search.open,
        query: &mut viewer.search.query,
        focus: std::mem::take(&mut viewer.search.focus),
        status,
    };
    match search_card_ui(ui, palette, locale, window, place, open, card) {
        Some(SearchStep::Close) => viewer.close_search(),
        Some(SearchStep::Next) => viewer.step_hit(false),
        Some(SearchStep::Previous) => viewer.step_hit(true),
        None => {}
    }
}

/// What a press on the search card asks for.
pub(crate) enum SearchStep {
    Close,
    Next,
    Previous,
}

/// What the search card shows: its field's text and how the search stands.
pub(crate) struct SearchCard<'a> {
    /// The field's id.
    pub id: egui::Id,
    /// False while it closes: it fades out and takes no presses.
    pub open: bool,
    pub query: &'a mut String,
    /// Gives the field the keyboard.
    pub focus: bool,
    /// How many matches and which is current, or why there are none.
    pub status: String,
}

/// The frosted search card under a viewer's header, `open` of the way in:
/// the field, how many matches, and the way between them, Enter and
/// Shift+Enter included. The PDF viewer and the Markdown reader share it.
pub(crate) fn search_card_ui(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: crate::i18n::Locale,
    window: Rect,
    place: Place,
    open: f32,
    card: SearchCard,
) -> Option<SearchStep> {
    let SearchCard {
        id: field_id,
        open: searching,
        query,
        focus,
        status,
    } = card;
    let mut step = None;
    let width = SEARCH_WIDTH.min(window.width() - 2.0 * SEARCH_INSET);
    let rect = Rect::from_min_size(
        pos2(
            window.right() - SEARCH_INSET - width,
            window.top() + place.header(window) + SEARCH_INSET - 8.0 * (1.0 - open),
        ),
        vec2(width, SEARCH_HEIGHT),
    );
    let radius = f32::from(theme::RADIUS);
    let painter = ui.painter();
    painter.add(
        palette
            .float_shadow()
            .as_shape(rect, CornerRadius::same(theme::RADIUS)),
    );
    painter.add(super::glass::veil(rect, radius, open));
    painter.rect_filled(rect, radius, palette.menu_glass());
    painter.rect_stroke(rect, radius, palette.glass_edge(), egui::StrokeKind::Inside);
    let mut card = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(8.0, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    card.set_opacity(open);
    if !searching {
        card.disable();
    }
    let gettext = |text| crate::i18n::gettext(locale, text);
    if theme::icon_button(
        &mut card,
        Icon::X,
        16.0,
        palette.secondary,
        palette.text,
        &gettext("Close search (Esc)"),
    )
    .clicked()
    {
        step = Some(SearchStep::Close);
    }
    if theme::icon_button(
        &mut card,
        Icon::ChevronDown,
        16.0,
        palette.secondary,
        palette.text,
        &gettext("Next match (Enter)"),
    )
    .clicked()
    {
        step = Some(SearchStep::Next);
    }
    if theme::icon_button(
        &mut card,
        Icon::ChevronUp,
        16.0,
        palette.secondary,
        palette.text,
        &gettext("Previous match (Shift+Enter)"),
    )
    .clicked()
    {
        step = Some(SearchStep::Previous);
    }
    card.add_sized(
        vec2(76.0, SEARCH_HEIGHT),
        egui::Label::new(
            egui::RichText::new(status)
                .font(theme::regular(theme::TEXT_CAPTION))
                .color(palette.secondary),
        )
        .selectable(false),
    );
    if focus {
        card.memory_mut(|memory| memory.request_focus(field_id));
    }
    let field_width = card.available_width();
    let mut field = card.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(
                pos2(rect.left() + 8.0, rect.center().y - 17.0),
                vec2(field_width, 34.0),
            ))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let response = widgets::search_field(
        &mut field,
        palette,
        field_id,
        query,
        &gettext("Find in document"),
        field_width,
    );
    if response.lost_focus() && field.input(|input| input.key_pressed(egui::Key::Enter)) {
        let back = field.input(|input| input.modifiers.shift);
        step = Some(if back {
            SearchStep::Previous
        } else {
            SearchStep::Next
        });
        field.memory_mut(|memory| memory.request_focus(field_id));
    }
    if step.is_some() {
        ui.ctx().request_repaint();
    }
    step
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zoom_keeps_the_point_under_the_pointer() {
        let sizes = [vec2(600.0, 800.0), vec2(600.0, 800.0)];
        let before = Pages::new(&sizes, 648.0, 1.0, 56.0);
        let after = Pages::new(&sizes, 648.0, 2.0, 56.0);
        // The pointer over the middle of the second page, scrolled to it.
        let offset = vec2(0.0, before.tops[1] - 100.0);
        let anchor = vec2(324.0, 500.0);
        let point = offset + anchor;
        let down = (point.y - before.tops[1]) / 800.0;
        let moved = rezoom(&sizes, &before, &after, offset, anchor, anchor);
        let under = moved + anchor;
        assert!((under.y - (after.tops[1] + down * 1600.0)).abs() < 0.01);
        assert!(
            (under.x - after.size.x / 2.0).abs() < 0.01,
            "the centre stays the centre"
        );
    }
}
