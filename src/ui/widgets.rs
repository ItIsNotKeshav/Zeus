//! Shared avatars, fields, menus, and badges.

use std::path::Path;

use egui::{
    Align, Color32, CornerRadius, Layout, Rect, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::bidi;
use crate::emoji;
use crate::model::Delivery;
use crate::theme::{self, Icon, Palette};

/// Laid-out text and its color emoji placements.
pub struct Line {
    pub galley: std::sync::Arc<egui::Galley>,
    placements: Vec<String>,
    accessible_text: String,
}

impl Line {
    pub fn size(&self) -> Vec2 {
        self.galley.size()
    }

    pub fn paint(&self, ui: &Ui, pos: egui::Pos2, fallback: Color32) {
        let response = ui.interact(
            Rect::from_min_size(pos, self.size()),
            ui.id()
                .with(("painted-text", pos.x.to_bits(), pos.y.to_bits())),
            Sense::hover(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Label,
                ui.is_enabled(),
                &self.accessible_text,
            )
        });
        ui.painter().galley(pos, self.galley.clone(), fallback);
        emoji::paint(ui, &self.galley, pos, &self.placements);
    }
}

/// Lays out text within `width` and `max_rows`, with an ellipsis and color emoji.
pub fn line(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: Color32,
    width: f32,
    max_rows: usize,
) -> Line {
    let single = text.lines().next().unwrap_or_default();
    if max_rows == 1 && single.chars().any(bidi::is_strong_rtl) {
        return rtl_line(ui, text, single, font, color, width);
    }
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    job.wrap.max_rows = max_rows;
    // Break anywhere for single-line ellipsis; wrap multi-line text at words.
    job.wrap.break_anywhere = max_rows == 1;
    job.wrap.overflow_character = Some('…');
    let mut placements = Vec::new();
    let format = egui::TextFormat::simple(font, color);
    emoji::append(
        ui,
        &mut job,
        &mut placements,
        if max_rows == 1 { single } else { text },
        &format,
    );
    let galley = bidi::layout_job(ui, job);
    Line {
        galley,
        placements,
        accessible_text: text.to_owned(),
    }
}

/// One line of text holding right-to-left script, cut to `width` by its
/// logical end. egui cuts a line in the order it lays glyphs out, which for
/// Arabic and Hebrew is already the visual one, so its ellipsis replaced a
/// letter mid-line and the reordered line overflowed its width (#72). The
/// longest start of the text that fits beside an ellipsis is laid out
/// whole instead, so the ellipsis ends the text as a reader expects.
fn rtl_line(
    ui: &Ui,
    text: &str,
    single: &str,
    font: egui::FontId,
    color: Color32,
    width: f32,
) -> Line {
    let format = egui::TextFormat::simple(font, color);
    let layout = |shown: &str| {
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        job.wrap.max_rows = 1;
        let mut placements = Vec::new();
        emoji::append(ui, &mut job, &mut placements, shown, &format);
        (bidi::layout_job(ui, job), placements)
    };
    let (mut galley, mut placements) = layout(single);
    if galley.size().x > width {
        let ends: Vec<usize> = single
            .char_indices()
            .map(|(at, _)| at)
            .skip(1)
            .chain(std::iter::once(single.len()))
            .collect();
        // Longest prefix, in characters, that fits with the ellipsis.
        let (mut low, mut high) = (0, ends.len());
        let mut best = layout("…");
        while low < high {
            let middle = (low + high).div_ceil(2);
            let shown = format!("{}…", single[..ends[middle - 1]].trim_end());
            let candidate = layout(&shown);
            if candidate.0.size().x <= width {
                best = candidate;
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        (galley, placements) = best;
    }
    Line {
        galley,
        placements,
        accessible_text: text.to_owned(),
    }
}

/// How long a [`scrolling_text`] rests at each end before it moves.
const SCROLL_REST: f64 = 3.0;
/// The average speed of a [`scrolling_text`] crossing, in points a second.
const SCROLL_SPEED: f64 = 40.0;
/// How wide the faded edge of a [`scrolling_text`] is where the text is cut.
const SCROLL_FADE: f32 = 24.0;

/// Where a line `overflow` points wider than its room is `elapsed` seconds
/// after it appeared: how far it has moved left, and how long until it next
/// needs repainting. It rests at its start, eases across to its end, rests
/// there, and eases back, over and over.
fn scroll_offset(elapsed: f64, overflow: f32) -> (f32, Option<std::time::Duration>) {
    if overflow <= 0.0 {
        return (0.0, None);
    }
    let travel = f64::from(overflow) / SCROLL_SPEED;
    let cycle = 2.0 * (SCROLL_REST + travel);
    let phase = elapsed.max(0.0) % cycle;
    let crossing = |at: f64| {
        let t = (at / travel).clamp(0.0, 1.0);
        // Smoothstep: starts and stops gently, as fast as SCROLL_SPEED on average.
        (t * t * (3.0 - 2.0 * t)) as f32 * overflow
    };
    let rest = |left: f64| Some(std::time::Duration::from_secs_f64(left));
    if phase < SCROLL_REST {
        (0.0, rest(SCROLL_REST - phase))
    } else if phase < SCROLL_REST + travel {
        (
            crossing(phase - SCROLL_REST),
            Some(std::time::Duration::ZERO),
        )
    } else if phase < 2.0 * SCROLL_REST + travel {
        (overflow, rest(2.0 * SCROLL_REST + travel - phase))
    } else {
        let back = phase - 2.0 * SCROLL_REST - travel;
        (overflow - crossing(back), Some(std::time::Duration::ZERO))
    }
}

/// One line of text with color emoji that never leaves the room it is
/// given. Text too wide for it scrolls from end to end, resting at each,
/// and fades into `background` wherever it is cut instead of ending in an
/// ellipsis. Right-to-left text starts at its right edge, where it begins.
pub fn scrolling_text(
    ui: &mut Ui,
    text: &str,
    font: egui::FontId,
    color: Color32,
    background: Color32,
) -> egui::Response {
    let width = ui.available_width().max(1.0);
    let line = line(ui, text, font, color, f32::INFINITY, 1);
    let (rect, response) = ui.allocate_exact_size(
        vec2(line.size().x.min(width), line.size().y),
        Sense::hover(),
    );
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, ui.is_enabled(), text));
    let overflow = line.size().x - rect.width();
    // The clock starts when this text shows here, and again whenever it was
    // missing from the previous pass (the view closed, or the text changed).
    let id = response.id.with(text);
    let now = ui.input(|input| input.time);
    let pass = ui.ctx().cumulative_pass_nr();
    let since = ui.ctx().data_mut(|data| {
        let (since, seen) = data.get_temp_mut_or(id, (now, pass));
        if *seen + 1 < pass {
            *since = now;
        }
        *seen = pass;
        *since
    });
    let (travelled, repaint) = scroll_offset(now - since, overflow);
    // How much of the line is hidden past the left edge.
    let offset = if bidi::base_rtl(text.lines().next().unwrap_or_default()) {
        overflow.max(0.0) - travelled
    } else {
        travelled
    };
    if let Some(after) = repaint {
        // Decorative: stepped while a screen reader is attached.
        crate::motion::request_frame_after(ui.ctx(), after);
    }
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let mut clipped = ui.new_child(UiBuilder::new().max_rect(rect));
    clipped.set_clip_rect(rect.intersect(ui.clip_rect()));
    let origin = pos2(rect.left() - offset, rect.top());
    clipped.painter().galley(origin, line.galley.clone(), color);
    emoji::paint(&clipped, &line.galley, origin, &line.placements);
    // Each edge fades in as the text starts to run past it.
    let fade = SCROLL_FADE.min(rect.width() / 3.0);
    let strength = |hidden: f32| (hidden / fade).clamp(0.0, 1.0);
    if offset > 0.0 {
        fade_left(
            &clipped,
            rect,
            fade,
            background.gamma_multiply(strength(offset)),
        );
    }
    if overflow - offset > 0.0 {
        fade_right(
            &clipped,
            rect,
            fade,
            background.gamma_multiply(strength(overflow - offset)),
        );
    }
    response
}

/// Allocates one truncated line with color emoji.
pub fn rich_text(ui: &mut Ui, text: &str, font: egui::FontId, color: Color32) -> egui::Response {
    let width = ui.available_width().max(1.0);
    let line = line(ui, text, font, color, width, 1);
    let (rect, response) = ui.allocate_exact_size(line.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        line.paint(ui, rect.min, color);
    }
    response
}

/// Selectable version of [`rich_text`].
pub fn selectable_rich_text(
    ui: &mut Ui,
    text: &str,
    font: egui::FontId,
    color: Color32,
) -> egui::Response {
    let width = ui.available_width().max(1.0);
    let line = line(ui, text, font, color, width, 1);
    let (rect, response) = ui.allocate_exact_size(line.size(), Sense::CLICK | Sense::DRAG);
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, ui.is_enabled(), text));
    // Register emoji placements so copied text restores the original sequences.
    if let Some(rows) = ui.ctx().data(|data| {
        data.get_temp::<std::sync::Arc<std::sync::Mutex<Vec<crate::transcript::Row>>>>(
            egui::Id::new("copy-rows"),
        )
    }) {
        rows.lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(crate::transcript::Row {
                header: String::new(),
                body: line.galley.text().to_owned(),
                placements: line.placements.clone(),
                ..Default::default()
            });
    }
    if ui.is_rect_visible(rect) {
        egui::text_selection::LabelSelectionState::label_text_selection(
            ui,
            &response,
            rect.min,
            line.galley.clone(),
            color,
            egui::Stroke::NONE,
        );
        crate::emoji::paint(ui, &line.galley, rect.min, &line.placements);
    }
    response
}

/// An image for a local file, registered so egui's caches for it can be
/// released once it leaves the screen.
pub fn file_image(ui: &Ui, path: &Path) -> egui::Image<'static> {
    let uri = crate::util::image_uri(path);
    crate::image_cache::touch(ui.ctx(), &uri);
    egui::Image::new(uri)
}

/// An image for a local picture drawn at about `size` points, decoded no
/// larger than that rather than at full size. Viewers that zoom use
/// [`file_image`].
pub fn fitted_image(ui: &Ui, path: &Path, size: Vec2) -> egui::Image<'static> {
    egui::Image::new(crate::image_cache::fit_uri(ui.ctx(), path, size))
}

/// Like [`fitted_image`], for a sticker found still (`picker::moves`), which
/// then decodes off the interface thread even as a WebP.
pub fn fitted_sticker(ui: &Ui, path: &Path, size: Vec2) -> egui::Image<'static> {
    egui::Image::new(crate::image_cache::fit_still_uri(ui.ctx(), path, size))
}

/// Like [`fitted_image`], for a picture shown whole within `bounds` points
/// rather than cropped to fill them: decoded only as large as it fits.
pub fn fitted_image_within(ui: &Ui, path: &Path, bounds: Vec2) -> egui::Image<'static> {
    egui::Image::new(crate::image_cache::fit_uri_within(ui.ctx(), path, bounds))
}

/// Round profile picture, or id-colored initials when no picture is available.
pub fn avatar(
    ui: &mut Ui,
    palette: &Palette,
    name: &str,
    id: &str,
    size: f32,
    picture: Option<&Path>,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint_avatar(ui, palette, rect, name, id, picture);
    }
    response
}

/// An avatar that acts as a button. It must be created clickable: first
/// creating it for hover and then calling `interact` registers the same id
/// twice, and the unfocusable first registration makes egui drop keyboard
/// focus from it on every frame.
pub fn clickable_avatar(
    ui: &mut Ui,
    palette: &Palette,
    name: &str,
    id: &str,
    size: f32,
    picture: Option<&Path>,
    label: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    theme::reveal_focus(&response);
    theme::focus_outline(ui, response.id, rect, size / 2.0);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        paint_avatar(ui, palette, rect, name, id, picture);
    }
    response
}

pub fn paint_avatar(
    ui: &Ui,
    palette: &Palette,
    rect: Rect,
    name: &str,
    id: &str,
    picture: Option<&Path>,
) {
    let size = rect.width();
    let mut painted = false;
    if let Some(picture) = picture {
        let image = egui::Image::new(crate::image_cache::fit_avatar_uri(
            ui.ctx(),
            picture,
            Vec2::splat(size),
        ))
        .fit_to_exact_size(Vec2::splat(size))
        .corner_radius(size / 2.0);
        if let Ok(egui::load::TexturePoll::Ready { .. }) =
            image.load_for_size(ui.ctx(), Vec2::splat(size))
        {
            image.paint_at(ui, rect);
            painted = true;
        }
    }
    if !painted {
        let hue = crate::util::hue(id);
        let fill = palette.avatar(hue);
        let glyph = palette.avatar_glyph(hue);
        ui.painter().circle_filled(rect.center(), size / 2.0, fill);
        let initials = crate::util::initials(name);
        if crate::model::ChatKind::from_id(id) == crate::model::ChatKind::Group {
            theme::paint_icon(ui, Icon::Users, rect, size * 0.5, glyph);
        } else if initials.is_empty() {
            // A name with no letters, as an unsaved contact's number: a
            // person, not its digits.
            theme::paint_icon(ui, Icon::User, rect, size * 0.5, glyph);
        } else {
            // In whole points: each size of a font fills the glyph atlas
            // anew, and an avatar that grows or shrinks would make one each
            // frame.
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                initials,
                theme::semibold((size * 0.38).round()),
                glyph,
            );
        }
    }
}

pub fn paint_disappearing_badge(ui: &Ui, palette: &Palette, avatar: Rect) {
    let size = (avatar.width() * 0.38).clamp(14.0, 18.0);
    let rect = Rect::from_center_size(
        pos2(avatar.right() - size * 0.15, avatar.bottom() - size * 0.15),
        Vec2::splat(size),
    );
    ui.painter()
        .circle_filled(rect.center(), size * 0.58, palette.surface);
    theme::paint_icon(ui, Icon::Timer, rect, size, palette.accent);
}

/// Outgoing-message status ticks.
pub fn ticks(ui: &Ui, palette: &Palette, rect: Rect, status: Delivery) {
    ticks_in(ui, palette, rect, status, palette.secondary);
}

/// Status ticks with `plain` for the states that are not read or failed,
/// for ticks drawn over a picture.
pub fn ticks_in(ui: &Ui, palette: &Palette, rect: Rect, status: Delivery, plain: Color32) {
    let Some(icon) = tick_icon(status) else {
        return;
    };
    let color = match status {
        Delivery::Read | Delivery::Played => palette.read,
        Delivery::Failed => palette.danger,
        _ => plain,
    };
    theme::paint_icon(ui, icon, rect, rect.height(), color);
}

/// The glyph for a delivery state: our own ticks, both as tall as each
/// other, as people know them from their phone.
pub fn tick_icon(status: Delivery) -> Option<Icon> {
    Some(match status {
        Delivery::None => return None,
        Delivery::Pending => Icon::Clock,
        Delivery::Sent => Icon::DeliveryTick,
        Delivery::Delivered | Delivery::Read | Delivery::Played => Icon::DeliveryTicks,
        Delivery::Failed => Icon::CircleAlert,
    })
}

/// Chat-row unread badge, showing the whole count. `at` is the centre of a
/// one-digit round; a longer count widens the pill to the left from there,
/// so it keeps its right edge where the round's is.
pub fn badge(ui: &Ui, palette: &Palette, at: egui::Pos2, count: u32, muted: bool) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        count.to_string(),
        theme::semibold(theme::TEXT_MICRO),
        palette.on_accent,
    );
    let width = (galley.size().x + 12.0).max(20.0);
    let rect = Rect::from_min_max(
        pos2(at.x + 10.0 - width, at.y - 10.0),
        pos2(at.x + 10.0, at.y + 10.0),
    );
    let fill = if muted {
        palette.dim
    } else {
        palette.accent_fill
    };
    ui.painter().rect_filled(rect, 10.0, fill);
    ui.painter().galley(
        ink_centered(&galley, rect.center()),
        galley,
        palette.on_accent,
    );
    width
}

/// Where to draw `galley` so its glyphs, not its line box, are centred
/// vertically on `center`. A line box keeps room for the font's ascent and
/// descent, so centring it leaves a glyph that sits low, like "@", or a
/// font with uneven ascent and descent, off centre in a small round.
/// Horizontally it stays centred on its advance, as text is.
pub fn ink_centered(galley: &egui::Galley, center: egui::Pos2) -> egui::Pos2 {
    let ink = galley.mesh_bounds;
    let middle = if ink.is_positive() {
        ink.center().y
    } else {
        galley.size().y / 2.0
    };
    pos2(center.x - galley.size().x / 2.0, center.y - middle)
}

/// What a chat row's unread badge remembers between frames, for its motion.
#[derive(Clone, Copy)]
struct BadgeMotion {
    count: u32,
    old: u32,
    width: f32,
    from_width: f32,
    width_start: f64,
    changed: f64,
    born: f64,
}

/// Seconds a badge takes to pop in, and to fade in.
const BADGE_POP: f32 = 0.18;
const BADGE_FADE: f32 = 0.1;
/// Points the old and new count slide when the number changes.
const BADGE_SLIDE: f32 = 6.0;

/// Scale of a badge `t` (0 to 1) of the way through popping in: from 0.6, a
/// little past 1 (at most 1.08), and back to 1.
pub fn badge_pop_scale(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let c1 = 1.0;
    let c3 = c1 + 1.0;
    let back = 1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2);
    // `back` overshoots by about 8% with c1 = 1.
    0.6 + 0.4 * back
}

