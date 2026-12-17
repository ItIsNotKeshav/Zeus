//! Placeholders in the shape of what is loading, under a slow shimmer: the
//! whole window while Zeus starts, before its chats have loaded, and the
//! chat list's rows while the phone sends the first history. Once the
//! account is ready the window fades from the placeholders to the real
//! interface. With a screen reader attached they hold still and leave at
//! once.

use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Sense, Ui, pos2, vec2};

use crate::app::App;
use crate::theme::{self, Palette};

use super::{chats, tabbar};

/// Seconds one shimmer takes to cross the window.
const SHIMMER: f64 = 1.8;
/// How far the shimmer's highlight reaches either side of its centre, as a
/// share of the width it crosses.
const BAND: f32 = 0.18;
/// How much brighter a placeholder is at the shimmer's centre.
const LIFT: f32 = 0.7;
/// A row's picture, as the list draws it.
const AVATAR: f32 = 48.0;
/// The list's own inset from its column's left edge.
const LIST_INSET: f32 = 24.0;
/// Below this width the window shows the list alone, as a narrow window does.
const NARROW: f32 = 700.0;

fn id() -> egui::Id {
    egui::Id::new("startup-skeleton")
}

/// One frame of the placeholders' look: how opaque they are (1 while
/// showing, falling to 0 as they leave) and where the shimmer is.
struct Look<'a> {
    palette: &'a Palette,
    opacity: f32,
    /// The shimmer's centre, from 0 at the left edge to 1 at the right;
    /// `None` while it holds still.
    shimmer: Option<f32>,
    width: f32,
    left: f32,
}

impl Look<'_> {
    /// The colour of a placeholder at `at`: the text faintly over its
    /// background, brighter under the shimmer.
    fn bone(&self, at: Pos2) -> Color32 {
        let mut strength = 0.09;
        if let Some(centre) = self.shimmer {
            // Slanted, so the wave runs down and across.
            let x = (at.x - self.left + at.y * 0.25) / self.width.max(1.0);
            let distance = (x - centre) / BAND;
            strength *= 1.0 + LIFT * (-distance * distance).exp();
        }
        self.palette.text.gamma_multiply(strength * self.opacity)
    }

    fn fill(&self, color: Color32) -> Color32 {
        color.gamma_multiply(self.opacity)
    }

    fn bar(&self, painter: &Painter, rect: Rect) {
        painter.rect_filled(
            rect,
            CornerRadius::from(rect.height() / 2.0),
            self.bone(rect.center()),
        );
    }

    fn block(&self, painter: &Painter, rect: Rect, radius: u8) {
        painter.rect_filled(rect, CornerRadius::same(radius), self.bone(rect.center()));
    }

    fn dot(&self, painter: &Painter, centre: Pos2, radius: f32) {
        painter.circle_filled(centre, radius, self.bone(centre));
    }
}

/// The shimmer's position now, and a frame asked for to move it; `None`
/// while motion is reduced, when it holds still.
fn shimmer(ctx: &egui::Context) -> Option<f32> {
    if crate::motion::reduced(ctx) {
        return None;
    }
    crate::motion::request_frame_after(ctx, std::time::Duration::from_millis(33));
    let time = ctx.input(|input| input.time);
    // From just off the left edge to just off the right one.
    Some(((time % SHIMMER) / SHIMMER) as f32 * (1.0 + 2.0 * BAND) - BAND)
}

/// The whole window as placeholders while Zeus starts; `label`, what it
/// waits for, is said to a screen reader and not drawn.
pub fn window(app: &App, ui: &mut Ui, label: &str) {
    let ctx = ui.ctx().clone();
    // Shown at once, with nothing to fade in from; the animation is kept
    // running so `fade_out` can take it down from here.
    theme::animate(&ctx, id(), true, theme::MOTION_SCREEN);
    let opacity = 1.0;
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(app.palette.window))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            let response = ui.allocate_rect(rect, Sense::hover());
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, label));
            // Under the title bar Zeus draws too, which the chat list will
            // run up into.
            let window = ctx.content_rect();
            let painter = ui.painter().with_clip_rect(window);
            paint_window(&painter, window, app, opacity, shimmer(&ctx));
        });
}

/// Fades the placeholders out over whatever replaced them; nothing once
/// they have gone, or when the window never showed them.
pub fn fade_out(app: &App, ctx: &egui::Context) {
    let opacity = theme::animate(ctx, id(), false, theme::MOTION_SCREEN);
    if opacity <= 0.0 {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, id()));
    let rect = ctx.content_rect();
    painter.rect_filled(rect, 0, app.palette.window.gamma_multiply(opacity));
    paint_window(&painter, rect, app, opacity, shimmer(ctx));
}

