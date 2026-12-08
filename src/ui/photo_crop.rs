//! The round cropper a picture goes through before it becomes our profile
//! photo or a group's photo: the picture behind a circle, dragged to move
//! and zoomed with the slider, a scroll or a pinch. Only what is in the
//! circle's square is kept, at 640 pixels square.

use egui::{Align, CornerRadius, Frame, Layout, Margin, Rect, Sense, Stroke, Vec2, vec2};

use super::widgets;
use crate::app::App;
use crate::model::Action;
use crate::photo_crop::{PhotoCrop, PhotoFor};
use crate::theme::{self, Icon};

/// The square the picture is shown in, at most, in points.
const CANVAS: f32 = 300.0;
/// Between the circle and the canvas' edge, where the rest of the picture
/// shows dimmed.
const GAP: f32 = 22.0;
/// How much one press of the zoom buttons zooms.
const ZOOM_STEP: f32 = 1.25;
/// How far a scroll of this many points zooms by a factor of e.
const SCROLL_PER_E: f32 = 240.0;

fn modal_id() -> egui::Id {
    egui::Id::new("photo-crop")
}

/// Where the picture was last drawn, for tests that drag it.
#[cfg(any(test, feature = "demo"))]
pub(crate) fn canvas_note_id() -> egui::Id {
    egui::Id::new("photo-crop-canvas")
}

/// Draws the cropper while a picture is waiting for it.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(mut crop) = app.photo_crop.clone() else {
        return;
    };
    let palette = app.palette;
    let locale = app.locale;
    let gettext = |text: &'static str| crate::i18n::gettext(locale, text).into_owned();
    let mut keep =
        ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    let mut cancel = false;
    let frame = Frame::new()
        .fill(palette.menu_glass())
        .stroke(Stroke::new(1.0, palette.outline))
        .corner_radius(CornerRadius::same(theme::RADIUS_DIALOG))
        .inner_margin(Margin::same(22))
        .shadow(palette.modal_shadow());
    let window = ctx.content_rect().size();
    let canvas = CANVAS.min(window.x - 92.0).min(window.y - 260.0).max(120.0);
    let response = egui::Modal::new(modal_id())
        .frame(frame)
        .backdrop_color(palette.shadow)
        .show(ctx, |ui| {
            ui.set_width(canvas);
            ui.spacing_mut().item_spacing.y = 10.0;
            let heading = match crop.target {
                PhotoFor::Profile => gettext("Crop profile photo"),
                PhotoFor::Group(_) | PhotoFor::NewGroup => gettext("Crop group photo"),
            };
            ui.horizontal(|ui| {
                theme::text(ui, heading, theme::bold(theme::TEXT_TITLE), palette.text);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close = gettext("Close");
                    if theme::icon_button(
                        ui,
                        Icon::X,
                        16.0,
                        palette.secondary,
                        palette.text,
                        &close,
                    )
                    .clicked()
                    {
                        cancel = true;
                    }
                });
            });
            picture(ui, &mut crop, canvas);
            zoom_row(ui, app, &mut crop, canvas);
            if crop.soft() {
                theme::paragraph(
                    ui,
                    gettext("This part of the picture is small, so the photo may look soft."),
                    theme::regular(theme::TEXT_CONTROL),
                    palette.secondary,
                );
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::pill_button(ui, &palette, &gettext("Done"), true).clicked() {
                        keep = true;
                    }
                    if theme::pill_button(ui, &palette, &gettext("Cancel"), false).clicked() {
                        cancel = true;
                    }
                });
            });
        });
    if response.should_close() {
        cancel = true;
    }
    if cancel {
        app.actions.push(Action::CancelPhotoCrop);
    } else {
        app.photo_crop = Some(crop);
        if keep {
            app.actions.push(Action::KeepPhotoCrop);
        }
    }
}