/// [`badge`] with motion: it pops in when it appears on a row already on
/// screen (`live`), the old count slides up and the new one in from below
/// when the number changes, and the pill's width eases. `id` is the row's.
/// The first frame of a row draws it still.
pub fn badge_animated(
    ui: &Ui,
    id: egui::Id,
    palette: &Palette,
    at: egui::Pos2,
    count: u32,
    muted: bool,
    live: bool,
) -> f32 {
    let key = id.with("badge-motion");
    if crate::motion::reduced(ui.ctx()) {
        ui.data_mut(|data| data.remove::<BadgeMotion>(key));
        return badge(ui, palette, at, count, muted);
    }
    let now = ui.input(|input| input.time);
    let layout = |count: u32| {
        ui.painter().layout_no_wrap(
            count.to_string(),
            theme::semibold(theme::TEXT_MICRO),
            palette.on_accent,
        )
    };
    let galley = layout(count);
    let target = (galley.size().x + 12.0).max(20.0);
    let width_at = |m: &BadgeMotion, now: f64| {
        let t = ((now - m.width_start) as f32 / theme::MOTION_QUICK).clamp(0.0, 1.0);
        m.from_width + (m.width - m.from_width) * theme::ease_out(t)
    };
    let state = match ui.data(|data| data.get_temp::<BadgeMotion>(key)) {
        Some(previous) if previous.count != count => BadgeMotion {
            count,
            old: previous.count,
            width: target,
            from_width: width_at(&previous, now),
            width_start: now,
            changed: now,
            born: previous.born,
        },
        Some(previous) => previous,
        None => BadgeMotion {
            count,
            old: count,
            width: target,
            from_width: target,
            width_start: f64::NEG_INFINITY,
            changed: f64::NEG_INFINITY,
            born: if live { now } else { f64::NEG_INFINITY },
        },
    };
    ui.data_mut(|data| data.insert_temp(key, state));
    let width = width_at(&state, now);
    let rect = Rect::from_min_max(
        pos2(at.x + 10.0 - width, at.y - 10.0),
        pos2(at.x + 10.0, at.y + 10.0),
    );
    let fill = if muted {
        palette.dim
    } else {
        palette.accent_fill
    };
    let mut shapes = vec![egui::Shape::rect_filled(rect, 10.0, fill)];
    let slide = ((now - state.changed) as f32 / theme::MOTION_QUICK).clamp(0.0, 1.0);
    let slide = theme::ease_out(slide);
    let place = |galley: &std::sync::Arc<egui::Galley>, shift: f32, opacity: f32| {
        let mut shape = egui::Shape::galley(
            ink_centered(galley, rect.center()) + vec2(0.0, shift),
            galley.clone(),
            palette.on_accent,
        );
        egui::epaint::shape_transform::adjust_colors(&mut shape, move |colour| {
            if *colour != egui::Color32::PLACEHOLDER {
                *colour = colour.gamma_multiply(opacity);
            }
        });
        shape
    };
    let mut moving = slide < 1.0 || width_at(&state, now) != state.width;
    if slide < 1.0 && state.old != count {
        shapes.push(place(&layout(state.old), -BADGE_SLIDE * slide, 1.0 - slide));
        shapes.push(place(&galley, BADGE_SLIDE * (1.0 - slide), slide));
    } else {
        shapes.push(place(&galley, 0.0, 1.0));
    }
    let age = (now - state.born) as f32;
    if age < BADGE_POP {
        moving = true;
        let scale = badge_pop_scale(age / BADGE_POP);
        let opacity = (age / BADGE_FADE).clamp(0.0, 1.0);
        let pivot = rect.center();
        let transform = egui::emath::TSTransform::new(pivot.to_vec2() * (1.0 - scale), scale);
        for shape in &mut shapes {
            shape.transform(transform);
            egui::epaint::shape_transform::adjust_colors(shape, move |colour| {
                if *colour != egui::Color32::PLACEHOLDER {
                    *colour = colour.gamma_multiply(opacity);
                }
            });
        }
    }
    ui.painter().extend(shapes);
    if moving {
        ui.ctx().request_repaint();
    }
    width
}

/// Forgets a row's badge motion once the badge is gone, so the next one pops
/// in again.
pub fn badge_gone(ui: &Ui, id: egui::Id) {
    ui.data_mut(|data| data.remove::<BadgeMotion>(id.with("badge-motion")));
}

/// What a small chat-row mark (the mention badge, the manual-unread dot)
/// remembers: whether it was drawn last frame, and when that last changed.
#[derive(Clone, Copy)]
struct MarkMotion {
    present: bool,
    since: f64,
}

/// Seconds a mark takes to pop out.
const MARK_OUT: f32 = 0.14;

/// How far a mark's motion is: `Some((scale, opacity, room))` while it pops
/// in (`present`) or out, `None` when it is still. `age` is the seconds since
/// it changed. `room` is the share of its slot it takes.
pub fn mark_pop(present: bool, age: f32) -> Option<(f32, f32, f32)> {
    if present {
        (0.0..BADGE_POP).contains(&age).then(|| {
            (
                badge_pop_scale(age / BADGE_POP),
                (age / BADGE_FADE).clamp(0.0, 1.0),
                1.0,
            )
        })
    } else {
        (0.0..MARK_OUT).contains(&age).then(|| {
            let t = theme::ease_out(age / MARK_OUT);
            (1.0 - 0.4 * t, 1.0 - t, 1.0 - t)
        })
    }
}

/// Draws a chat-row mark with `draw`, which paints it and returns its slot's
/// width, popping it in when it appears on a row already on screen (`live`)
/// and out when it goes. Call it every frame, `present` or not, so a change
/// is seen. Returns the slot's width now, closing as the mark leaves. The
/// first frame of a row, and a screen reader, show it still.
pub fn pop_mark(
    ui: &Ui,
    id: egui::Id,
    present: bool,
    live: bool,
    pivot: egui::Pos2,
    draw: impl FnOnce(&Ui) -> f32,
) -> f32 {
    if crate::motion::reduced(ui.ctx()) {
        ui.data_mut(|data| data.remove::<MarkMotion>(id));
        return if present { draw(ui) } else { 0.0 };
    }
    let now = ui.input(|input| input.time);
    let state = match ui.data(|data| data.get_temp::<MarkMotion>(id)) {
        Some(previous) if previous.present != present => MarkMotion {
            present,
            since: now,
        },
        Some(previous) => previous,
        None => MarkMotion {
            present,
            since: if present && live {
                now
            } else {
                f64::NEG_INFINITY
            },
        },
    };
    ui.data_mut(|data| data.insert_temp(id, state));
    let motion = mark_pop(present, (now - state.since) as f32);
    if !present && motion.is_none() {
        return 0.0;
    }
    let layer = ui.layer_id();
    let first = ui.ctx().graphics(|graphics| {
        graphics
            .get(layer)
            .map_or(egui::layers::ShapeIdx(0), |list| list.next_idx())
    });
    let width = draw(ui);
    let Some((scale, opacity, room)) = motion else {
        return width;
    };
    let transform = egui::emath::TSTransform::new(pivot.to_vec2() * (1.0 - scale), scale);
    ui.ctx().graphics_mut(|graphics| {
        let list = graphics.entry(layer);
        for index in first.0..list.next_idx().0 {
            list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                egui::epaint::shape_transform::adjust_colors(&mut clipped.shape, move |colour| {
                    if *colour != egui::Color32::PLACEHOLDER {
                        *colour = colour.gamma_multiply(opacity);
                    }
                });
                clipped.shape.transform(transform);
            });
        }
    });
    ui.ctx().request_repaint();
    width * room
}

/// "@" in the round of a count badge: an unread message mentions us.
pub fn mention_badge(ui: &Ui, palette: &Palette, at: egui::Pos2) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        "@".to_owned(),
        theme::semibold(theme::TEXT_CAPTION),
        palette.on_accent,
    );
    let rect = Rect::from_center_size(at, vec2(20.0, 20.0));
    ui.painter()
        .circle_filled(rect.center(), 10.0, palette.accent_fill);
    ui.painter().galley(
        ink_centered(&galley, rect.center()),
        galley,
        palette.on_accent,
    );
    20.0
}

/// Empty unread reminder: the same round as a count badge, with no digit.
pub fn unread_dot(ui: &Ui, palette: &Palette, at: egui::Pos2, muted: bool) -> f32 {
    let fill = if muted {
        palette.dim
    } else {
        palette.accent_fill
    };
    ui.painter().circle_filled(at, 5.0, fill);
    10.0
}

/// The unread mark beside a chat: a numbered badge while messages are pending,
/// an empty dot for a chat marked unread by hand, nothing otherwise.
pub fn unread_indicator(
    ui: &Ui,
    palette: &Palette,
    at: egui::Pos2,
    count: u32,
    marked: bool,
    muted: bool,
) -> f32 {
    if count > 0 {
        badge(ui, palette, at, count, muted)
    } else if marked {
        unread_dot(ui, palette, at, muted)
    } else {
        0.0
    }
}

/// The height of a dialog's scrolling body: it grows with the content until
/// the whole dialog takes the window's height less a margin, up to a cap, and
/// then scrolls. Poll results set the measure; give the scroll area this as
/// both its maximum and its minimum scrolled height, so a modal does not
/// shrink it to the space below its first, smaller position.
pub fn dialog_scroll_height(ui: &Ui) -> f32 {
    // What the dialog has laid out above the scroll area: its title, and
    // anything else that stays in place.
    let above = (ui.cursor().top() - ui.min_rect().top()).max(0.0);
    (ui.ctx().content_rect().height() - 158.0 - above)
        .min(592.0 - above)
        .max(100.0)
}

/// Minimum width needed for menu labels.
pub fn menu_width(ui: &Ui, labels: &[&str], icons: bool) -> f32 {
    let widest = labels
        .iter()
        .map(|label| {
            ui.painter()
                .layout_no_wrap(
                    label.to_string(),
                    theme::regular(theme::TEXT_BODY),
                    Color32::WHITE,
                )
                .size()
                .x
        })
        .fold(0.0, f32::max);
    // Text padding, then `menu_frame`'s margin and its 1-point stroke on each
    // side: without the stroke the widest label lost its last letters.
    widest + if icons { 26.0 } else { 0.0 } + 20.0 + MENU_FRAME_EXTRA
}

/// What `menu_frame` adds to a menu's width: its 6-point margin and its
/// 1-point stroke, on each side.
const MENU_FRAME_EXTRA: f32 = 2.0 * (6.0 + 1.0);

/// The room a submenu leaves between itself and the window's edges.
const SUBMENU_WINDOW_GAP: f32 = 8.0;

/// The width of a submenu's rows: as wide as the widest of `items`, but
/// never wider than the window, where a long label (a custom sound's file
/// name) ends in an ellipsis instead of running off screen.
fn submenu_width(ui: &Ui, items: &[&str]) -> f32 {
    // `menu_width` counts `menu_frame`'s margin and stroke, and the submenu
    // brings its own frame around the rows.
    let fit = menu_width(ui, items, true) - MENU_FRAME_EXTRA;
    let room = ui.ctx().content_rect().width() - MENU_FRAME_EXTRA - 2.0 * SUBMENU_WINDOW_GAP;
    fit.min(room.max(0.0))
}

/// A context-menu entry that opens a submenu, drawn like the plain entries
/// beside it, with a chevron. The submenu is as wide as the widest of
/// `items`, its rows' labels: otherwise its rows take egui's whole
/// `menu_width` and leave a wide blank strip after their text.
pub fn submenu<R>(
    ui: &mut Ui,
    palette: &Palette,
    icon: Icon,
    label: &str,
    items: &[&str],
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> Option<egui::InnerResponse<R>> {
    submenu_with(ui, palette, Some(icon), true, label, items, add_contents)
}

/// [`submenu`] without an icon whose text still lines up with the entries
/// around it that have one.
pub fn submenu_inset<R>(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    items: &[&str],
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> Option<egui::InnerResponse<R>> {
    submenu_with(ui, palette, None, true, label, items, add_contents)
}

/// [`submenu`] with no icon and no room kept for one.
pub fn submenu_plain<R>(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    items: &[&str],
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> Option<egui::InnerResponse<R>> {
    submenu_with(ui, palette, None, false, label, items, add_contents)
}

fn submenu_with<R>(
    ui: &mut Ui,
    palette: &Palette,
    icon: Option<Icon>,
    inset: bool,
    label: &str,
    items: &[&str],
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> Option<egui::InnerResponse<R>> {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
    theme::reveal_focus(&response);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    let open = egui::Popup::is_id_open(
        ui.ctx(),
        egui::containers::menu::SubMenu::id_from_widget_id(response.id),
    );
    let lit = theme::animate(
        ui.ctx(),
        response.id.with("menu-hover"),
        response.hovered() || response.has_focus() || open,
        theme::MOTION_QUICK,
    );
    if ui.is_rect_visible(rect) {
        if lit > 0.0 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(theme::RADIUS),
                palette.surface_hover.gamma_multiply(lit),
            );
        }
        if let Some(icon) = icon {
            let icon_rect = Rect::from_center_size(
                pos2(rect.left() + 18.0, rect.center().y),
                Vec2::splat(16.0),
            );
            icon.image(palette.secondary, 16.0).paint_at(ui, icon_rect);
        }
        let chevron = Rect::from_center_size(
            pos2(rect.right() - 16.0, rect.center().y),
            Vec2::splat(14.0),
        );
        Icon::ChevronRight
            .image(palette.secondary, 14.0)
            .paint_at(ui, chevron);
        let x = rect.left() + if inset { 36.0 } else { 10.0 };
        let mut job = egui::text::LayoutJob::simple_singleline(
            label.to_string(),
            theme::regular(theme::TEXT_BODY),
            palette.text,
        );
        job.wrap = egui::text::TextWrapping {
            max_width: (chevron.left() - 6.0 - x).max(0.0),
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('\u{2026}'),
        };
        let galley = crate::bidi::layout_job(ui, job);
        ui.painter().galley(
            pos2(x, rect.center().y - galley.size().y / 2.0),
            galley,
            palette.text,
        );
    }
    let width = submenu_width(ui, items);
    frosted_submenu(ui, palette, &response, |ui| {
        ui.set_width(width);
        add_contents(ui)
    })
}

/// egui's submenu under `response`, drawn as the menus that open it are:
/// [`menu_frame`]'s glass, outline and corners over frosted glass, growing
/// and fading in from the corner it opens at and shrinking back as it
/// closes. egui builds the submenu's frame from the menu's style, so the
/// style is set to match before it is shown.
fn frosted_submenu<R>(
    ui: &mut Ui,
    palette: &Palette,
    response: &egui::Response,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<egui::InnerResponse<R>> {
    let ctx = ui.ctx().clone();
    let id = egui::containers::menu::SubMenu::id_from_widget_id(response.id);
    let layer = egui::LayerId::new(egui::Order::Foreground, id);
    let measured = ctx.read_response(id).is_some();
    let frost = Frost::reserve(&ctx, layer, theme::RADIUS_MENU);
    let appear_id = id.with("appear");
    let shown = ui
        .scope(|ui| {
            let style = ui.style_mut();
            style.visuals.window_fill = palette.menu_glass();
            style.visuals.window_stroke = Stroke::new(1.0, palette.outline);
            style.visuals.menu_corner_radius = CornerRadius::same(theme::RADIUS_MENU);
            style.visuals.popup_shadow = palette.float_shadow();
            style.spacing.menu_margin = egui::Margin::same(6);
            egui::containers::menu::SubMenu::new().show(ui, response, |ui| {
                let appear = theme::appear(ui.ctx(), appear_id, theme::MOTION_QUICK);
                ui.multiply_opacity(appear);
                (add(ui), appear)
            })
        })
        .inner;
    let Some(shown) = shown else {
        // Closed: the next opening starts from the beginning.
        theme::forget_motion(&ctx, appear_id);
        return None;
    };
    let (inner, appear) = shown.inner;
    if measured {
        let rect = shown.response.rect;
        frost.place(rect);
        let scale = POPUP_FROM_SCALE + (1.0 - POPUP_FROM_SCALE) * appear;
        let pivot = rect.left_top();
        ctx.transform_layer_shapes(
            layer,
            egui::emath::TSTransform::new(pivot.to_vec2() * (1.0 - scale), scale),
        );
        super::closing::keep(&ctx, layer, pivot, theme::MOTION_QUICK, appear);
    }
    Some(egui::InnerResponse::new(inner, shown.response))
}

pub fn menu_item(ui: &mut Ui, palette: &Palette, icon: Option<Icon>, label: &str) -> bool {
    menu_item_enabled(ui, palette, icon, label, true)
}

pub fn menu_item_enabled(
    ui: &mut Ui,
    palette: &Palette,
    icon: Option<Icon>,
    label: &str,
    enabled: bool,
) -> bool {
    let inset = icon.is_some();
    menu_row(ui, palette, icon, inset, label, enabled, false)
}

/// A destructive entry, its text and `icon` in the palette's danger colour,
/// lined up with the icons above it. `enabled` greys it out.
pub fn menu_item_danger(
    ui: &mut Ui,
    palette: &Palette,
    icon: Option<Icon>,
    label: &str,
    enabled: bool,
) -> bool {
    menu_row(ui, palette, icon, true, label, enabled, true)
}

/// A choice in a list of choices, with a check before the one in use. Every
/// row keeps the check's place, so the labels line up whether or not they
/// carry it.
pub fn menu_check(ui: &mut Ui, palette: &Palette, checked: bool, label: &str) -> bool {
    menu_check_enabled(ui, palette, checked, label, true)
}

/// [`menu_check`] that can be greyed out.
pub fn menu_check_enabled(
    ui: &mut Ui,
    palette: &Palette,
    checked: bool,
    label: &str,
    enabled: bool,
) -> bool {
    menu_row(
        ui,
        palette,
        checked.then_some(Icon::Check),
        true,
        label,
        enabled,
        false,
    )
}

/// [`menu_item_inset`] that can be greyed out.
pub fn menu_item_enabled_inset(ui: &mut Ui, palette: &Palette, label: &str, enabled: bool) -> bool {
    menu_row(ui, palette, None, true, label, enabled, false)
}

/// A menu entry without an icon whose text still lines up with the entries
/// around it that have one: the icon's place before it is left blank.
pub fn menu_item_inset(ui: &mut Ui, palette: &Palette, label: &str) -> bool {
    menu_row(ui, palette, None, true, label, true, false)
}

/// Draws one menu entry and reports a click on it. `inset` keeps the
/// icon's place before the text, whether or not `icon` fills it.
fn menu_row(
    ui: &mut Ui,
    palette: &Palette,
    icon: Option<Icon>,
    inset: bool,
    label: &str,
    enabled: bool,
    danger: bool,
) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, 28.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    theme::reveal_focus(&response);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled && ui.is_enabled(), label)
    });
    // The highlight eases in and out under the pointer, as the tab bar's do.
    let lit = theme::animate(
        ui.ctx(),
        response.id.with("menu-hover"),
        enabled && (response.hovered() || response.has_focus()),
        theme::MOTION_QUICK,
    );
    if ui.is_rect_visible(rect) {
        if lit > 0.0 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(theme::RADIUS),
                palette.surface_hover.gamma_multiply(lit),
            );
        }
        let color = if !enabled {
            palette.dim
        } else if danger {
            palette.danger
        } else {
            palette.text
        };
        let mut x = rect.left() + 10.0;
        if let Some(icon) = icon {
            let icon_rect =
                Rect::from_center_size(pos2(x + 8.0, rect.center().y), Vec2::splat(16.0));
            icon.image(
                if !enabled {
                    palette.dim
                } else if danger {
                    palette.danger
                } else {
                    palette.secondary
                },
                16.0,
            )
            .paint_at(ui, icon_rect);
        }
        if inset {
            x += 26.0;
        }
        let mut job = egui::text::LayoutJob::simple_singleline(
            label.to_string(),
            theme::regular(theme::TEXT_BODY),
            color,
        );
        job.wrap = egui::text::TextWrapping {
            max_width: (rect.right() - 10.0 - x).max(0.0),
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('\u{2026}'),
        };
        let galley = crate::bidi::layout_job(ui, job);
        ui.painter().galley(
            pos2(x, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
    }
    let clicked = enabled && response.clicked();
    if clicked {
        ui.close();
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    clicked
}

pub fn menu_separator(ui: &mut Ui, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 7.0), Sense::hover());
    ui.painter().hline(
        rect.x_range().shrink(6.0),
        rect.center().y,
        Stroke::new(1.0, palette.outline),
    );
}