fn paint_window(painter: &Painter, rect: Rect, app: &App, opacity: f32, shimmer: Option<f32>) {
    let palette = &app.palette;
    let look = Look {
        palette,
        opacity,
        shimmer,
        width: rect.width(),
        left: rect.left(),
    };
    let narrow = rect.width() < NARROW;
    let strip = super::frame::strip_height(painter.ctx());

    // The list column from the window's edge, with no rail before it: its
    // title, search field, filter chips and rows, and the tab bar floating
    // at its foot.
    let list_right = if narrow {
        rect.right()
    } else {
        (app.settings.sidebar_width + rect.left()).min(rect.right())
    };
    let list = Rect::from_min_max(rect.min, pos2(list_right, rect.bottom()));
    painter.rect_filled(list, 0, look.fill(palette.column()));
    let left = list.left() + LIST_INSET;
    let right = list.right() - LIST_INSET;
    let top = rect.top() + chats::HEADER_DROP + if narrow { strip } else { 0.0 };
    look.bar(
        painter,
        Rect::from_min_size(pos2(left, top + 16.0), vec2(96.0, 20.0)),
    );
    look.bar(
        painter,
        Rect::from_min_max(pos2(left, top + 64.0), pos2(right, top + 100.0)),
    );
    let mut x = left;
    for width in [40.0, 76.0, 72.0, 84.0] {
        if x + width > right {
            break;
        }
        look.bar(
            painter,
            Rect::from_min_size(pos2(x, top + 116.0), vec2(width, 28.0)),
        );
        x += width + 8.0;
    }
    // The rows stop above the tab bar, which floats over the list's end.
    rows(
        &look,
        painter,
        Rect::from_min_max(
            pos2(list.left(), top + 160.0),
            pos2(list.right(), list.bottom() - tabbar::RESERVE),
        ),
    );
    tab_bar(&look, painter, list);

    if narrow {
        return;
    }

    // The conversation card: a header, a few bubbles either side, and the
    // composer.
    let card = Rect::from_min_max(
        pos2(
            list.right() + chats::CARD_GAP,
            rect.top() + strip.max(chats::CARD_GAP),
        ),
        pos2(
            rect.right() - chats::CARD_GAP,
            rect.bottom() - chats::CARD_GAP,
        ),
    );
    if card.width() < 120.0 {
        return;
    }
    painter.rect_filled(
        card,
        super::chat_card_corners(rect.right() - card.right() <= chats::CARD_GAP + 1.0),
        look.fill(palette.panel),
    );
    let inner_left = card.left() + 20.0;
    let header = card.top() + chats::HEADER_DROP + 20.0;
    look.dot(painter, pos2(inner_left + 20.0, header + 4.0), 20.0);
    look.bar(
        painter,
        Rect::from_min_size(pos2(inner_left + 52.0, header - 8.0), vec2(140.0, 14.0)),
    );
    look.bar(
        painter,
        Rect::from_min_size(pos2(inner_left + 52.0, header + 12.0), vec2(72.0, 10.0)),
    );
    let composer = Rect::from_min_max(
        pos2(card.left() + 16.0, card.bottom() - 64.0),
        pos2(card.right() - 16.0, card.bottom() - 16.0),
    );
    look.bar(painter, composer);
    let bubbles = [(false, 0.42), (true, 0.30), (false, 0.24), (true, 0.48)];
    let mut y = composer.top() - 24.0;
    for (own, share) in bubbles.iter().rev() {
        let width = (card.width() * share).max(80.0);
        let height = 40.0;
        y -= height;
        if y < header + 60.0 {
            break;
        }
        let x = if *own {
            card.right() - 24.0 - width
        } else {
            card.left() + 24.0
        };
        look.block(
            painter,
            Rect::from_min_size(pos2(x, y), vec2(width, height)),
            super::widgets::BUBBLE_RADIUS,
        );
        y -= 12.0;
    }
}

/// The tab bar as a placeholder: a faint pill at the foot of the list
/// column, where the real one floats, with a dot for each of its tabs.
fn tab_bar(look: &Look<'_>, painter: &Painter, column: Rect) {
    let pill = tabbar::pill_rect(column);
    if pill.width() < tabbar::HEIGHT || pill.top() < column.top() {
        return;
    }
    look.bar(painter, pill);
    let tabs = 4;
    let step = pill.width() / tabs as f32;
    for index in 0..tabs {
        look.dot(
            painter,
            pos2(pill.left() + step * (index as f32 + 0.5), pill.center().y),
            10.0,
        );
    }
}

