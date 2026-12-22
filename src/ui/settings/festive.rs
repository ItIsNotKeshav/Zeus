//! The Christmas and New Year card at the top of Settings, in season: a small
//! composer in the snow over the switch.

use egui::{CornerRadius, Margin, Rect, Sense, Stroke, StrokeKind, vec2};

use super::{CARD_PAD_TOP, CARD_PAD_X, ROW_TAIL, card_fill, toggle};
use crate::app::App;
use crate::i18n::gettext;
use crate::theme;

/// How tall the picture is: a snowman and some sky.
const PICTURE: f32 = 132.0;
/// The composer in it.
const FIELD: f32 = 36.0;

pub(super) fn card(ui: &mut egui::Ui, app: &mut App) {
    let palette = app.palette;
    let locale = app.locale;
    egui::Frame::new()
        .fill(card_fill(&palette))
        .corner_radius(CornerRadius::same(theme::RADIUS_CARD))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), PICTURE), Sense::hover());
            if ui.is_rect_visible(rect) {
                picture(ui, app, rect);
            }
            egui::Frame::new()
                .inner_margin(Margin {
                    left: CARD_PAD_X,
                    right: CARD_PAD_X,
                    top: CARD_PAD_TOP,
                    bottom: CARD_PAD_TOP - ROW_TAIL,
                })
                .show(ui, |ui| {
                    toggle(
                        ui,
                        app,
                        &gettext(locale, "Christmas and New Year"),
                        &gettext(
                            locale,
                            "Snow settles on the message field. Drag it to roll a snowball, and stack three for a snowman.",
                        ),
                        |settings| &mut settings.festive,
                    );
                });
        });
}

/// The chat's own wallpaper colour with a bare composer, which the snow comes
/// down on as the look is switched on.
fn picture(ui: &mut egui::Ui, app: &App, rect: Rect) {
    let palette = app.palette;
    let radius = theme::RADIUS_CARD;
    let corners = CornerRadius {
        nw: radius,
        ne: radius,
        sw: 0,
        se: 0,
    };
    let lit = theme::animate(
        ui.ctx(),
        egui::Id::new("festive-card-lit"),
        app.settings.festive,
        theme::MOTION_SCREEN,
    );
    let look = app.wallpaper();
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, corners, look.color);
    if look.doodles && look.image.is_none() {
        crate::wallpaper::paint_doodles(ui, rect, corners, &look, look.style);
    }
    let field = Rect::from_min_size(
        rect.left_bottom() + vec2(theme::SPACE_XL, -FIELD - theme::SPACE_M),
        vec2(rect.width() - theme::SPACE_XL * 2.0, FIELD),
    );
    painter.rect(
        field,
        FIELD / 2.0,
        palette.surface.to_opaque(),
        Stroke::new(theme::OUTLINE_STROKE, palette.text.gamma_multiply(0.16)),
        StrokeKind::Inside,
    );
    painter.text(
        field.left_center() + vec2(theme::SPACE_L, 0.0),
        egui::Align2::LEFT_CENTER,
        gettext(app.locale, "Type a message"),
        theme::regular(theme::TEXT_CONTROL),
        palette.dim,
    );
    crate::ui::snow::paint_sample(ui, field, rect, palette.dark, lit);
}