/// The accent bar down the left edge of a quote or reply preview: the
/// slice of `card`, a rectangle with corners rounded by `radius`, that lies
/// within `width` of its left side. It follows the card's curve, so the
/// colour never reaches past the corners.
pub fn quote_bar(painter: &egui::Painter, card: Rect, radius: f32, width: f32, colour: Color32) {
    let radius = radius.min(card.height() / 2.0).min(card.width() / 2.0);
    let width = width.min(card.width());
    // How far in from the left edge the corner's arc stands at height `dy`
    // above (or below) the straight part of the edge.
    let inset = |dy: f32| radius - (radius * radius - dy * dy).max(0.0).sqrt();
    // Where along the left edge the bar's right side meets the arc.
    let reach = if width >= radius {
        radius
    } else {
        (radius * radius - (radius - width).powi(2)).sqrt()
    };
    const STEPS: usize = 8;
    let mut points = Vec::with_capacity(2 * STEPS + 4);
    // A bar wider than the corner reaches past where the arc ends.
    if width > radius {
        points.push(pos2(card.left() + width, card.top()));
    }
    // Top corner, from the bar's right side out to the straight edge.
    for step in 0..=STEPS {
        let dy = reach * (1.0 - step as f32 / STEPS as f32);
        let x = card.left() + inset(dy);
        points.push(pos2(x.min(card.left() + width), card.top() + radius - dy));
    }
    // Bottom corner, from the straight edge back to the bar's right side.
    for step in 0..=STEPS {
        let dy = reach * step as f32 / STEPS as f32;
        let x = card.left() + inset(dy);
        points.push(pos2(
            x.min(card.left() + width),
            card.bottom() - radius + dy,
        ));
    }
    if width > radius {
        points.push(pos2(card.left() + width, card.bottom()));
    }
    painter.add(egui::Shape::convex_polygon(
        points,
        colour,
        egui::Stroke::NONE,
    ));
}

/// Frosted glass at the bottom of a layer, reserved before anything in it
/// paints and placed once the surface over it knows where it is: what lies
/// under a menu or dialog is blurred, within its rounded corners, under its
/// see-through fill.
pub struct Frost {
    painter: egui::Painter,
    at: egui::layers::ShapeIdx,
    radius: u8,
}

impl Frost {
    /// Reserves the glass at the bottom of `layer`, for a surface whose
    /// corners are rounded by `radius`.
    pub fn reserve(ctx: &egui::Context, layer: egui::LayerId, radius: u8) -> Self {
        let painter = ctx.layer_painter(layer);
        let at = painter.add(egui::Shape::Noop);
        Self {
            painter,
            at,
            radius,
        }
    }

    /// Frosts `rect`, the surface's outline.
    pub fn place(self, rect: Rect) {
        self.painter
            .set(self.at, super::glass::rounded(rect, f32::from(self.radius)));
    }
}

/// How small a popup is when it starts to open.
const POPUP_FROM_SCALE: f32 = 0.92;

/// Shows a popup menu over frosted glass.
/// Corner radius of the chat list's title menu, a little under
/// [`theme::RADIUS_MENU`].
const TIGHT_MENU_RADIUS: u8 = 16;

/// Inner margin of [`FrostedPopup::show_compact`]'s frame.
const COMPACT_MENU_MARGIN: i8 = 5;

pub trait FrostedPopup {
    /// [`egui::Popup::show`] over frosted glass. Its first frame only
    /// measures the menu, unseen, so it is frosted from the second.
    fn show_frosted<R>(
        self,
        ctx: &egui::Context,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> Option<egui::InnerResponse<R>>;

    /// [`FrostedPopup::show_frosted`] for a message's menu, which lifts off
    /// the window under [`Palette::menu_shadows`]' layered shadow instead of
    /// a frame's single one, with [`Palette::menu_inner_edge`] inside its
    /// outline. It brings its own frame: [`menu_frame`] without its shadow.
    fn show_lifted<R>(
        self,
        ctx: &egui::Context,
        palette: &Palette,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> Option<egui::InnerResponse<R>>;

    /// [`FrostedPopup::show_frosted`] under the floating tab bar's tight
    /// shadow (`tabbar::shadow_layers`).
    fn show_tight<R>(
        self,
        ctx: &egui::Context,
        palette: &Palette,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> Option<egui::InnerResponse<R>>;

    /// [`FrostedPopup::show_tight`] with a 5-point margin and rows that touch
    /// (no spacing between them), for a long menu such as a chat's.
    fn show_compact<R>(
        self,
        ctx: &egui::Context,
        palette: &Palette,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> Option<egui::InnerResponse<R>>;
}

impl FrostedPopup for egui::Popup<'_> {
    fn show_frosted<R>(
        self,
        ctx: &egui::Context,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> Option<egui::InnerResponse<R>> {
        show_over_glass(self, ctx, None, add)
    }

    fn show_tight<R>(
        self,
        ctx: &egui::Context,
        palette: &Palette,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> Option<egui::InnerResponse<R>> {
        let popup = self.frame(
            menu_frame(palette)
                .shadow(egui::epaint::Shadow::NONE)
                .corner_radius(CornerRadius::same(TIGHT_MENU_RADIUS)),
        );
        show_over_glass(popup, ctx, Some((palette, true)), add)
    }

    fn show_compact<R>(
        self,
        ctx: &egui::Context,
        palette: &Palette,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> Option<egui::InnerResponse<R>> {
        let popup = self.frame(
            menu_frame(palette)
                .shadow(egui::epaint::Shadow::NONE)
                .inner_margin(egui::Margin::same(COMPACT_MENU_MARGIN))
                .corner_radius(CornerRadius::same(TIGHT_MENU_RADIUS)),
        );
        show_over_glass(popup, ctx, Some((palette, true)), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui)
        })
    }

    fn show_lifted<R>(
        self,
        ctx: &egui::Context,
        palette: &Palette,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> Option<egui::InnerResponse<R>> {
        let popup = self.frame(menu_frame(palette).shadow(egui::epaint::Shadow::NONE));
        show_over_glass(popup, ctx, Some((palette, false)), add)
    }
}

/// Shows `popup` over frosted glass, growing as it opens; with `lift`, under
/// that palette's layered menu shadow as well.
fn show_over_glass<R>(
    popup: egui::Popup<'_>,
    ctx: &egui::Context,
    lift: Option<(&Palette, bool)>,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<egui::InnerResponse<R>> {
    let id = popup.get_id();
    let layer = egui::LayerId::new(egui::Order::Foreground, id);
    let measured = ctx.read_response(id).is_some();
    // Reserved before the glass, so the shadow lies under it.
    let shadow = lift.map(|_| ctx.layer_painter(layer).add(egui::Shape::Noop));
    let radius = match lift {
        Some((_, true)) => TIGHT_MENU_RADIUS,
        _ => theme::RADIUS_MENU,
    };
    let frost = Frost::reserve(ctx, layer, radius);
    // Only an open popup runs its animation: a closed one asking for it
    // each frame would start it anew and keep the window repainting.
    let appear = if popup.is_open() {
        theme::appear(ctx, id.with("appear"), theme::MOTION_QUICK)
    } else {
        0.0
    };
    let shown = popup.show(|ui| {
        ui.multiply_opacity(appear);
        add(ui)
    });
    let Some(shown) = shown else {
        // Closed: the next opening starts from the beginning.
        theme::forget_motion(ctx, id.with("appear"));
        return None;
    };
    if measured {
        let rect = shown.response.rect;
        if let (Some((palette, tight)), Some(at)) = (lift, shadow) {
            let painter = ctx.layer_painter(layer);
            painter.set(at, menu_shadow(palette, rect, appear, tight));
            if let Some(edge) = palette.menu_inner_edge() {
                // Just inside the outline, which takes the outermost point.
                painter.rect_stroke(
                    rect.shrink(1.0),
                    CornerRadius::same(radius.saturating_sub(1)),
                    Stroke::new(edge.width, edge.color.gamma_multiply(appear)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        frost.place(rect);
        // Grows from the corner it opened at, glass and shadow and all, and
        // shrinks back to it as it closes.
        let scale = POPUP_FROM_SCALE + (1.0 - POPUP_FROM_SCALE) * appear;
        let pivot = rect.left_top();
        ctx.transform_layer_shapes(
            layer,
            egui::emath::TSTransform::new(pivot.to_vec2() * (1.0 - scale), scale),
        );
        super::closing::keep(ctx, layer, pivot, theme::MOTION_QUICK, appear);
    }
    Some(shown)
}

/// The layers of `palette`'s menu shadow under a menu at `rect`, the
/// farthest first, faded to `appear`.
fn menu_shadow(palette: &Palette, rect: Rect, appear: f32, tight: bool) -> egui::Shape {
    let corners = CornerRadius::same(if tight {
        TIGHT_MENU_RADIUS
    } else {
        theme::RADIUS_MENU
    });
    let layers = if tight {
        super::tabbar::shadow_layers(palette).to_vec()
    } else {
        palette.menu_shadows().to_vec()
    };
    egui::Shape::Vec(
        layers
            .iter()
            .rev()
            .map(|layer| {
                let layer = egui::epaint::Shadow {
                    color: layer.color.gamma_multiply(appear),
                    ..*layer
                };
                egui::Shape::from(layer.as_shape(rect, corners))
            })
            .collect(),
    )
}

/// Shared popup-menu frame, see-through over [`FrostedPopup::show_frosted`]'s glass.
pub fn menu_frame(palette: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(palette.menu_glass())
        .stroke(Stroke::new(1.0, palette.outline))
        .corner_radius(CornerRadius::same(theme::RADIUS_MENU))
        .inner_margin(egui::Margin::same(6))
        .shadow(palette.float_shadow())
}

pub fn empty_state(ui: &mut Ui, palette: &Palette, icon: Icon, title: &str, body: &str) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        theme::icon(ui, icon, 40.0, palette.dim);
        ui.add_space(8.0);
        theme::text(
            ui,
            title,
            theme::semibold(theme::TEXT_SECTION),
            palette.text,
        );
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                egui::RichText::new(body)
                    .font(theme::regular(theme::TEXT_BODY))
                    .color(palette.secondary),
            )
            .wrap()
            .selectable(false),
        );
    });
}

/// How strongly a search field's focus ring shows, as a tint of the text colour.
const SEARCH_RING: f32 = 0.28;

/// Where the ink of `galley`'s first row centres, from its top: halfway
/// between its first glyph's top and its second's bottom. Laid out from "Hy",
/// that is the span from a capital's top to a descender's bottom, which reads
/// as centred whatever mix of letters a line holds. `None` when either glyph
/// has no ink.
pub fn ink_middle(galley: &egui::Galley) -> Option<f32> {
    let row = galley.rows.first()?;
    let [capital, descender] = [row.glyphs.first()?, row.glyphs.get(1)?];
    let top = capital.pos.y + capital.uv_rect.offset.y;
    let bottom = descender.pos.y + descender.uv_rect.offset.y + descender.uv_rect.size.y;
    (!capital.uv_rect.is_nothing() && !descender.uv_rect.is_nothing())
        .then(|| row.pos.y + (top + bottom) / 2.0)
}

/// Where a capital's ink centres in `galley`'s first row, from its top:
/// halfway between the top and the bottom of its first glyph, laid out from
/// "H", which stands on the baseline. `None` when the glyph has no ink.
pub fn cap_middle(galley: &egui::Galley) -> Option<f32> {
    let row = galley.rows.first()?;
    let capital = row.glyphs.first()?;
    let top = capital.pos.y + capital.uv_rect.offset.y;
    let bottom = top + capital.uv_rect.size.y;
    (!capital.uv_rect.is_nothing()).then(|| row.pos.y + (top + bottom) / 2.0)
}

/// Where a search field's text was laid out last frame, for layout tests.
pub fn search_galley_id(field: egui::Id) -> egui::Id {
    field.with("galley")
}

/// Search field with icon and clear button.
pub fn search_field(
    ui: &mut Ui,
    palette: &Palette,
    id: egui::Id,
    text: &mut String,
    hint: &str,
    width: f32,
) -> egui::Response {
    let height = 34.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let has_focus = ui.memory(|memory| memory.has_focus(id));
    // WhatsApp's field is the list colour with a hairline, as on macOS.
    // Elsewhere a tint of the text colour stands out from whatever the
    // sidebar is: a vibrant window's material or the rail's shade.
    let whatsapp = palette.whatsapp;
    let fill = if whatsapp {
        palette.column()
    } else if has_focus {
        palette.tint(theme::TINT_FIELD + theme::TINT_HOVER)
    } else {
        palette.tint(theme::TINT_FIELD)
    };
    ui.painter().rect_filled(rect, height / 2.0, fill);
    if whatsapp {
        ui.painter().rect_stroke(
            rect,
            height / 2.0,
            Stroke::new(theme::OUTLINE_STROKE, palette.outline),
            egui::StrokeKind::Inside,
        );
    }
    let icon_rect =
        Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(16.0));
    Icon::Search
        .image(palette.secondary, 16.0)
        .paint_at(ui, icon_rect);
    let format = egui::TextFormat::simple(theme::regular(theme::TEXT_BODY), palette.text);
    // A capital, from its top to the baseline, centres on the icons, which
    // is where a word reads as centred. Centring the line box left the
    // platform font's text a point or two below the magnifier, since its box
    // has more room above the capitals than below the descenders; centring
    // capitals and descenders together lifted a word without descenders, the
    // usual case, above it.
    let probe = bidi::layout_field(ui, "H", &format, f32::INFINITY);
    let line_height = probe.size().y;
    let middle = cap_middle(&probe).unwrap_or(line_height / 2.0);
    let top = fastframe_text::snap_to_pixels(rect.center().y - middle, ui.ctx().pixels_per_point());
    let field_rect = Rect::from_min_max(
        pos2(rect.left() + 34.0, top),
        pos2(rect.right() - 30.0, top + line_height),
    );
    // The editor is one line tall now; the rest of the pill still focuses
    // it, as it did when the editor filled the pill. Registered first, so
    // the editor and the clear button win their own clicks. Not a tab
    // stop of its own: the editor is.
    let pill = ui
        .interact(rect, id.with("pill"), Sense::CLICK)
        .on_hover_cursor(egui::CursorIcon::Text);
    if pill.clicked() {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(field_rect)
            .layout(Layout::left_to_right(Align::Min)),
    );
    let mut layouter = |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, wrap: f32| {
        bidi::layout_field(ui, buffer.as_str(), &format, wrap)
    };
    let align = if bidi::base_rtl(text) {
        Align::RIGHT
    } else {
        Align::LEFT
    };
    let output = egui::TextEdit::singleline(text)
        .id(id)
        .hint_text(
            egui::RichText::new(hint)
                .color(palette.dim)
                .font(theme::regular(theme::TEXT_BODY)),
        )
        .font(theme::regular(theme::TEXT_BODY))
        .text_color(palette.text)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .desired_width(field_rect.width())
        .horizontal_align(align)
        .layouter(&mut layouter)
        .show(&mut child);
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            search_galley_id(id),
            Rect::from_min_size(output.galley_pos, output.galley.size()),
        );
    });
    let response = output.response.response;
    // A quiet grey ring, a tint of the text colour: a search field is
    // always at hand, and the accent there is loud.
    theme::focus_outline_colored(
        ui,
        response.id,
        rect,
        height / 2.0,
        palette.tint(SEARCH_RING),
    );
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(hint));
    if !text.is_empty() {
        // The button's own size: a smaller box let it overflow downwards,
        // which put the cross below the field's middle.
        let clear_rect = Rect::from_center_size(
            pos2(rect.right() - 17.0, rect.center().y),
            Vec2::splat(15.0 + theme::ICON_BUTTON_PAD),
        );
        let mut clear = ui.new_child(
            UiBuilder::new()
                .max_rect(clear_rect)
                .layout(Layout::centered_and_justified(egui::Direction::LeftToRight)),
        );
        if theme::icon_button(
            &mut clear,
            Icon::X,
            15.0,
            palette.secondary,
            palette.text,
            "Clear",
        )
        .clicked()
        {
            text.clear();
            ui.memory_mut(|memory| memory.request_focus(id));
        }
    }
    response
}