/// Chat-list rows as placeholders filling `rect`: a picture, a name, a
/// line of preview and a time, at the list's own row height.
fn rows(look: &Look<'_>, painter: &Painter, rect: Rect) {
    let left = rect.left() + LIST_INSET;
    let right = rect.right() - LIST_INSET;
    // Each row is a little shorter than the last, so they read as varied.
    let shares = [0.62, 0.48, 0.70, 0.54, 0.40, 0.66, 0.50, 0.58];
    let mut top = rect.top();
    let mut index = 0;
    while top + theme::ROW_HEIGHT <= rect.bottom() {
        let middle = top + theme::ROW_HEIGHT / 2.0;
        look.dot(painter, pos2(left + AVATAR / 2.0, middle), AVATAR / 2.0);
        let text_left = left + AVATAR + 12.0;
        let room = (right - text_left).max(0.0);
        let share = shares[index % shares.len()];
        look.bar(
            painter,
            Rect::from_min_size(
                pos2(text_left, middle - 14.0),
                vec2(room * share * 0.7, 12.0),
            ),
        );
        look.bar(
            painter,
            Rect::from_min_size(pos2(text_left, middle + 6.0), vec2(room * share, 10.0)),
        );
        look.bar(
            painter,
            Rect::from_min_size(pos2(right - 36.0, middle - 13.0), vec2(36.0, 10.0)),
        );
        top += theme::ROW_HEIGHT;
        index += 1;
    }
}

/// The chat list while the phone sends the first history: placeholder rows
/// under a shimmer, with `label` and `detail` said for a screen reader and
/// shown small beneath them.
pub fn list(ui: &mut Ui, palette: &Palette, label: &str, detail: &str) {
    let rect = ui.available_rect_before_wrap();
    let rows_rect = Rect::from_min_max(
        rect.min,
        pos2(
            rect.right(),
            (rect.top() + theme::ROW_HEIGHT * 6.0).min(rect.bottom()),
        ),
    );
    let response = ui.allocate_rect(rows_rect, Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Label, true, format!("{label}. {detail}"))
    });
    let look = Look {
        palette,
        opacity: 1.0,
        shimmer: shimmer(ui.ctx()),
        width: rect.width(),
        left: rect.left(),
    };
    rows(&look, ui.painter(), rows_rect);
    ui.add_space(8.0);
    ui.vertical_centered(|ui| {
        theme::text(ui, detail, theme::regular(12.0), palette.dim);
    });
}

/// How long a chat's first page may take before its transcript shows
/// placeholders. Most chats answer well within it, and a flash of bubbles
/// that leave at once reads as flicker.
pub const TRANSCRIPT_DELAY: f64 = 0.12;

/// A transcript as placeholders, bubbles on either side from the bottom of
/// `rect` up, while a chat's newest messages are read. `opacity` takes them
/// in and out; drawn over the transcript, so they fade out over the
/// messages that replace them, as the window's placeholders do.
pub fn transcript(
    ctx: &egui::Context,
    painter: &Painter,
    palette: &Palette,
    rect: Rect,
    opacity: f32,
) {
    if opacity <= 0.0 || rect.width() < 120.0 || rect.height() < 60.0 {
        return;
    }
    let look = Look {
        palette,
        opacity,
        shimmer: shimmer(ctx),
        width: rect.width(),
        left: rect.left(),
    };
    // Theirs and ours, short and long, one or two lines, so the column reads
    // as a conversation rather than a pattern.
    let bubbles = [
        (false, 0.46, 40.0),
        (true, 0.32, 40.0),
        (true, 0.52, 58.0),
        (false, 0.28, 40.0),
        (false, 0.56, 58.0),
        (true, 0.38, 40.0),
        (false, 0.34, 40.0),
        (true, 0.44, 58.0),
    ];
    let inset = 24.0;
    let mut bottom = rect.bottom() - 16.0;
    let mut index = 0;
    loop {
        let (own, share, height) = bubbles[index % bubbles.len()];
        let top = bottom - height;
        if top < rect.top() + 8.0 {
            break;
        }
        // As wide as real bubbles get on a wide panel, not wider.
        let width = ((rect.width() - 2.0 * inset) * share).clamp(80.0, 520.0 * share / 0.56);
        let left = if own {
            rect.right() - inset - width
        } else {
            rect.left() + inset
        };
        let bubble = Rect::from_min_size(pos2(left, top), vec2(width, height));
        // Solid underneath, as a real bubble is, so the wallpaper's doodles
        // do not show through the placeholder.
        painter.rect_filled(
            bubble,
            CornerRadius::same(super::widgets::BUBBLE_RADIUS),
            look.fill(palette.panel),
        );
        look.block(painter, bubble, super::widgets::BUBBLE_RADIUS);
        // A run of one side sits closer together than a change of side.
        let next_own = bubbles[(index + 1) % bubbles.len()].0;
        bottom = top - if next_own == own { 6.0 } else { 14.0 };
        index += 1;
    }
}