/// The picture behind its circle. A drag moves it; a scroll or a pinch over
/// it zooms.
fn picture(ui: &mut egui::Ui, crop: &mut PhotoCrop, canvas: f32) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(canvas), Sense::drag());
    #[cfg(any(test, feature = "demo"))]
    ui.ctx()
        .data_mut(|data| data.insert_temp(canvas_note_id(), rect));
    let circle = rect.shrink(GAP);
    let radius = circle.width() / 2.0;
    let scale = |crop: &PhotoCrop| circle.width() / crop.side();
    if response.dragged() {
        let moved = response.drag_delta() / scale(crop);
        crop.pan([-moved.x, -moved.y]);
    }
    if response.hovered() {
        let (pinch, scroll) = ui.input(|input| (input.zoom_delta(), input.smooth_scroll_delta.y));
        if (pinch - 1.0).abs() > f32::EPSILON {
            crop.set_zoom(crop.zoom * pinch);
        } else if scroll.abs() > f32::EPSILON {
            crop.set_zoom(crop.zoom * (scroll / SCROLL_PER_E).exp());
        }
    }
    let cursor = if response.dragged() {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::Grab
    };
    response.on_hover_cursor(cursor);
    if !ui.is_rect_visible(rect) {
        return;
    }
    let scale = scale(crop);
    let shown = Rect::from_min_size(
        circle.center() - vec2(crop.centre[0], crop.centre[1]) * scale,
        vec2(crop.width as f32, crop.height as f32) * scale,
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, egui::Color32::from_gray(18));
    let image = widgets::file_image(ui, &crop.path);
    if let Ok(egui::load::TexturePoll::Ready { texture }) =
        image.load_for_size(ui.ctx(), shown.size())
    {
        painter.image(
            texture.id,
            shown,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
    dim_outside(&painter, rect, circle.center(), radius);
    painter.circle_stroke(
        circle.center(),
        radius,
        Stroke::new(1.5, egui::Color32::from_white_alpha(230)),
    );
}

/// Dims everything in `rect` outside the circle: four bands around its
/// square, and in each corner of the square a fan from the corner to the arc.
fn dim_outside(painter: &egui::Painter, rect: Rect, centre: egui::Pos2, radius: f32) {
    const ARC_STEPS: u32 = 24;
    let shade = egui::Color32::from_black_alpha(160);
    let square = Rect::from_center_size(centre, Vec2::splat(radius * 2.0));
    for band in [
        Rect::from_min_max(rect.min, egui::pos2(rect.max.x, square.min.y)),
        Rect::from_min_max(egui::pos2(rect.min.x, square.max.y), rect.max),
        Rect::from_min_max(
            egui::pos2(rect.min.x, square.min.y),
            egui::pos2(square.min.x, square.max.y),
        ),
        Rect::from_min_max(
            egui::pos2(square.max.x, square.min.y),
            egui::pos2(rect.max.x, square.max.y),
        ),
    ] {
        painter.rect_filled(band, 0.0, shade);
    }
    let mut mesh = egui::Mesh::default();
    let quarter = std::f32::consts::FRAC_PI_2;
    for (turn, corner) in [
        square.right_bottom(),
        square.left_bottom(),
        square.left_top(),
        square.right_top(),
    ]
    .into_iter()
    .enumerate()
    {
        let first = mesh.vertices.len() as u32;
        mesh.colored_vertex(corner, shade);
        for step in 0..=ARC_STEPS {
            let angle = quarter * (turn as f32 + step as f32 / ARC_STEPS as f32);
            mesh.colored_vertex(centre + vec2(angle.cos(), angle.sin()) * radius, shade);
        }
        for step in 0..ARC_STEPS {
            mesh.add_triangle(first, first + 1 + step, first + 2 + step);
        }
    }
    painter.add(mesh);
}

/// Zoom out, the zoom slider, zoom in. A picture too small to zoom shows
/// none of them.
fn zoom_row(ui: &mut egui::Ui, app: &App, crop: &mut PhotoCrop, width: f32) {
    let most = crop.most_zoom();
    if most <= 1.0 + 1e-3 {
        return;
    }
    let palette = app.palette;
    let label = |text: &'static str| crate::i18n::gettext(app.locale, text);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if theme::icon_button(
            ui,
            Icon::Minus,
            16.0,
            palette.secondary,
            palette.text,
            &label("Zoom out"),
        )
        .clicked()
        {
            crop.set_zoom(crop.zoom / ZOOM_STEP);
        }
        let mut zoom = crop.zoom;
        let slider = width - 2.0 * (16.0 + theme::ICON_BUTTON_PAD) - 12.0 - 4.0;
        if widgets::glass_slider(ui, &palette, &mut zoom, 1.0..=most, slider).changed() {
            crop.set_zoom(zoom);
        }
        if theme::icon_button(
            ui,
            Icon::Plus,
            16.0,
            palette.secondary,
            palette.text,
            &label("Zoom in"),
        )
        .clicked()
        {
            crop.set_zoom(crop.zoom * ZOOM_STEP);
        }
    });
}