/// Switch control.
/// Switch that shows its state by shape as well as colour: off is an
/// outlined track with a small grey knob, on a filled track with a larger
/// white knob carrying a check (WCAG 1.4.1).
pub fn switch(ui: &mut Ui, palette: &Palette, on: &mut bool) -> egui::Response {
    let size = vec2(40.0, 22.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let t = theme::animate(ui.ctx(), response.id, *on, theme::MOTION_QUICK);
        let fill = egui::lerp(
            egui::Rgba::from(palette.surface_active)..=egui::Rgba::from(palette.accent_fill),
            t,
        );
        let radius = rect.height() / 2.0;
        ui.painter().rect_filled(rect, radius, Color32::from(fill));
        // The outline keeps the off track visible on a light panel.
        if t < 1.0 {
            ui.painter().rect_stroke(
                rect,
                radius,
                Stroke::new(1.5, palette.secondary.gamma_multiply(1.0 - t)),
                egui::StrokeKind::Inside,
            );
        }
        let center = pos2(
            egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t),
            rect.center().y,
        );
        let knob = egui::lerp(
            egui::Rgba::from(palette.secondary)..=egui::Rgba::from(switch_knob(palette)),
            t,
        );
        ui.painter()
            .circle_filled(center, egui::lerp(6.0..=8.0, t), Color32::from(knob));
        if t > 0.5 {
            let check = Rect::from_center_size(center, Vec2::splat(12.0));
            Icon::Check
                .image(palette.accent.gamma_multiply((t - 0.5) * 2.0), 12.0)
                .paint_at(ui, check);
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A horizontal slider in the liquid glass style: a rounded track filled with
/// the accent up to a translucent capsule thumb with a soft highlight and
/// shadow. The thumb swells while hovered or dragged and eases back, with the
/// same easing as [`switch`]. `width` is the whole slider's width.
pub fn glass_slider(
    ui: &mut Ui,
    palette: &Palette,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    width: f32,
) -> egui::Response {
    let (start, end) = (*range.start(), *range.end());
    let height = 28.0;
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(width.max(60.0), height), Sense::click_and_drag());
    let thumb_rest = SLIDER_THUMB;
    let travel = rect.left() + thumb_rest.x / 2.0..=rect.right() - thumb_rest.x / 2.0;
    if let Some(pointer) = response.interact_pointer_pos()
        && (response.dragged() || response.is_pointer_button_down_on() || response.clicked())
    {
        let t = ((pointer.x - travel.start()) / (travel.end() - travel.start())).clamp(0.0, 1.0);
        let next = egui::lerp(start..=end, t);
        if (next - *value).abs() > f32::EPSILON {
            *value = next;
            response.mark_changed();
        }
    }
    if ui.is_rect_visible(rect) {
        let t = ((*value - start) / (end - start)).clamp(0.0, 1.0);
        let active = theme::animate(
            ui.ctx(),
            response.id,
            response.hovered() || response.dragged(),
            theme::MOTION_QUICK,
        );
        let painter = ui.painter();
        let x = egui::lerp(travel.clone(), t);
        let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 6.0));
        painter.rect_filled(track, 3.0, palette.surface_active.gamma_multiply(0.9));
        painter.rect_stroke(
            track,
            3.0,
            Stroke::new(1.0, palette.secondary.gamma_multiply(0.18)),
            egui::StrokeKind::Inside,
        );
        let filled = Rect::from_min_max(track.min, pos2(x, track.max.y));
        painter.rect_filled(filled, 3.0, palette.accent);
        slider_thumb(ui, palette, pos2(x, rect.center().y), active);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The resting size of a slider's thumb.
pub const SLIDER_THUMB: Vec2 = vec2(30.0, 20.0);

/// A slider's thumb at `center`: a soft shadow, a clear glass body with the
/// accent showing through its lower half, a bright rim on top. `active`, 0
/// to 1, swells it while hovered or dragged.
pub fn slider_thumb(ui: &Ui, palette: &Palette, center: egui::Pos2, active: f32) {
    let painter = ui.painter();
    // macOS before 26 has no glass: its knob is a plain white disc with a
    // hairline and a short, soft shadow.
    if cfg!(target_os = "macos") && !theme::macos_liquid_glass() {
        let radius = SLIDER_THUMB.y / 2.0 * egui::lerp(1.0..=1.06, active);
        for (grow, y, alpha) in [(0.5, 0.5, 40u8), (1.5, 1.0, 18)] {
            painter.circle_filled(
                center + vec2(0.0, y),
                radius + grow,
                Color32::from_black_alpha(alpha),
            );
        }
        let fill = if palette.dark {
            Color32::from_gray(236)
        } else {
            Color32::WHITE
        };
        painter.circle(
            center,
            radius,
            fill,
            Stroke::new(theme::OUTLINE_STROKE, Color32::from_black_alpha(46)),
        );
        return;
    }
    let size = SLIDER_THUMB * egui::lerp(1.0..=1.12, active);
    let thumb = Rect::from_center_size(center, size);
    let radius = size.y / 2.0;
    for (grow, alpha) in [(5.0, 10u8), (3.0, 16), (1.5, 24)] {
        painter.rect_filled(
            thumb.expand(grow).translate(vec2(0.0, 2.0 + active)),
            radius + grow,
            Color32::from_black_alpha(alpha),
        );
    }
    let glass = if palette.dark {
        Color32::from_white_alpha(70)
    } else {
        Color32::from_white_alpha(225)
    };
    painter.rect_filled(thumb, radius, glass);
    // The accent shows through the lower half like light through glass.
    painter.rect_filled(
        thumb.shrink2(vec2(2.0, 0.0)).with_min_y(thumb.center().y),
        radius,
        palette.accent.gamma_multiply(0.10 + 0.08 * active),
    );
    painter.rect_stroke(
        thumb,
        radius,
        Stroke::new(
            1.0,
            if palette.dark {
                Color32::from_white_alpha(120)
            } else {
                Color32::from_black_alpha(34)
            },
        ),
        egui::StrokeKind::Inside,
    );
    painter.rect_filled(
        Rect::from_center_size(
            pos2(thumb.center().x, thumb.top() + 3.0),
            vec2(thumb.width() - 2.0 * radius * 0.9, 1.5),
        ),
        0.75,
        Color32::from_white_alpha(if palette.dark { 150 } else { 255 }),
    );
}

/// The knob of a switch that is on: white on the accent fill, unless the
/// fill is so light that white would vanish into it (Nothing Dark's near
/// white), where it takes the colour drawn on the accent instead, and the
/// accent check on it shows again.
fn switch_knob(palette: &Palette) -> Color32 {
    if theme::contrast(Color32::WHITE, palette.accent_fill) >= SWITCH_KNOB_CONTRAST {
        Color32::WHITE
    } else {
        palette.on_accent
    }
}

/// Least contrast a white knob needs against the accent track to stay.
const SWITCH_KNOB_CONTRAST: f32 = 2.0;

/// Zeus's builder, linked from the credit line.
pub const BUILDER_URL: &str = "https://github.com/ItIsNotKeshav";
/// ZapFast, which Zeus is forked from.
pub const ZAPFAST_URL: &str = "https://github.com/crmne/zapfast";
/// ZapFast's author's website.
pub const AUTHOR_URL: &str = "https://paolino.me";

/// "Made by Keshav", then "Forked from ZapFast by Carmine
/// Paolino", each name a link. Returns the address of a clicked link.
pub fn credit(ui: &mut Ui, palette: &Palette, locale: crate::i18n::Locale) -> Option<&'static str> {
    let mut clicked = None;
    // Translators: {name} is replaced by the author's name, shown as a link.
    let built = crate::i18n::gettext(locale, "Made by {name}");
    // Translators: {app} and {name} are replaced by ZapFast and its author's
    // name, each shown as a link.
    let forked = crate::i18n::gettext(locale, "Forked from {app} by {name}");
    let mut sentence = |ui: &mut Ui, text: &str, links: &[(&str, &str, &'static str)]| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let mut rest = text;
            loop {
                let next = links
                    .iter()
                    .filter_map(|link| rest.find(link.0).map(|at| (at, link)))
                    .min_by_key(|(at, _)| *at);
                let Some((at, &(placeholder, name, url))) = next else {
                    break;
                };
                if at > 0 {
                    theme::text(
                        ui,
                        &rest[..at],
                        theme::regular(theme::TEXT_CONTROL),
                        palette.secondary,
                    );
                }
                if theme::link(ui, name, theme::medium(theme::TEXT_CONTROL), palette.link)
                    .on_hover_text(url)
                    .clicked()
                {
                    clicked = Some(url);
                }
                rest = &rest[at + placeholder.len()..];
            }
            if !rest.is_empty() {
                theme::text(
                    ui,
                    rest,
                    theme::regular(theme::TEXT_CONTROL),
                    palette.secondary,
                );
            }
        });
    };
    sentence(ui, &built, &[("{name}", "Keshav", BUILDER_URL)]);
    sentence(
        ui,
        &forked,
        &[
            ("{app}", "ZapFast", ZAPFAST_URL),
            ("{name}", "Carmine Paolino", AUTHOR_URL),
        ],
    );
    clicked
}

/// Labeled settings row.
pub fn setting_row(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    description: &str,
    control: impl FnOnce(&mut Ui),
) {
    // A label alone sits on the control's centre line. The row lays out the
    // text before the control, so it centres by last frame's heights.
    let memory = ui.id().with(("setting-row", label));
    let (control_height, text_height) = ui
        .data(|data| data.get_temp::<(f32, f32)>(memory))
        .unwrap_or_default();
    let pad = if description.is_empty() {
        ((control_height - text_height) / 2.0).max(0.0)
    } else {
        0.0
    };
    let mut heights = (control_height, text_height);
    ui.horizontal(|ui| {
        let text = ui.vertical(|ui| {
            ui.set_width((ui.available_width() - super::controls::WIDTH - 52.0).max(120.0));
            ui.add_space(pad);
            rich_text(ui, label, theme::medium(theme::TEXT_BODY), palette.text);
            if !description.is_empty() {
                let description = line(
                    ui,
                    description,
                    theme::regular(theme::TEXT_CAPTION),
                    palette.secondary,
                    ui.available_width(),
                    usize::MAX,
                );
                let (rect, _) = ui.allocate_exact_size(description.size(), Sense::hover());
                if ui.is_rect_visible(rect) {
                    description.paint(ui, rect.min, palette.secondary);
                }
            }
        });
        let control = ui.with_layout(Layout::right_to_left(Align::Center), control);
        heights = (
            control.response.rect.height(),
            text.response.rect.height() - pad,
        );
    });
    if (heights.0 - control_height).abs() > 0.5 || (heights.1 - text_height).abs() > 0.5 {
        ui.data_mut(|data| data.insert_temp(memory, heights));
        ui.ctx().request_repaint();
    }
    ui.add_space(8.0);
}

pub fn paint_vertical_gradient(ui: &Ui, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Horizontal inset of the elevated hover and selection card from a list row.
/// `ROW_SIDE` is where the avatar and the trailing text sit, sixteen points
/// inside that card.
pub const ROW_CARD_X: f32 = 8.0;
/// How far a list row's avatar and trailing text sit from the row's sides.
pub const ROW_SIDE: f32 = 24.0;

/// The hover or selection behind a chat-list row: a rounded card inset from
/// the list's edges rather than a full-width band.
pub fn row_highlight(ui: &Ui, palette: &Palette, rect: Rect, color: Color32) {
    highlight_card(ui, palette, rect.shrink2(vec2(ROW_CARD_X, 2.0)), color);
}

/// The faint hairline under a list row, from its text to its right edge,
/// in the gap between highlight cards. `fade` is 1 at rest and 0 under a
/// highlight, so a lit row stands without a line.
pub fn row_divider(ui: &Ui, palette: &Palette, rect: Rect, left: f32, fade: f32) {
    if fade <= 0.0 {
        return;
    }
    let y = rect.bottom();
    ui.painter().line_segment(
        [pos2(left, y), pos2(rect.right() - ROW_SIDE, y)],
        Stroke::new(
            theme::OUTLINE_STROKE,
            palette.text.gamma_multiply(0.07 * fade),
        ),
    );
}

/// The card `row_highlight` paints, over `card` itself: the rail's lit and
/// hovered plates look as the selected and hovered chat rows do.
pub fn highlight_card(ui: &Ui, palette: &Palette, card: Rect, color: Color32) {
    let radius = CornerRadius::same(theme::RADIUS - 4);
    // WhatsApp's rows are flat fills: the selected chat is one grey, the
    // one under the pointer a lighter step, in both themes.
    if palette.whatsapp {
        ui.painter().rect_filled(card, radius, color);
        return;
    }
    // Over a vibrant window's material, a flat tint: the selected row
    // stronger than the one under the pointer.
    if palette.vibrant() {
        let strength = if color == palette.surface_active {
            theme::TINT_SELECTED
        } else {
            theme::TINT_HOVER
        };
        ui.painter()
            .rect_filled(card, radius, palette.tint(strength));
        return;
    }
    // A light list stays flat. The shadow under a hovered or selected row
    // reads as a grey halo, so both states are black at 5%.
    if !palette.dark {
        ui.painter().rect_filled(card, radius, theme::LIGHT_ROW);
        return;
    }
    // Raised like a message bubble, only more gently: the list sits on a
    // flat panel, and a hovered row should not jump out.
    let mut shadow = palette.bubble_shadow();
    shadow.color = shadow.color.gamma_multiply(0.6);
    ui.painter().add(shadow.as_shape(card, radius));
    ui.painter().rect_filled(
        card.translate(vec2(0.0, -theme::RAISED_EDGE)),
        radius,
        palette.raised_edge(color),
    );
    ui.painter().rect_filled(card, radius, color);
}

/// A round check box for a picking list, as WhatsApp draws one: an outlined
/// circle in the secondary text colour, the accent with a white check once
/// picked. It takes no room in the layout, so it can sit on top of its row.
/// Returns whether it was clicked (never while disabled).
pub fn round_check(
    ui: &Ui,
    palette: &Palette,
    rect: Rect,
    key: &str,
    checked: bool,
    enabled: bool,
    label: &str,
) -> bool {
    let id = ui.id().with(("round-check", key));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    theme::reveal_focus(&response);
    theme::focus_outline(ui, id, rect.expand(3.0), rect.width() / 2.0 + 3.0);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, checked, label)
    });
    if ui.is_rect_visible(rect) {
        let radius = rect.width() / 2.0 - 1.0;
        if checked {
            ui.painter()
                .circle_filled(rect.center(), radius, palette.accent_fill);
            theme::paint_icon(ui, Icon::Check, rect, rect.width() * 0.7, Color32::WHITE);
        } else {
            let color = if enabled && response.hovered() {
                palette.text
            } else {
                palette.secondary
            };
            ui.painter()
                .circle_stroke(rect.center(), radius - 0.75, egui::Stroke::new(1.5, color));
        }
    }
    enabled
        && response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
}

/// The hover behind a row in a dialog's list: flat, since the dialog itself
/// already floats, with a bubble's corners. It stops two points short of the
/// row above and below, leaving four between neighbours; at the sides it
/// keeps the row's width, so the avatars sit four points inside it.
pub fn dialog_row_highlight(ui: &Ui, rect: Rect, color: Color32) {
    ui.painter().rect_filled(
        rect.shrink2(vec2(0.0, 2.0)),
        CornerRadius::same(BUBBLE_RADIUS),
        color,
    );
}

/// Fades the rightmost `width` points of `rect` into `color`, over content
/// that scrolls on past the edge. One gradient quad.
pub fn fade_right(ui: &Ui, rect: Rect, width: f32, color: Color32) {
    let fade = Rect::from_min_max(pos2(rect.right() - width, rect.top()), rect.max);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(fade.left_top(), Color32::TRANSPARENT);
    mesh.colored_vertex(fade.right_top(), color);
    mesh.colored_vertex(fade.right_bottom(), color);
    mesh.colored_vertex(fade.left_bottom(), Color32::TRANSPARENT);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Fades the leftmost `width` points of `rect` into `color`; the mirror of
/// [`fade_right`].
pub fn fade_left(ui: &Ui, rect: Rect, width: f32, color: Color32) {
    let fade = Rect::from_min_max(rect.min, pos2(rect.left() + width, rect.bottom()));
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(fade.left_top(), color);
    mesh.colored_vertex(fade.right_top(), Color32::TRANSPARENT);
    mesh.colored_vertex(fade.right_bottom(), Color32::TRANSPARENT);
    mesh.colored_vertex(fade.left_bottom(), color);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Fades the topmost `height` points of `rect` into `color`, for a column
/// that scrolls on above.
pub fn fade_top(ui: &Ui, rect: Rect, height: f32, color: Color32) {
    let fade = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + height));
    vertical_fade(ui, fade, color, Color32::TRANSPARENT);
}

/// Fades the bottom `height` points of `rect` into `color`; the mirror of
/// [`fade_top`].
pub fn fade_bottom(ui: &Ui, rect: Rect, height: f32, color: Color32) {
    let fade = Rect::from_min_max(pos2(rect.left(), rect.bottom() - height), rect.max);
    vertical_fade(ui, fade, Color32::TRANSPARENT, color);
}

/// Fills `rect` with a gradient from `top` to `bottom`.
fn vertical_fade(ui: &Ui, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// A horizontal row of chips that scrolls when it overflows. The scroll bar
/// is the app's floating one: hidden at rest, it shows over the bottom of the
/// chips only while the pointer is on the row, and takes no room of its own.
/// A plain mouse wheel scrolls the row too, since most mice have no sideways
/// wheel.
pub fn chip_scroll_row<R>(
    ui: &mut Ui,
    id_salt: &str,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    let output = ui
        .scope(|ui| {
            ui.style_mut().always_scroll_the_only_direction = true;
            egui::ScrollArea::horizontal()
                .id_salt(id_salt)
                .animated(false)
                .auto_shrink([false, true])
                // The fade at the cut edge says the row scrolls on; a bar is noise.
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, add_contents)
        })
        .inner;
    wheel_sideways(ui.ctx(), &output);
    output
}

/// Scrolls a chip row by the wheel or touchpad under the pointer, sideways
/// or up and down, as egui would. egui gives a scroll area the wheel only
/// when the pointer is over its layer as an `Area`, and the chat list's
/// frosted header puts its chips on a layer of its own that is none: the
/// wheel went to the list under it, and the chips never moved. Whatever
/// egui already used is gone from the delta, so nothing scrolls twice.
/// The band a chip row's chips take up. Its scroll area's inner rect can
/// run on down the panel: a fade over all of it would darken the right edge
/// of every chat row under the chips, and the wheel over any of them would
/// move the chips instead of the list.
pub fn chip_band<R>(output: &egui::scroll_area::ScrollAreaOutput<R>) -> Rect {
    let rect = output.inner_rect;
    rect.with_max_y(rect.bottom().min(rect.top() + output.content_size.y))
}

fn wheel_sideways<R>(ctx: &egui::Context, output: &egui::scroll_area::ScrollAreaOutput<R>) {
    let Some(pointer) = ctx.pointer_hover_pos() else {
        return;
    };
    if !chip_band(output).contains(pointer)
        || egui::Popup::is_any_open(ctx)
        || ctx.dragged_id().is_some()
    {
        return;
    }
    let delta = ctx.input(|input| input.smooth_scroll_delta.x + input.smooth_scroll_delta.y);
    if delta == 0.0 {
        return;
    }
    let room = (output.content_size.x - output.inner_rect.width()).max(0.0);
    let mut state = output.state;
    let offset = (state.offset.x - delta).clamp(0.0, room);
    if (offset - state.offset.x).abs() < f32::EPSILON {
        // At its end: the list below takes the rest, as egui's rows do.
        return;
    }
    state.offset.x = offset;
    state.store(ctx, output.id);
    ctx.input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
    ctx.request_repaint();
}

/// A hairline in the palette's outline colour along the bottom `edge` of a
/// bar that content scrolls under, inside the bar. Flat: no shadow below.
pub fn paint_edge_below(ui: &Ui, palette: &Palette, left: f32, right: f32, edge: f32) {
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(left, edge - 1.0), pos2(right, edge)),
        0.0,
        palette.outline,
    );
}

/// The hairline down the right edge of a panel beside content, in the
/// palette's outline colour and inside the panel, as the one along a bar's
/// bottom is. A stroke centred on the edge would lose the half the content
/// beside it paints over, and all but vanish at some display scales.
pub fn paint_edge_beside(ui: &Ui, palette: &Palette, panel: Rect) {
    ui.painter().rect_filled(
        Rect::from_min_max(
            pos2(panel.right() - 1.0, panel.top()),
            pos2(panel.right(), panel.bottom()),
        ),
        0.0,
        palette.outline,
    );
}

/// The side a message bubble's tail points to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// Corner radius of a message bubble.
pub const BUBBLE_RADIUS: u8 = 10;
/// How far a bubble's tail reaches out from its side, and down from its top.
pub const TAIL_WIDTH: f32 = 8.0;
const TAIL_HEIGHT: f32 = 11.0;

/// The corners of a message bubble: the one its tail leaves is square.
pub fn bubble_corners(tail: Option<Side>) -> CornerRadius {
    let mut corners = CornerRadius::same(BUBBLE_RADIUS);
    match tail {
        Some(Side::Left) => corners.nw = 0,
        Some(Side::Right) => corners.ne = 0,
        None => {}
    }
    corners
}

/// A message bubble's backdrop: its fill, and on a dark chat the soft shadow
/// under it. A light chat leaves the bubble flat. On the first message of a
/// run, a small tail at the top corner toward the sender, as the phone draws
/// it. A handful of vertices; bubbles off screen are culled before
/// tessellation. `pixels_per_point` sets the soft edge the Messages style
/// draws for itself, and `screen` is the span of the view the bubble scrolls
/// in, down which Messages shades your own balloons; WhatsApp's style
/// ignores both.
pub fn bubble_shape(
    palette: &Palette,
    rect: Rect,
    fill: Color32,
    tail: Option<Side>,
    pixels_per_point: f32,
    screen: egui::Rangef,
) -> egui::Shape {
    if palette.bubbles == theme::BubbleStyle::Messages {
        // Your own balloons run from the palette's colour at the top of the
        // view to a deeper one at its bottom, as ChatKit's dynamic gradient
        // does; incoming ones are flat.
        let gradient = palette
            .bubble_out_gradient()
            .filter(|_| fill == palette.bubble_out);
        let color = |point: egui::Pos2| match gradient {
            Some((top, bottom)) if screen.span() > 0.0 => top.lerp_to_gamma(
                bottom,
                ((point.y - screen.min) / screen.span()).clamp(0.0, 1.0),
            ),
            _ => fill,
        };
        let outline = messages_balloon(rect, tail, MESSAGES_SCALE);
        return egui::Shape::mesh(fill_outline(&outline, color, 1.0 / pixels_per_point));
    }
    let corners = bubble_corners(tail);
    // Bubbles cast no shadow in either theme: under a dark bubble it read as
    // a dark band along its bottom edge.
    let mut shapes = Vec::new();
    // The tail overlaps the bubble by a few points so no seam shows where
    // the two anti-aliased edges meet.
    let tail_points = tail.map(|side| {
        let (edge, out, into): (f32, f32, f32) = match side {
            Side::Left => (rect.left(), -TAIL_WIDTH, 3.0),
            Side::Right => (rect.right(), TAIL_WIDTH, -3.0),
        };
        let top = rect.top();
        let reach = TAIL_HEIGHT * (TAIL_WIDTH + into.abs()) / TAIL_WIDTH;
        let mut points = vec![
            pos2(edge + into, top),
            pos2(edge + into, top + reach),
            pos2(edge + out, top),
        ];
        // Clockwise winding either way.
        if side == Side::Right {
            points.reverse();
        }
        points
    });
    // The raised edge: the same outline a hair higher, under the fill, so
    // only its top shows, thinning out down the rounded corners.
    let edge = palette.raised_edge(fill);
    let lift = vec2(0.0, -theme::RAISED_EDGE);
    shapes.push(egui::Shape::rect_filled(
        rect.translate(lift),
        corners,
        edge,
    ));
    if let Some(points) = &tail_points {
        shapes.push(egui::Shape::convex_polygon(
            points.iter().map(|point| *point + lift).collect(),
            edge,
            Stroke::NONE,
        ));
    }
    shapes.push(egui::Shape::rect_filled(rect, corners, fill));
    if let Some(points) = tail_points {
        shapes.push(egui::Shape::convex_polygon(points, fill, Stroke::NONE));
    }
    egui::Shape::Vec(shapes)
}

/// A bubble's faint relief: a tight two-layer shadow under `shape` and, in a
/// light palette, a half-point #121F10 stroke at 5% over it. The stroke
/// follows the whole outline, tail included, in the Messages and WhatsApp
/// styles, and the body in the others. Dark palettes get the shadow alone.
pub fn bubble_relief(
    palette: &Palette,
    rect: Rect,
    tail: Option<Side>,
    corners: Option<CornerRadius>,
    shape: egui::Shape,
) -> egui::Shape {
    const LAYERS: [(i8, u8, u8); 2] = [(1, 1, 8), (1, 2, 5)];
    let messages = palette.bubbles == theme::BubbleStyle::Messages;
    let corners = if messages {
        let radius = MESSAGES_BUBBLE_RADIUS.min((rect.height() / 2.0) as u8);
        CornerRadius::same(radius)
    } else {
        corners.unwrap_or_else(|| bubble_corners(tail))
    };
    let [r, g, b, _] = palette.shadow.to_srgba_unmultiplied();
    let mut shapes: Vec<egui::Shape> = LAYERS
        .iter()
        .rev()
        .map(|(y, blur, alpha)| {
            egui::epaint::Shadow {
                offset: [0, *y],
                blur: *blur,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(r, g, b, *alpha),
            }
            .as_shape(rect, corners)
            .into()
        })
        .collect();
    shapes.push(shape);
    if !palette.dark {
        let stroke = Stroke::new(
            theme::OUTLINE_STROKE,
            Color32::from_rgba_unmultiplied(0x12, 0x1F, 0x10, 13),
        );
        if messages {
            let outline = messages_balloon(rect, tail, MESSAGES_SCALE);
            shapes.push(egui::Shape::closed_line(outline, stroke));
        } else if palette.bubbles == theme::BubbleStyle::WhatsApp && tail.is_some() {
            let outline = tailed_outline(rect, corners, tail);
            shapes.push(egui::Shape::closed_line(outline, stroke));
        } else {
            shapes.push(egui::Shape::rect_stroke(
                rect,
                corners,
                stroke,
                egui::StrokeKind::Inside,
            ));
        }
    }
    egui::Shape::Vec(shapes)
}

/// A WhatsApp bubble's outline with its tail: the rounded body, its square
/// tail corner swapped for the wedge's two outer edges, so a stroke runs
/// round both with no seam where they meet.
fn tailed_outline(rect: Rect, corners: CornerRadius, tail: Option<Side>) -> Vec<egui::Pos2> {
    let mut path = Vec::new();
    egui::epaint::tessellator::path::rounded_rectangle(&mut path, rect, corners.into());
    let (corner, wedge) = match tail {
        Some(Side::Left) => (
            rect.left_top(),
            [
                pos2(rect.left(), rect.top() + TAIL_HEIGHT),
                pos2(rect.left() - TAIL_WIDTH, rect.top()),
            ],
        ),
        Some(Side::Right) => (
            rect.right_top(),
            [
                pos2(rect.right() + TAIL_WIDTH, rect.top()),
                pos2(rect.right(), rect.top() + TAIL_HEIGHT),
            ],
        ),
        None => return path,
    };
    // The path runs clockwise from the bottom right, so the square corner's
    // one vertex sits between the left edge and the top (left tail), or the
    // top and the right edge (right tail), the order `wedge` follows.
    if let Some(index) = path.iter().position(|point| point.distance(corner) < 0.01) {
        path.splice(index..=index, wedge);
    }
    path
}

/// How round a Nothing balloon is.
pub const NOTHING_BUBBLE_RADIUS: u8 = 18;
/// How round a Nothing balloon's corners are where it meets the next one in
/// the same sender's run.
const NOTHING_BUBBLE_JOIN: u8 = 4;

/// Translucent grouped balloons used by the Nothing palettes. The two corners
/// that face the next balloon tighten so each sender's run reads as a stack.
pub fn grouped_bubble_shape(
    rect: Rect,
    fill: Color32,
    own: bool,
    first: bool,
    last: bool,
) -> egui::Shape {
    egui::Shape::rect_filled(rect, grouped_bubble_corners(own, first, last), fill)
}

/// A Nothing balloon's corners: tighter on the sender's side where it meets
/// the one before or after it in the same run.
pub fn grouped_bubble_corners(own: bool, first: bool, last: bool) -> CornerRadius {
    let full = NOTHING_BUBBLE_RADIUS;
    let join = NOTHING_BUBBLE_JOIN;
    if own {
        egui::CornerRadius {
            nw: full,
            ne: if !first { join } else { full },
            sw: full,
            se: if !last { join } else { full },
        }
    } else {
        egui::CornerRadius {
            nw: if !first { join } else { full },
            ne: full,
            sw: if !last { join } else { full },
            se: full,
        }
    }
}

/// The text size Messages lays its balloons out for on the Mac: ChatKit's
/// `CKUIBehaviorMac.balloonTextFont` is the 13 pt system font.
pub const MESSAGES_TEXT_SIZE: f32 = 13.0;
/// The size of a message's text in ZapFast, every theme alike.
pub const MESSAGE_TEXT_SIZE: f32 = 14.5;
/// How much larger than Messages' own a ZapFast balloon is drawn: its
/// geometry keeps Apple's proportions to the text it holds.
pub const MESSAGES_SCALE: f32 = MESSAGE_TEXT_SIZE / MESSAGES_TEXT_SIZE;

/// How round a picture without a bubble is in the Messages style: a single
/// line's corner, [`balloon::PILL_RADIUS`] at [`MESSAGES_SCALE`], rounded.
pub const MESSAGES_BUBBLE_RADIUS: u8 = 15;

/// Apple's message balloon, as the vector artwork ChatKit masks Messages'
/// balloons with on the Mac: the `mac-bubble`, `mac-bubble-tailless` and
/// `mac-bubble-multiline` images of
/// `/System/iOSSupport/System/Library/PrivateFrameworks/ChatKit.framework/Resources/Assets.car`
/// (macOS 27, build 26A428), read with `assetutil --info` for their sizes and
/// stretch insets, their PDF paths copied number for number. Lengths are
/// Messages' points at its 13 pt text; x runs out of the balloon toward the
/// tail, y up from the balloon's bottom edge, as in the PDFs.
///
/// The images are 43 points wide, a 38 point body and 5 points beside it for
/// the tail, tailless ones too, so a run's balloons line their bodies up. A
/// single line is 27 points high with circular 13.5 point corners; the
/// multi-line image swaps them for Apple's continuous corner, 14 points each
/// way. Both stretch only between their corners, so the body's straight
/// edges grow and the corners and tail keep their size.
pub mod balloon {
    /// One step of an outline: a straight line or a cubic Bézier curve to a
    /// point, its control points before it.
    #[derive(Clone, Copy, Debug)]
    pub enum Step {
        Line([f32; 2]),
        Cubic([f32; 2], [f32; 2], [f32; 2]),
    }

    /// A single line's corner radius (`mac-bubble.pdf`: `0 13.5 m` to
    /// `13.5 27`).
    pub const PILL_RADIUS: f32 = 13.5;
    /// How far a multi-line balloon's continuous corner reaches along each
    /// edge (`mac-bubble-multiline.pdf`: `14 0` to `0 14`).
    pub const CORNER: f32 = 14.0;
    /// Where a circular corner's control points sit, as a share of its
    /// radius from the corner: Apple's own `6.044156` of `13.5`.
    pub const ARC_HANDLE: f32 = 6.044_156 / 13.5;
    /// A continuous corner from the point [`CORNER`] along one edge to the
    /// point as far along the other, `[along the first, along the second]`
    /// from the corner itself. Three cubics, symmetric about the diagonal.
    pub const CONTINUOUS: [Step; 3] = [
        Step::Cubic(
            [11.29805, 0.0],
            [8.841_847, 0.654_906_2],
            [6.767_773, 1.828_331],
        ),
        Step::Cubic(
            [4.693_699, 3.001_756],
            [3.001_756, 4.693_699],
            [1.828_331, 6.767_773],
        ),
        Step::Cubic([0.654_906_2, 8.841_847], [0.0, 11.29805], [0.0, 14.0]),
    ];
    /// How high above the bottom edge the side leaves its straight line and
    /// curls into the tail.
    pub const TAIL_RISE: f32 = 7.5;
    /// The tail, from [`TAIL_RISE`] up the side to its tip and back along
    /// its underside to the bottom edge, 2 points out: identical in the
    /// single- and multi-line images. The 0.9314 line is Apple's.
    pub const TAIL: [Step; 5] = [
        Step::Cubic([0.0, 6.097_317], [0.27846, 4.847_764], [0.79683, 3.789_906]),
        Step::Line([0.9314, 3.529_458]),
        Step::Cubic(
            [1.53598, 2.418_347],
            [2.41835, 1.535_982],
            [3.52946, 0.931_395_6],
        ),
        Step::Cubic(
            [3.92285, 0.717_337_5],
            [4.34493, 0.538_100_6],
            [TIP[0], TIP[1]],
        ),
        Step::Cubic([3.9079, 0.138_131_4], [2.97008, 0.0], [2.0, 0.0]),
    ];
    /// The tail's tip: how far past the body's side it reaches, and how
    /// high above the bottom edge.
    pub const TIP: [f32; 2] = [4.7935, 0.395_861_1];
    /// Under a single line's tail, the notch back up into the body and its
    /// rounded corner down to the bottom edge, [`PILL_RADIUS`] in.
    pub const PILL_NOTCH: [Step; 2] = [
        Step::Cubic(
            [-0.76855, 0.0],
            [-3.27432, 1.125_069],
            [-5.08506, 2.942_948],
        ),
        Step::Cubic([-7.39191, 1.101_345], [-10.31734, 0.0], [-PILL_RADIUS, 0.0]),
    ];
    /// The same notch under several lines, which joins the continuous
    /// corner's last two curves, [`CORNER`] in.
    pub const MULTILINE_NOTCH: [Step; 3] = [
        Step::Cubic(
            [-0.77363, 0.0],
            [-3.28353, 1.129_208],
            [-5.09503, 2.952_977],
        ),
        Step::Cubic(
            [-5.61882, 2.537_802],
            [-6.17784, 2.162_092],
            [-6.76777, 1.828_331],
        ),
        Step::Cubic([-8.84185, 0.654_906_2], [-11.29805, 0.0], [-CORNER, 0.0]),
    ];
    /// The body of the single-line image: 38 by 27 points.
    pub const PILL_SIZE: [f32; 2] = [38.0, 27.0];
    /// The tallest balloon still drawn as a single line. Messages picks the
    /// image by its line count: one line of its 13 pt text is 29.3 points
    /// high with the 7 point insets above and below it
    /// (`CKUIBehaviorMac.textBalloonPillContentInsets`), two are 44.6; ZapFast
    /// splits the difference.
    pub const SINGLE_LINE_MAX: f32 = 37.0;
}

/// The outline of a Messages balloon whose body fills `rect`, clockwise on
/// screen, flattened to points: Apple's corners, and with `tail` its curl out
/// of the bottom corner on that side, reaching [`balloon::TIP`] past it. All
/// lengths are Apple's times `scale`, shrunk together for a balloon too small
/// for them, so the outline never crosses itself.
pub fn messages_balloon(rect: Rect, tail: Option<Side>, scale: f32) -> Vec<egui::Pos2> {
    use balloon::Step;
    let multiline = rect.height() > balloon::SINGLE_LINE_MAX * scale;
    // A single line is at least the image's own height; anything smaller,
    // or narrower than two corners, takes all of Apple's lengths down
    // together.
    let fit = if multiline {
        2.0 * balloon::CORNER
    } else {
        balloon::PILL_SIZE[1]
    };
    let scale = scale
        .min(rect.height() / fit)
        .min(rect.width() / fit)
        .max(0.0);
    let (left, top, right, bottom) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    let mut points = Vec::new();
    // A corner from the point `reach` along `first` from `corner` to the
    // point as far along `second`.
    let corner = |points: &mut Vec<egui::Pos2>, at: egui::Pos2, first: Vec2, second: Vec2| {
        let place = |[a, b]: [f32; 2]| at + first * (a * scale) + second * (b * scale);
        if multiline {
            let start = place([balloon::CORNER, 0.0]);
            trace(points, start, &balloon::CONTINUOUS, place);
        } else {
            let r = balloon::PILL_RADIUS;
            let h = r * balloon::ARC_HANDLE;
            let start = place([r, 0.0]);
            trace(
                points,
                start,
                &[Step::Cubic([h, 0.0], [0.0, h], [0.0, r])],
                place,
            );
        }
    };
    // Drawn with the tail on the right, then mirrored for the left.
    let side = tail.unwrap_or(Side::Right);
    // Top left, from the left side to the top edge, then top right.
    corner(&mut points, pos2(left, top), vec2(0.0, 1.0), vec2(1.0, 0.0));
    corner(
        &mut points,
        pos2(right, top),
        vec2(-1.0, 0.0),
        vec2(0.0, 1.0),
    );
    if tail.is_some() {
        // Down the side into the tail, and under it back to the bottom
        // edge. Apple's y runs up from the bottom edge.
        let place = |[x, y]: [f32; 2]| pos2(right + x * scale, bottom - y * scale);
        let start = place([0.0, balloon::TAIL_RISE]);
        points.push(start);
        trace(&mut points, start, &balloon::TAIL, place);
        let notch: &[Step] = if multiline {
            &balloon::MULTILINE_NOTCH
        } else {
            &balloon::PILL_NOTCH
        };
        trace(&mut points, place([2.0, 0.0]), notch, place);
    } else {
        corner(
            &mut points,
            pos2(right, bottom),
            vec2(0.0, -1.0),
            vec2(-1.0, 0.0),
        );
    }
    corner(
        &mut points,
        pos2(left, bottom),
        vec2(1.0, 0.0),
        vec2(0.0, -1.0),
    );
    // Straight edges join the corners; drop the points that repeat where
    // one curve ends and the next begins, the last one included.
    points.dedup_by(|b, a| a.distance(*b) < 1e-4);
    if points
        .last()
        .is_some_and(|last| last.distance(points[0]) < 1e-4)
    {
        points.pop();
    }
    if side == Side::Left {
        for point in &mut points {
            point.x = left + right - point.x;
        }
        // Clockwise either way.
        points.reverse();
    }
    points
}

/// Appends `steps` from `start`, placed by `place`, as points: each curve
/// cut into chords about two points long.
fn trace(
    points: &mut Vec<egui::Pos2>,
    start: egui::Pos2,
    steps: &[balloon::Step],
    place: impl Fn([f32; 2]) -> egui::Pos2,
) {
    let mut from = start;
    if points.last().is_none_or(|last| last.distance(start) > 1e-4) {
        points.push(start);
    }
    for step in steps {
        match *step {
            balloon::Step::Line(to) => {
                from = place(to);
                points.push(from);
            }
            balloon::Step::Cubic(b, c, d) => {
                let (b, c, d) = (place(b), place(c), place(d));
                let length = from.distance(b) + b.distance(c) + c.distance(d);
                let count = ((length / 2.0).ceil() as usize).clamp(1, 16);
                points.extend((1..=count).map(|i| {
                    let t = i as f32 / count as f32;
                    let u = 1.0 - t;
                    (from.to_vec2() * (u * u * u)
                        + b.to_vec2() * (3.0 * u * u * t)
                        + c.to_vec2() * (3.0 * u * t * t)
                        + d.to_vec2() * (t * t * t))
                        .to_pos2()
                }));
                from = d;
            }
        }
    }
}

/// Fills a simple polygon, convex or not, in the colour `color` gives each
/// point: triangulated by ear clipping, with a strip `feather` points wide
/// around it that fades to clear, as egui anti-aliases its own shapes. The
/// fill and its edge are one mesh, so no seam can open between them at any
/// scale. A colour that changes linearly over the polygon, such as a
/// vertical gradient, comes out exact, whatever the triangles.
fn fill_outline(
    points: &[egui::Pos2],
    color: impl Fn(egui::Pos2) -> Color32,
    feather: f32,
) -> egui::Mesh {
    let count = points.len();
    let mut mesh = egui::Mesh::default();
    if count < 3 {
        return mesh;
    }
    let area: f32 = (0..count)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % count]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    // Positive on screen, where y grows down, for a clockwise outline.
    let winding = area.signum();
    for i in 0..count {
        let (previous, point, next) = (
            points[(i + count - 1) % count],
            points[i],
            points[(i + 1) % count],
        );
        let outward = |from: egui::Pos2, to: egui::Pos2| {
            let along = (to - from).normalized();
            vec2(along.y, -along.x) * winding
        };
        let (before, after) = (outward(previous, point), outward(point, next));
        let normal = (before + after).normalized();
        // Keep the strip's width along both edges at a corner.
        let scale = 1.0 / normal.dot(before).max(0.5);
        let offset = normal * (feather / 2.0) * scale;
        mesh.colored_vertex(point - offset, color(point));
        mesh.colored_vertex(point + offset, Color32::TRANSPARENT);
    }
    // The edge strip: inner vertices are even, their faded partners odd.
    for i in 0..count as u32 {
        let next = (i + 1) % count as u32;
        mesh.add_triangle(2 * i, 2 * next, 2 * next + 1);
        mesh.add_triangle(2 * i, 2 * next + 1, 2 * i + 1);
    }
    for [a, b, c] in ear_clip(points, winding) {
        mesh.add_triangle(2 * a, 2 * b, 2 * c);
    }
    mesh
}

/// Triangles covering a simple polygon whose vertices wind as `winding`
/// says, by clipping its ears one at a time.
fn ear_clip(points: &[egui::Pos2], winding: f32) -> Vec<[u32; 3]> {
    let cross =
        |a: egui::Pos2, b: egui::Pos2, c: egui::Pos2| (b - a).x * (c - b).y - (b - a).y * (c - b).x;
    let inside = |p: egui::Pos2, a: egui::Pos2, b: egui::Pos2, c: egui::Pos2| {
        let (d1, d2, d3) = (cross(a, b, p), cross(b, c, p), cross(c, a, p));
        d1 * winding > 0.0 && d2 * winding > 0.0 && d3 * winding > 0.0
    };
    let mut left: Vec<usize> = (0..points.len()).collect();
    let mut triangles = Vec::with_capacity(points.len().saturating_sub(2));
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (left[(i + n - 1) % n], left[i], left[(i + 1) % n]);
            cross(points[a], points[b], points[c]) * winding >= 0.0
                && !left
                    .iter()
                    .filter(|&&j| j != a && j != b && j != c)
                    .any(|&j| inside(points[j], points[a], points[b], points[c]))
        });
        // A polygon always has an ear; rounding could hide it, and a fan
        // then covers what is left rather than looping.
        let Some(i) = ear else {
            triangles.extend((1..n - 1).map(|k| [left[0], left[k], left[k + 1]].map(|v| v as u32)));
            return triangles;
        };
        let (a, b, c) = (left[(i + n - 1) % n], left[i], left[(i + 1) % n]);
        triangles.push([a, b, c].map(|v| v as u32));
        left.remove(i);
    }
    triangles.push([left[0], left[1], left[2]].map(|v| v as u32));
    triangles
}

/// Small pill label used for date separators and pinned markers.
pub fn chip(ui: &mut Ui, palette: &Palette, label: &str) -> egui::Response {
    chip_in(
        ui,
        palette,
        label,
        theme::medium(theme::TEXT_CAPTION),
        false,
    )
}

/// The pill over the first message of a day, saying the day and the time on
/// one line ("Today 9:11 AM"): a little bolder than [`chip`], with a faint
/// edge so it reads as an outlined pill on the wallpaper.
pub fn date_chip(ui: &mut Ui, palette: &Palette, label: &str) -> egui::Response {
    chip_in(
        ui,
        palette,
        label,
        theme::semibold(theme::TEXT_CAPTION),
        true,
    )
}

fn chip_in(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    font: egui::FontId,
    edged: bool,
) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, palette.secondary);
    let size = galley.size() + vec2(if edged { 24.0 } else { 20.0 }, 10.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        // The control radius, the corner the menus and the composer use.
        let radius = CornerRadius::same(theme::RADIUS_CONTROL);
        if palette.vibrant() {
            // The menu glass over a vibrant conversation, as the composer and
            // the menus. The pill glass is thinned too far to read as a surface.
            ui.painter().rect_filled(rect, radius, palette.menu_glass());
            ui.painter()
                .rect_stroke(rect, radius, palette.glass_edge(), egui::StrokeKind::Inside);
            ui.painter().galley(
                rect.center() - galley.size() / 2.0,
                galley,
                palette.secondary,
            );
            return response;
        }
        // A dark panel all but vanished on a dark chat; halfway to the
        // incoming bubble's colour it reads as a chip without shouting.
        let fill = if palette.dark {
            palette.panel.lerp_to_gamma(palette.bubble_in, 0.5)
        } else {
            palette.panel
        };
        // Flat on the chat in either theme: no lift shadow, no raised edge.
        ui.painter().rect_filled(rect, radius, fill);
        if edged {
            // A whole point, so the outline reads on a pale wallpaper too.
            let edge = egui::Stroke::new(1.0, palette.text.gamma_multiply(0.1));
            ui.painter()
                .rect_stroke(rect, radius, edge, egui::StrokeKind::Inside);
        }
        ui.painter().galley(
            rect.center() - galley.size() / 2.0,
            galley,
            palette.secondary,
        );
    }
    response
}

/// Selectable pill with an optional count, used for the chat-list filters.
pub fn filter_chip(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    count: usize,
    selected: bool,
) -> egui::Response {
    dotted_chip(ui, palette, None, label, count, selected)
}

/// Colours of a chat-list filter chip as the official WhatsApp app draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WhatsappChip {
    pub fill: Color32,
    pub edge: Color32,
    pub text: Color32,
}

/// The built-in WhatsApp themes' chip colours, `None` for every other palette.
pub(crate) fn whatsapp_chip(palette: &Palette, selected: bool) -> Option<WhatsappChip> {
    if !palette.whatsapp {
        return None;
    }
    let look = match (palette.dark, selected) {
        (false, true) => WhatsappChip {
            fill: Color32::from_rgb(0xD9, 0xFD, 0xD3),
            edge: Color32::from_rgb(0xAC, 0xD9, 0xA4),
            text: Color32::from_rgb(0x15, 0x60, 0x3E),
        },
        (false, false) => WhatsappChip {
            fill: Color32::WHITE,
            edge: Color32::from_rgb(0xE9, 0xED, 0xEF),
            text: Color32::from_rgb(0x54, 0x65, 0x6F),
        },
        (true, true) => WhatsappChip {
            fill: Color32::from_rgb(0x10, 0x35, 0x29),
            edge: Color32::from_rgb(0x1F, 0x5C, 0x45),
            text: Color32::from_rgb(0xD9, 0xFD, 0xD3),
        },
        (true, false) => return None,
    };
    Some(look)
}

/// A filter chip led by a coloured dot, for filters the user named and
/// coloured, such as labels.
pub fn dotted_chip(
    ui: &mut Ui,
    palette: &Palette,
    dot: Option<Color32>,
    label: &str,
    count: usize,
    selected: bool,
) -> egui::Response {
    let official = whatsapp_chip(palette, selected);
    let color = match official {
        Some(look) => look.text,
        None if selected => palette.accent,
        None => palette.secondary,
    };
    let painter = ui.painter();
    let text = painter.layout_no_wrap(label.to_owned(), theme::medium(theme::TEXT_CAPTION), color);
    let number = (count > 0).then(|| {
        painter.layout_no_wrap(
            count.to_string(),
            theme::regular(theme::TEXT_CAPTION),
            color,
        )
    });
    let gap = 5.0;
    let dot_width = if dot.is_some() { 8.0 + gap } else { 0.0 };
    let width =
        dot_width + text.size().x + number.as_ref().map_or(0.0, |number| gap + number.size().x);
    let (rect, response) = ui.allocate_exact_size(vec2(width + 18.0, 28.0), Sense::click());
    theme::reveal_focus(&response);
    theme::focus_outline(ui, response.id, rect, rect.height() / 2.0);
    if ui.is_rect_visible(rect) {
        let radius = rect.height() / 2.0;
        if let Some(look) = official.filter(|_| selected) {
            ui.painter().rect_filled(rect, radius, look.fill);
            ui.painter().rect_stroke(
                rect,
                radius,
                Stroke::new(theme::OUTLINE_STROKE, look.edge),
                egui::StrokeKind::Inside,
            );
        } else if selected {
            ui.painter()
                .rect_filled(rect, radius, palette.accent.gamma_multiply(0.18));
        } else {
            let (hover, edge) = if let Some(look) = official {
                (palette.surface, look.edge)
            } else if palette.vibrant() {
                (
                    palette.tint(theme::TINT_HOVER),
                    palette.tint(theme::TINT_SELECTED + theme::TINT_HOVER),
                )
            } else {
                (palette.surface, palette.surface_active)
            };
            if response.hovered() {
                ui.painter().rect_filled(rect, radius, hover);
            }
            ui.painter().rect_stroke(
                rect,
                radius,
                Stroke::new(theme::OUTLINE_STROKE, edge),
                egui::StrokeKind::Inside,
            );
        }
        if let Some(dot) = dot {
            ui.painter()
                .circle_filled(pos2(rect.left() + 13.0, rect.center().y), 4.0, dot);
        }
        let mut pos = pos2(
            rect.left() + 9.0 + dot_width,
            rect.center().y - text.size().y / 2.0,
        );
        let advance = text.size().x + gap;
        ui.painter().galley(pos, text, color);
        if let Some(number) = number {
            pos.x += advance;
            pos.y = rect.center().y - number.size().y / 2.0;
            ui.painter().galley(pos, number, color);
        }
    }
    response.widget_info(|| {
        let label = if count > 0 {
            format!("{label}, {count} unread")
        } else {
            label.to_owned()
        };
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Fills the corners of `rect` outside `radius` with `color`, so a card
/// whose contents paint square edges reads as rounded. Each corner uses its
/// own radius. A square corner is left alone.
pub fn card_corners(
    rect: egui::Rect,
    radius: impl Into<egui::CornerRadius>,
    color: Color32,
) -> egui::Shape {
    use std::f32::consts::FRAC_PI_2;
    const STEPS: usize = 8;
    let radius = radius.into();
    let mut mesh = egui::Mesh::default();
    // Each corner is a fan from the window corner over the arc inside it.
    let corners = [
        (
            rect.left_top(),
            egui::vec2(1.0, 1.0),
            2.0,
            f32::from(radius.nw),
        ),
        (
            rect.right_top(),
            egui::vec2(-1.0, 1.0),
            3.0,
            f32::from(radius.ne),
        ),
        (
            rect.right_bottom(),
            egui::vec2(-1.0, -1.0),
            0.0,
            f32::from(radius.se),
        ),
        (
            rect.left_bottom(),
            egui::vec2(1.0, -1.0),
            1.0,
            f32::from(radius.sw),
        ),
    ];
    for (corner, inward, quarter, radius) in corners {
        if radius <= 0.0 {
            continue;
        }
        let centre = corner + inward * radius;
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(corner, color);
        for step in 0..=STEPS {
            let angle = (quarter + step as f32 / STEPS as f32) * FRAC_PI_2;
            mesh.colored_vertex(
                centre + radius * egui::vec2(angle.cos(), angle.sin()),
                color,
            );
        }
        for step in 0..STEPS as u32 {
            mesh.add_triangle(base, base + 1 + step, base + 2 + step);
        }
    }
    egui::Shape::mesh(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A badge's text is centred by its glyphs: the ink of "@" and of a
    /// count lands on the round's centre, whatever room the font keeps above
    /// and below it, and the text stays centred across.
    #[test]
    fn badge_text_is_centred_by_its_glyphs() {
        let ctx = egui::Context::default();
        let mut checked = 0;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let center = pos2(40.5, 17.25);
            for text in ["@", "18", "876"] {
                let galley = ui.painter().layout_no_wrap(
                    text.to_owned(),
                    egui::FontId::proportional(12.0),
                    Color32::WHITE,
                );
                let at = ink_centered(&galley, center);
                let ink = galley.mesh_bounds.translate(at.to_vec2());
                assert!((ink.center().y - center.y).abs() < 1e-3, "{text}: {ink:?}");
                assert!((at.x + galley.size().x / 2.0 - center.x).abs() < 1e-3);
                checked += 1;
            }
        });
        output.textures_delta.clear();
        assert_eq!(checked, 3);
    }

    /// WhatsApp's chips take the official greens; other palettes keep the
    /// accent tint.
    #[test]
    fn whatsapp_chips_use_the_official_greens() {
        use crate::theme::Palette;
        let light = whatsapp_chip(&Palette::light(), true).expect("light");
        assert_eq!(light.fill, Color32::from_rgb(0xD9, 0xFD, 0xD3));
        let dark = whatsapp_chip(&Palette::dark(), true).expect("dark");
        assert_eq!(dark.text, Color32::from_rgb(0xD9, 0xFD, 0xD3));
        let mut other = Palette::light();
        other.whatsapp = false;
        assert!(whatsapp_chip(&other, true).is_none());
    }

    /// A switch that is on keeps a knob that stands out from its track in
    /// every built-in palette: white on the green accents, dark on Nothing
    /// Dark's near-white one.
    #[test]
    fn an_on_switch_keeps_its_knob_visible() {
        use crate::theme::Palette;
        for palette in [
            Palette::light(),
            Palette::dark(),
            Palette::nothing_light(),
            Palette::nothing_dark(),
        ] {
            let knob = switch_knob(&palette);
            let track = palette.accent_fill;
            // The WhatsApp palettes' track is #51a768 in both modes. A white
            // knob on it is about 2.97:1, which is how the macOS app draws
            // the switch.
            if palette.whatsapp {
                assert_eq!(knob, Color32::WHITE);
                assert!(theme::contrast(knob, track) > 2.5, "{knob:?} on {track:?}");
                continue;
            }
            assert!(theme::contrast(knob, track) >= 3.0, "{knob:?} on {track:?}");
        }
        assert_eq!(switch_knob(&Palette::dark()), Color32::WHITE);
        assert_eq!(
            switch_knob(&Palette::nothing_dark()),
            Palette::nothing_dark().on_accent
        );
    }

    /// A name too wide for its room rests three seconds at its start, eases
    /// to its end at 40 points a second on average, rests there as long, and
    /// comes back the same way. One that fits never moves or repaints.
    #[test]
    fn scrolling_text_steps_its_crossing_while_a_screen_reader_is_attached() {
        use std::time::Duration;
        // Wide text in a narrow room, drawn in the middle of its first
        // crossing (after the 3 s rest), when it asks for every frame.
        let delay = |reader: bool| {
            let ctx = crate::motion::tests::reading(reader);
            let draw = |ctx: &egui::Context, time: f64| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        time: Some(time),
                        ..Default::default()
                    },
                    |ui| {
                        ui.set_max_width(60.0);
                        scrolling_text(
                            ui,
                            "A picture with a very long name indeed.jpg",
                            egui::FontId::proportional(14.0),
                            Color32::WHITE,
                            Color32::BLACK,
                        );
                    },
                );
                output.textures_delta.clear();
                output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
            };
            draw(&ctx, 0.0);
            draw(&ctx, 3.5)
        };
        assert_eq!(delay(false), Duration::ZERO);
        let stepped = delay(true);
        assert!(
            stepped > Duration::from_millis(75) && stepped <= crate::motion::STEP,
            "{stepped:?}"
        );
    }

    #[test]
    fn scrolling_text_rests_at_each_end_and_crosses_in_between() {
        use std::time::Duration;
        assert_eq!(scroll_offset(10.0, 0.0), (0.0, None));
        // 80 points over: two seconds each way, a ten-second round trip.
        let at = |seconds| scroll_offset(seconds, 80.0);
        assert_eq!(at(0.0), (0.0, Some(Duration::from_secs(3))));
        assert_eq!(at(2.0).0, 0.0);
        assert_eq!(
            at(4.0),
            (40.0, Some(Duration::ZERO)),
            "halfway at the midpoint"
        );
        assert!(at(3.2).0 < 80.0 * 0.1 / 2.0, "starts gently");
        assert_eq!(at(5.0), (80.0, Some(Duration::from_secs(3))));
        assert_eq!(at(7.5).0, 80.0);
        assert_eq!(at(9.0).0, 40.0, "halfway back");
        assert_eq!(at(10.0).0, 0.0, "a new round trip begins at the start");
        assert_eq!(at(14.0).0, 40.0);
    }

    /// Opens a submenu of `items` in a window `window` points wide, and
    /// returns its rows' rect with what `menu_width` asks for them.
    fn shown_submenu(items: &[&str], window: f32) -> (Rect, f32) {
        let palette = Palette::dark();
        let ctx = egui::Context::default();
        let row = pos2(60.0, 60.0);
        let frame = |events| {
            let mut shown = None;
            let mut expected = 0.0;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(window, 800.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    expected = menu_width(ui, items, true);
                    let button = ui.button("Menu");
                    egui::Popup::menu(&button)
                        .open_memory(Some(egui::SetOpenCommand::Bool(true)))
                        .at_position(row - vec2(40.0, 20.0))
                        .width(200.0)
                        .frame(menu_frame(&palette))
                        .show(|ui| {
                            shown = submenu(ui, &palette, Icon::Volume2, "Sound", items, |ui| {
                                for item in items {
                                    menu_item(ui, &palette, None, item);
                                }
                            })
                            .map(|inner| inner.response.rect);
                        });
                },
            );
            output.textures_delta.clear();
            shown.map(|rect| (rect, expected))
        };
        frame(vec![]);
        let mut shown = None;
        for _ in 0..4 {
            shown = frame(vec![egui::Event::PointerMoved(row)]);
        }
        shown.expect("the submenu opens on hover")
    }

    /// A submenu is as wide as its labels, not egui's whole `menu_width`,
    /// which left a wide blank strip after "Notification sound" and
    /// "Labels" rows.
    #[test]
    fn a_submenu_is_as_wide_as_its_labels() {
        let items = ["Default", "Choose a file…"];
        let (rect, expected) = shown_submenu(&items, 1600.0);
        assert!(
            (rect.width() - expected).abs() <= 4.0,
            "a submenu for {items:?} is {} points wide, not about {expected}",
            rect.width()
        );
    }

    /// A label wider than the window, such as a custom sound's long file
    /// name, leaves the submenu inside the window.
    #[test]
    fn a_submenu_never_outgrows_the_window() {
        let long = "a very long notification sound file name ".repeat(12) + ".ogg";
        let items = ["Default", long.as_str()];
        let window = 500.0;
        let (rect, expected) = shown_submenu(&items, window);
        assert!(expected > window, "the label is wider than the window");
        assert!(
            rect.left() >= 0.0 && rect.right() <= window,
            "a submenu at {rect:?} runs off a {window}-point window"
        );
        assert!(
            rect.width() + 2.0 * SUBMENU_WINDOW_GAP <= window + 0.5,
            "a submenu {} points wide leaves no gap in a {window}-point window",
            rect.width()
        );
    }

    /// A row without an icon drawn by `menu_item_inset` starts its words
    /// where the rows with an icon start theirs, not at the edge as a plain
    /// row without one does.
    #[test]
    fn an_inset_menu_row_lines_up_with_the_rows_that_have_icons() {
        let palette = Palette::dark();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(200.0);
            menu_item(ui, &palette, Some(Icon::Copy), "With icon");
            menu_item_inset(ui, &palette, "Inset");
            menu_item(ui, &palette, None, "Plain");
        });
        output.textures_delta.clear();
        let left = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos.x),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{label} is drawn"))
        };
        assert_eq!(left("Inset"), left("With icon"));
        assert!(left("Plain") < left("Inset"));
    }

    /// The blur widths of every blurred rectangle in `shapes`, in the order
    /// they paint.
    fn blurs(shapes: &[egui::epaint::ClippedShape]) -> Vec<f32> {
        fn walk(shape: &egui::Shape, into: &mut Vec<f32>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, into)),
                egui::Shape::Rect(rect) if rect.blur_width > 0.0 => into.push(rect.blur_width),
                _ => {}
            }
        }
        let mut into = Vec::new();
        for clipped in shapes {
            walk(&clipped.shape, &mut into);
        }
        into
    }

    /// The shapes of an open menu, lifted or only frosted, once its first
    /// frame has measured it.
    fn open_menu_shapes(lifted: bool) -> Vec<egui::epaint::ClippedShape> {
        let palette = Palette::light();
        let ctx = egui::Context::default();
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let button = ui.button("Menu");
                let popup = egui::Popup::menu(&button)
                    .open_memory(Some(egui::SetOpenCommand::Bool(true)))
                    .at_position(pos2(40.0, 40.0))
                    .width(160.0);
                let row = |ui: &mut Ui| {
                    menu_item(ui, &palette, None, "Row");
                };
                if lifted {
                    popup.show_lifted(ui.ctx(), &palette, row);
                } else {
                    popup
                        .frame(menu_frame(&palette))
                        .show_frosted(ui.ctx(), row);
                }
            });
            output.textures_delta.clear();
            shapes = output.shapes;
        }
        shapes
    }

    /// A message's menu lifts off the window on five shadows painted
    /// farthest first, each softer than the one in front of it, in place of
    /// the single shadow other menus keep.
    #[test]
    fn a_lifted_menu_casts_a_layered_shadow() {
        let lifted = blurs(&open_menu_shapes(true));
        assert_eq!(lifted.len(), 5, "{lifted:?}");
        assert!(
            lifted.windows(2).all(|pair| pair[0] > pair[1]),
            "{lifted:?}"
        );
        assert_eq!(blurs(&open_menu_shapes(false)).len(), 1);
    }

    /// Sent shows one tick and delivered or read two, drawn from our own
    /// glyphs, where the second tick reaches as high as the first (#249).
    #[test]
    fn delivery_ticks_are_our_own_equal_height_glyphs() {
        assert_eq!(tick_icon(Delivery::Sent), Some(Icon::DeliveryTick));
        for status in [Delivery::Delivered, Delivery::Read, Delivery::Played] {
            assert_eq!(tick_icon(status), Some(Icon::DeliveryTicks));
        }
        assert_eq!(tick_icon(Delivery::None), None);
        let svg = include_str!("../../assets/icons/delivery-ticks.svg");
        let tops: Vec<(f32, f32)> = svg
            .lines()
            .filter_map(|line| line.trim().strip_prefix("<path d=\"M"))
            .map(|path| {
                let numbers: Vec<f32> = path
                    .split(['"', ' '])
                    .take(6)
                    .map(|number| number.parse().expect("a coordinate"))
                    .collect();
                // The long arm ends at the path's last point, its top.
                (numbers[4], numbers[5])
            })
            .collect();
        assert_eq!(tops.len(), 2, "two ticks");
        assert_eq!(tops[0].1, tops[1].1, "both ticks are as tall: {tops:?}");
        assert!(tops[1].0 > tops[0].0, "the second tick sits to the right");
    }

    /// A line of Arabic cut to its width ends with the ellipsis where the
    /// text ends (its left, in a right-to-left line), inside the width, with
    /// whole words before it (#72).
    #[test]
    fn a_cut_right_to_left_line_stays_in_its_width_and_ends_in_an_ellipsis() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for text in [
                "المنصب بتاعك مش هو اللي بيحدد قيمتك في الحياة يا صاحبي",
                "39: المنصب بتاعك مش هو اللي بيحدد قيمتك في الحياة",
            ] {
                let line = line(
                    ui,
                    text,
                    egui::FontId::proportional(13.0),
                    Color32::WHITE,
                    150.0,
                    1,
                );
                let galley = &line.galley;
                assert_eq!(galley.rows.len(), 1, "{text}");
                assert!(galley.size().x <= 150.0, "{text}: {}", galley.size().x);
                let shown = galley.text();
                assert!(shown.ends_with('…'), "{shown}");
                let kept = shown.trim_end_matches('…');
                assert!(text.starts_with(kept), "the start is kept: {shown}");
                // The ellipsis is drawn leftmost: the text ends on the left.
                let row = &galley.rows[0];
                let mark = row.glyphs.iter().find(|glyph| glyph.chr == '…').unwrap();
                assert!(
                    row.glyphs
                        .iter()
                        .filter(|glyph| bidi::is_strong_rtl(glyph.chr))
                        .all(|glyph| glyph.pos.x > mark.pos.x),
                    "{shown}"
                );
                assert_eq!(line.accessible_text, text);
            }
            // A line that fits is left alone.
            let short = line(
                ui,
                "مرحبا",
                egui::FontId::proportional(13.0),
                Color32::WHITE,
                150.0,
                1,
            );
            assert_eq!(short.galley.text(), "مرحبا");
        });
        output.textures_delta.clear();
    }

    #[test]
    fn a_tail_squares_its_corner_and_points_toward_the_sender() {
        assert_eq!(bubble_corners(None), CornerRadius::same(BUBBLE_RADIUS));
        let left = bubble_corners(Some(Side::Left));
        assert_eq!((left.nw, left.ne), (0, BUBBLE_RADIUS));
        let right = bubble_corners(Some(Side::Right));
        assert_eq!((right.nw, right.ne), (BUBBLE_RADIUS, 0));

        let rect = Rect::from_min_size(pos2(100.0, 50.0), vec2(200.0, 40.0));
        let palette = Palette::light();
        for (side, outside) in [(Side::Left, 92.0), (Side::Right, 308.0)] {
            let egui::Shape::Vec(shapes) =
                bubble_shape(&palette, rect, palette.bubble_out, Some(side), 2.0, SCREEN)
            else {
                panic!("a bubble is a list of shapes");
            };
            // The tail's tip reaches out of the bubble at its top edge. The
            // tail is the last filled triangle, over its shadow and edge.
            let tip = shapes
                .iter()
                .rev()
                .find_map(|shape| match shape {
                    egui::Shape::Path(path) if path.fill == palette.bubble_out => Some(path),
                    _ => None,
                })
                .into_iter()
                .flat_map(|path| path.points.iter())
                .find(|point| !rect.contains(**point));
            assert_eq!(tip.copied(), Some(pos2(outside, rect.top())));
        }
        // Later messages of a run draw no tail.
        let egui::Shape::Vec(shapes) =
            bubble_shape(&palette, rect, palette.bubble_in, None, 2.0, SCREEN)
        else {
            panic!("a bubble is a list of shapes");
        };
        assert!(
            !shapes
                .iter()
                .any(|shape| matches!(shape, egui::Shape::Path(_)))
        );
    }

    /// A WhatsApp bubble casts no shadow in either theme, and a date chip
    /// casts none in either theme. A WhatsApp list row is a flat fill of the
    /// colour it is given, hovered or selected, light or dark.
    #[test]
    fn light_messages_and_rows_are_flat() {
        // WhatsApp rows stay a flat fill at every Glass. Solid Glass is what
        // the bubble checks below were written against.
        crate::backdrop::set_glass(1.0);
        let rect = Rect::from_min_size(pos2(100.5, 50.25), vec2(213.75, 41.5));
        let light = Palette::light();
        let dark = Palette::dark();
        for palette in [&light, &dark] {
            for fill in [palette.bubble_out, palette.bubble_in] {
                for tail in [None, Some(Side::Left), Some(Side::Right)] {
                    let shape = bubble_shape(palette, rect, fill, tail, 2.0, SCREEN);
                    assert!(
                        !uses_color(&shape, palette.bubble_shadow().color),
                        "a bubble casts a shadow (dark: {})",
                        palette.dark
                    );
                }
            }
        }

        for palette in [&light, &dark] {
            let ctx = egui::Context::default();
            // Medium text uses the named inter-medium family, which exists
            // only after the interface fonts are installed.
            crate::theme::install(&ctx);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                chip(ui, palette, "Thursday, 15 October 2026");
            });
            output.textures_delta.clear();
            assert!(
                output
                    .shapes
                    .iter()
                    .all(|clipped| !uses_color(&clipped.shape, palette.bubble_shadow().color)),
                "a date chip casts a shadow (dark: {})",
                palette.dark
            );
        }

        let card = Rect::from_min_size(pos2(8.0, 8.0), vec2(240.0, 64.0));
        for (palette, color) in [
            (&light, light.surface_hover),
            (&light, light.surface_active),
            (&dark, dark.surface_active),
        ] {
            let ctx = egui::Context::default();
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                highlight_card(ui, palette, card, color);
            });
            output.textures_delta.clear();
            let fills: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Rect(shape) => Some((shape.rect, shape.fill)),
                    _ => None,
                })
                .collect();
            assert_eq!(fills, vec![(card, color)]);
        }
    }

    /// The elevated row is a card, inset from the list's sides, with the
    /// avatar and trailing text further in than the card.
    #[test]
    fn elevated_row_clears_the_list_edges() {
        // WhatsApp's selected row is this flat card at every Glass.
        crate::backdrop::set_glass(1.0);
        let ctx = egui::Context::default();
        let dark = Palette::dark();
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(300.0, theme::ROW_HEIGHT));
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            row_highlight(ui, &dark, rect, dark.surface_active);
        });
        output.textures_delta.clear();
        let card = rect.shrink2(vec2(ROW_CARD_X, 2.0));
        let fills: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(shape) if shape.fill == dark.surface_active => Some(shape.rect),
                _ => None,
            })
            .collect();
        assert_eq!(fills, vec![card]);
        assert!(
            card.left() - rect.left() >= 8.0 && rect.right() - card.right() >= 8.0,
            "the elevated card needs room at both sides"
        );
        assert!(
            rect.left() + ROW_SIDE - card.left() >= 16.0
                && card.right() - (rect.right() - ROW_SIDE) >= 16.0,
            "the avatar and trailing text sit well inside the card"
        );
    }

    fn uses_color(shape: &egui::Shape, color: Color32) -> bool {
        match shape {
            egui::Shape::Rect(shape) => shape.fill == color,
            egui::Shape::Path(path) => path.fill == color,
            egui::Shape::Mesh(mesh) => mesh.vertices.iter().any(|vertex| vertex.color == color),
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| uses_color(shape, color)),
            _ => false,
        }
    }

    /// Every shape-checking test below draws into this view.
    const SCREEN: egui::Rangef = egui::Rangef {
        min: 0.0,
        max: 800.0,
    };

    /// Twice the signed area of `outline`: positive when it runs clockwise
    /// on screen, where y grows down.
    fn twice_area(outline: &[egui::Pos2]) -> f32 {
        (0..outline.len())
            .map(|i| {
                let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
                a.x * b.y - b.x * a.y
            })
            .sum()
    }

    /// The balloon mirrored back from the left, in the same order, so its
    /// tail is checked as a right one.
    fn as_right(rect: Rect, side: Side, scale: f32) -> Vec<egui::Pos2> {
        let mut outline = messages_balloon(rect, Some(side), scale);
        if side == Side::Left {
            for point in &mut outline {
                point.x = rect.left() + rect.right() - point.x;
            }
            outline.reverse();
        }
        outline
    }

    /// One line of Messages' text and two, at a scale: 29.3 and 44.6 points
    /// high at its own size.
    fn balloons(scale: f32) -> [Rect; 2] {
        [29.3, 44.6]
            .map(|height| Rect::from_min_size(pos2(100.0, 100.0), vec2(180.0, height) * scale))
    }

    /// The tail curls out of the bottom corner exactly as far as Apple's:
    /// its tip 4.7935 points past the body's side and 0.3959 above its
    /// bottom, nothing below the bottom edge or past the other side, and
    /// the side straight down to 7.5 points above the bottom.
    #[test]
    fn messages_tail_reaches_as_far_as_apples() {
        for scale in [1.0, MESSAGES_SCALE, 2.0] {
            for rect in balloons(scale) {
                for side in [Side::Right, Side::Left] {
                    let outline = as_right(rect, side, scale);
                    let tip = outline
                        .iter()
                        .copied()
                        .max_by(|a, b| a.x.total_cmp(&b.x))
                        .unwrap();
                    let expected = pos2(
                        rect.right() + balloon::TIP[0] * scale,
                        rect.bottom() - balloon::TIP[1] * scale,
                    );
                    assert!(
                        tip.distance(expected) < 1e-3,
                        "{side:?} at {scale}: the tip is at {tip:?}, not {expected:?}"
                    );
                    assert!(
                        outline.iter().all(|point| point.y <= rect.bottom() + 1e-3
                            && point.y >= rect.top() - 1e-3
                            && point.x >= rect.left() - 1e-3),
                        "{side:?} at {scale}: the balloon leaves its body's bounds"
                    );
                    // The side: points on the body's edge reach down to the
                    // tail's start and no further.
                    let lowest_on_side = outline
                        .iter()
                        .filter(|point| (point.x - rect.right()).abs() < 1e-3)
                        .map(|point| point.y)
                        .fold(f32::MIN, f32::max);
                    assert!(
                        (lowest_on_side - (rect.bottom() - balloon::TAIL_RISE * scale)).abs()
                            < 1e-3,
                        "{side:?} at {scale}: the side leaves for the tail at {lowest_on_side}"
                    );
                }
                // Without a tail the body is all there is.
                let tailless = messages_balloon(rect, None, scale);
                let right = tailless.iter().map(|p| p.x).fold(f32::MIN, f32::max);
                assert!((right - rect.right()).abs() < 1e-3);
            }
        }
    }

    /// A single line has circular corners of 13.5 points; several lines
    /// Apple's continuous corner, which meets its edges 14 points from the
    /// corner and passes through the joins of its three curves.
    #[test]
    fn messages_corners_are_apples() {
        for scale in [1.0, MESSAGES_SCALE, 2.0] {
            let [single, multiple] = balloons(scale);
            let radius = balloon::PILL_RADIUS * scale;
            let centre = single.left_top() + vec2(radius, radius);
            let corner: Vec<_> = messages_balloon(single, None, scale)
                .into_iter()
                .filter(|point| point.x <= centre.x && point.y <= centre.y)
                .collect();
            assert!(corner.len() > 4, "the corner is a curve");
            for point in &corner {
                // Apple's arc is a cubic, a few thousandths off the circle.
                assert!(
                    (point.distance(centre) - radius).abs() < 0.01 * scale,
                    "{point:?} is off the {radius} point corner"
                );
            }
            let outline = messages_balloon(multiple, None, scale);
            let reach = balloon::CORNER * scale;
            for expected in [
                multiple.left_top() + vec2(0.0, reach),
                multiple.left_top() + vec2(reach, 0.0),
                multiple.right_top() + vec2(-6.767_773, 1.828_331) * scale,
                multiple.right_top() + vec2(-1.828_331, 6.767_773) * scale,
                multiple.left_bottom() + vec2(6.767_773, -1.828_331) * scale,
            ] {
                assert!(
                    outline.iter().any(|point| point.distance(expected) < 1e-3),
                    "the continuous corner misses {expected:?} at {scale}"
                );
            }
            // A taller balloon of several lines keeps the same corners.
            let tall = Rect::from_min_size(multiple.min, vec2(multiple.width(), 300.0));
            assert!(
                messages_balloon(tall, Some(Side::Right), scale)
                    .iter()
                    .any(|point| point.distance(tall.right_top() + vec2(-reach, 0.0)) < 1e-3)
            );
        }
    }

    /// Every balloon, any size, tail or none, is one closed outline that
    /// never crosses itself, runs clockwise, and repeats no point.
    #[test]
    fn messages_balloons_are_simple_closed_outlines() {
        let crosses = |a: egui::Pos2, b: egui::Pos2, c: egui::Pos2, d: egui::Pos2| {
            let turn = |p: egui::Pos2, q: egui::Pos2, r: egui::Pos2| {
                (q - p).x * (r - p).y - (q - p).y * (r - p).x
            };
            let (d1, d2) = (turn(a, b, c), turn(a, b, d));
            let (d3, d4) = (turn(c, d, a), turn(c, d, b));
            d1 * d2 < 0.0 && d3 * d4 < 0.0
        };
        let sizes = [
            vec2(10.0, 10.0),
            vec2(30.0, 20.0),
            vec2(36.0, 32.7),
            vec2(400.0, 32.7),
            vec2(60.0, 49.8),
            vec2(420.0, 240.0),
        ];
        for scale in [1.0, MESSAGES_SCALE, 2.0] {
            for size in sizes {
                let rect = Rect::from_min_size(pos2(12.5, 40.25), size);
                for tail in [None, Some(Side::Left), Some(Side::Right)] {
                    let outline = messages_balloon(rect, tail, scale);
                    let n = outline.len();
                    assert!(n >= 8, "{size:?} {tail:?}: {n} points");
                    assert!(
                        twice_area(&outline) > 0.0,
                        "{size:?} {tail:?}: not clockwise"
                    );
                    for i in 0..n {
                        assert!(
                            outline[i].distance(outline[(i + 1) % n]) > 1e-5,
                            "{size:?} {tail:?}: a point repeats at {i}"
                        );
                        for j in i + 2..n {
                            if (j + 1) % n == i {
                                continue;
                            }
                            assert!(
                                !crosses(
                                    outline[i],
                                    outline[(i + 1) % n],
                                    outline[j],
                                    outline[(j + 1) % n]
                                ),
                                "{size:?} {tail:?} at {scale}: edges {i} and {j} cross"
                            );
                        }
                    }
                }
            }
        }
    }

    /// The balloon grows with the text it holds: at twice the scale, a body
    /// twice the size has a tail reaching twice as far and four times the
    /// area. ZapFast's scale is its text size over Messages' 13 points.
    #[test]
    fn messages_balloons_scale_with_text_size() {
        assert_eq!(MESSAGES_SCALE, MESSAGE_TEXT_SIZE / MESSAGES_TEXT_SIZE);
        assert_eq!(
            MESSAGES_BUBBLE_RADIUS,
            (balloon::PILL_RADIUS * MESSAGES_SCALE).round() as u8
        );
        for (rect, tail) in balloons(1.0).into_iter().zip([Some(Side::Right), None]) {
            let small = messages_balloon(rect, tail, 1.0);
            let big = messages_balloon(Rect::from_min_size(rect.min, rect.size() * 2.0), tail, 2.0);
            let ratio = twice_area(&big) / twice_area(&small);
            assert!((ratio - 4.0).abs() < 0.02, "{ratio}");
            let reach = |outline: &[egui::Pos2]| {
                outline.iter().map(|p| p.x).fold(f32::MIN, f32::max) - rect.left()
            };
            assert!((reach(&big) - 2.0 * reach(&small)).abs() < 1e-3);
        }
    }

    /// The outline is filled exactly, concave notch and all: its triangles
    /// cover its area and no more, every point has a filled vertex and a
    /// clear one just outside, a feather one pixel wide at every scale, all
    /// in one mesh so nothing can open between tail and body. Tailless
    /// balloons are meshes too.
    #[test]
    fn messages_balloons_are_filled_as_their_outline() {
        let palette = Palette::messages();
        let rect = Rect::from_min_size(pos2(100.0, 100.0), vec2(200.0, 34.0));
        for tail in [Some(Side::Right), Some(Side::Left), None] {
            let outline = messages_balloon(rect, tail, MESSAGES_SCALE);
            let area = |a: egui::Pos2, b: egui::Pos2, c: egui::Pos2| {
                ((b - a).x * (c - a).y - (b - a).y * (c - a).x).abs() / 2.0
            };
            let triangles = ear_clip(&outline, 1.0);
            assert_eq!(triangles.len(), outline.len() - 2);
            let covered: f32 = triangles
                .iter()
                .map(|t| {
                    area(
                        outline[t[0] as usize],
                        outline[t[1] as usize],
                        outline[t[2] as usize],
                    )
                })
                .sum();
            let polygon = twice_area(&outline) / 2.0;
            assert!(
                (covered - polygon).abs() < 0.5,
                "{tail:?}: {covered} for {polygon}"
            );
            for ppp in [1.0, 1.25, 1.5, 2.0] {
                let egui::Shape::Mesh(mesh) =
                    bubble_shape(&palette, rect, palette.bubble_in, tail, ppp, SCREEN)
                else {
                    panic!("a Messages balloon is one mesh");
                };
                assert_eq!(mesh.vertices.len(), outline.len() * 2);
                for (pair, point) in mesh.vertices.chunks(2).zip(&outline) {
                    assert_eq!(pair[0].color, palette.bubble_in);
                    assert_eq!(pair[1].color, Color32::TRANSPARENT);
                    // Half a pixel either side of the outline, wider only
                    // where a sharp corner keeps the strip's width.
                    let inner = pair[0].pos.distance(*point) * ppp;
                    let outer = pair[1].pos.distance(*point) * ppp;
                    assert!((0.499..=1.001).contains(&inner), "{inner} at {ppp}");
                    assert!((inner - outer).abs() < 1e-3, "{inner} and {outer}");
                }
                // The fill uses only filled vertices, so it meets the
                // feather along shared edges.
                let strip = 6 * outline.len();
                assert!(mesh.indices[strip..].iter().all(|index| index % 2 == 0));
            }
        }
    }

    /// Your own balloons shade from the palette's colour at the top of the
    /// view to Messages' deeper one at its bottom; others' stay flat, and
    /// WhatsApp's palettes have no gradient.
    #[test]
    fn messages_own_balloons_shade_down_the_view() {
        for palette in [Palette::messages(), Palette::messages_light()] {
            let (top, bottom) = palette.bubble_out_gradient().expect("a gradient");
            assert_eq!(top, palette.bubble_out);
            let at = |y: f32| Rect::from_min_size(pos2(100.0, y), vec2(200.0, 34.0));
            let colour = |rect: Rect, fill: Color32| {
                let egui::Shape::Mesh(mesh) =
                    bubble_shape(&palette, rect, fill, Some(Side::Right), 2.0, SCREEN)
                else {
                    panic!("a Messages balloon is one mesh");
                };
                mesh.vertices[0].color
            };
            let high = colour(at(0.0), palette.bubble_out);
            let low = colour(at(SCREEN.max - 34.0), palette.bubble_out);
            assert_eq!(colour(at(-200.0), palette.bubble_out), top);
            assert!(high != low && low != top);
            let lum = |c: Color32| u32::from(c.r()) + u32::from(c.g()) + u32::from(c.b());
            assert!(lum(low) < lum(high), "deeper toward the bottom");
            assert_eq!(colour(at(SCREEN.max + 200.0), palette.bubble_out), bottom);
            assert_eq!(colour(at(400.0), palette.bubble_in), palette.bubble_in);
        }
        assert_eq!(Palette::dark().bubble_out_gradient(), None);
        assert_eq!(Palette::light().bubble_out_gradient(), None);
    }

    /// The knob radius and the track outline a switch paints in one state.
    fn switch_shapes(on: bool) -> (f32, f32) {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        let mut value = on;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            switch(ui, &crate::theme::Palette::light(), &mut value);
        });
        output.textures_delta.clear();
        let mut knob = 0.0_f32;
        let mut outline = 0.0_f32;
        for clipped in &output.shapes {
            match &clipped.shape {
                egui::Shape::Circle(circle) => knob = knob.max(circle.radius),
                egui::Shape::Rect(rect) => outline = outline.max(rect.stroke.width),
                _ => {}
            }
        }
        (knob, outline)
    }

    /// On and off differ in shape, not only in colour (WCAG 1.4.1).
    #[test]
    fn a_switch_shows_its_state_without_colour() {
        let (off_knob, off_outline) = switch_shapes(false);
        let (on_knob, on_outline) = switch_shapes(true);
        assert!(off_outline > 0.0, "the off track is outlined");
        assert_eq!(on_outline, 0.0, "the on track is filled, not outlined");
        assert!(on_knob > off_knob, "the knob grows when on");
    }

    #[test]
    fn card_corners_cover_only_outside_the_rounding() {
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(200.0, 100.0));
        let egui::Shape::Mesh(mesh) = super::card_corners(rect, 12.0, Color32::RED) else {
            panic!("a mesh");
        };
        for vertex in &mesh.vertices {
            assert!(rect.expand(0.01).contains(vertex.pos));
            // Every vertex is a corner or on an arc: never inside the rounding.
            assert!(rect.shrink(12.0).distance_to_pos(vertex.pos) >= 12.0 - 0.01);
        }
        // Four fans of eight triangles.
        assert_eq!(mesh.indices.len(), 4 * 8 * 3);
    }

    #[test]
    fn card_corners_leave_a_square_corner_alone() {
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(200.0, 100.0));
        let radius = egui::CornerRadius {
            nw: 12,
            ne: 0,
            sw: 12,
            se: 12,
        };
        let egui::Shape::Mesh(mesh) = super::card_corners(rect, radius, Color32::RED) else {
            panic!("a mesh");
        };
        // The square corner adds no fan.
        assert_eq!(mesh.indices.len(), 3 * 8 * 3);
        assert!(
            mesh.vertices
                .iter()
                .all(|vertex| vertex.pos != rect.right_top())
        );
    }
}

#[cfg(test)]
mod badge_motion_tests {
    use super::badge_pop_scale;

    #[test]
    fn pop_starts_small_overshoots_a_little_and_settles() {
        assert!((badge_pop_scale(0.0) - 0.6).abs() < 1e-6);
        assert!((badge_pop_scale(1.0) - 1.0).abs() < 1e-6);
        let peak = (0..=100)
            .map(|n| badge_pop_scale(n as f32 / 100.0))
            .fold(0.0, f32::max);
        assert!(peak > 1.0 && peak <= 1.08, "peak {peak}");
    }
}
