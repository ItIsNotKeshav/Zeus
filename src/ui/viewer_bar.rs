//! The header the viewers share, laid out as Photos on the Mac lays out its
//! own: a round button back at the left, then the zoom capsule (zoom out, the
//! level, which switches between fitting and another size, and zoom in), the
//! title over a byline in the middle, and at the right capsules of tools. In a
//! narrow window the tools take a row of their own under the title, and the
//! zoom moves to the right of the first row.
//!
//! The media viewer, the PDF viewer and the Markdown reader draw it, so a
//! picture and a document are handled with the same controls.

use egui::{Align, Color32, Layout, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use crate::model::Action;
use crate::theme::{self, Icon, Palette};

/// Height of the header's first row.
pub(crate) const HEADER: f32 = 56.0;
/// Under this width the header's tools stand in a row of their own, this
/// tall, under the title.
pub(crate) const ONE_ROW: f32 = 700.0;
pub(crate) const TOOLS_ROW: f32 = 48.0;
/// Height of the header in a tab of a document window: always one row, since
/// the tab above it holds the name and closes the document.
pub(crate) const TAB_HEADER: f32 = 48.0;
/// Room between the window's edges and the header's first and last button.
pub(crate) const EDGE: f32 = 14.0;
/// Height of the header's round button and of its capsules.
pub(crate) const CAPSULE: f32 = 36.0;
const CAPSULE_PAD: f32 = 4.0;
/// A button inside a capsule, its icon, and the gap to the next.
const TOOL_ICON: f32 = 18.0;
const TOOL: f32 = TOOL_ICON + theme::ICON_BUTTON_PAD;
const TOOL_GAP: f32 = 2.0;
/// Width of the zoom level, which holds "400%".
const LEVEL: f32 = 52.0;
/// The least the title is centred in the window with; under it, it takes what
/// the controls leave.
const TITLE_ROOM: f32 = 220.0;

/// A zoom asked for from the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ZoomKey {
    In,
    Out,
    /// Back to fitting the view, or the usual size.
    Reset,
}

/// The zoom a key asks for, as the media viewer takes them: Ctrl or Cmd with
/// +, - and 0, and the same keys alone while nothing typed takes them.
pub(crate) fn zoom_key(
    key: egui::Key,
    modifiers: egui::Modifiers,
    typing: bool,
) -> Option<ZoomKey> {
    use egui::Key;
    let command = modifiers.command || modifiers.ctrl;
    // Many layouts need Shift to type +, so it may come with Shift alone.
    let plain = !modifiers.any() || (key == Key::Plus && modifiers == egui::Modifiers::SHIFT);
    if !command && (typing || !plain) {
        return None;
    }
    match key {
        Key::Plus | Key::Equals => Some(ZoomKey::In),
        Key::Minus => Some(ZoomKey::Out),
        Key::Num0 => Some(ZoomKey::Reset),
        _ => None,
    }
}

/// The zooms the keys pressed this frame ask for.
pub(crate) fn zoom_keys(input: &egui::InputState, typing: bool) -> Vec<ZoomKey> {
    input
        .events
        .iter()
        .filter_map(|event| match event {
            egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } => zoom_key(*key, *modifiers, typing),
            _ => None,
        })
        .collect()
}

/// The PDF viewer's action for a zoom key.
pub(crate) fn pdf_zoom(zoom: ZoomKey) -> Action {
    Action::ZoomPdf(match zoom {
        ZoomKey::In => crate::pdf::ZOOM_STEP,
        ZoomKey::Out => 1.0 / crate::pdf::ZOOM_STEP,
        ZoomKey::Reset => 0.0,
    })
}

/// The Markdown reader's action for a zoom key.
pub(crate) fn markdown_zoom(zoom: ZoomKey) -> Action {
    Action::ZoomMarkdown(match zoom {
        ZoomKey::In => crate::markdown::ZOOM_STEP,
        ZoomKey::Out => 1.0 / crate::markdown::ZOOM_STEP,
        ZoomKey::Reset => 0.0,
    })
}

/// How tall the header is across `width`: one row, or two in a narrow window.
pub(crate) fn height(width: f32) -> f32 {
    if width < ONE_ROW {
        HEADER + TOOLS_ROW
    } else {
        HEADER
    }
}

/// One button of the header's capsules. A `busy` one shows that it is at
/// work instead; an `active` one is lit, as a switch that is on.
pub(crate) struct Tool {
    pub icon: Icon,
    pub hint: String,
    pub busy: bool,
    pub active: bool,
    pub actions: Vec<Action>,
}

impl Tool {
    /// A plain tool that pushes `actions` when clicked.
    pub fn new(icon: Icon, hint: impl Into<String>, actions: Vec<Action>) -> Self {
        Self {
            icon,
            hint: hint.into(),
            busy: false,
            active: false,
            actions,
        }
    }
}

/// The zoom capsule: what its level reads and does, and what its two steps
/// push. A level with no `toggle` is shown but does nothing.
pub(crate) struct Zoom {
    pub label: String,
    pub hint: String,
    pub toggle: Option<Action>,
    pub zoom_out: Action,
    pub zoom_in: Action,
}

/// The round button at the left that leaves the viewer.
pub(crate) struct Back {
    pub icon: Icon,
    pub hint: String,
    pub actions: Vec<Action>,
}

/// What a header holds.
pub(crate) struct Bar {
    /// Room before the round button, past the window's own buttons.
    pub inset: f32,
    /// Left out in a tab, whose own X closes it.
    pub back: Option<Back>,
    pub zoom: Option<Zoom>,
    /// Capsules of tools, left to right; empty ones are left out.
    pub groups: Vec<Vec<Tool>>,
    /// Empty in a tab, which carries the name itself.
    pub title: String,
    pub byline: Option<String>,
    /// What the header is drawn on, which the scrolling title fades into.
    pub field: Color32,
}

/// How wide a capsule of `count` tools is.
pub(crate) fn capsule_width(count: usize) -> f32 {
    count as f32 * TOOL + count.saturating_sub(1) as f32 * TOOL_GAP + 2.0 * CAPSULE_PAD
}

/// How wide the zoom capsule is.
pub(crate) fn zoom_width() -> f32 {
    2.0 * (TOOL + TOOL_GAP) + LEVEL + 2.0 * CAPSULE_PAD
}

/// The fill of the header's round buttons and capsules: a shade off the
/// viewer's own field, whatever the theme.
pub(crate) fn capsule_fill(palette: &Palette) -> Color32 {
    theme::blend(palette.overlay, palette.text, 0.07)
}

/// Draws a capsule in `rect` and gives the row inside it.
fn capsule(ui: &mut egui::Ui, palette: &Palette, rect: Rect) -> egui::Ui {
    ui.painter()
        .rect_filled(rect, CAPSULE / 2.0, capsule_fill(palette));
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(CAPSULE_PAD, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = TOOL_GAP;
    row
}

/// A capsule of `tools` in `rect`.
fn tool_capsule(
    ui: &mut egui::Ui,
    palette: &Palette,
    rect: Rect,
    tools: Vec<Tool>,
    actions: &mut Vec<Action>,
) {
    let mut row = capsule(ui, palette, rect);
    for tool in tools {
        if tool.busy {
            let (rect, _) = row.allocate_exact_size(Vec2::splat(TOOL), Sense::hover());
            theme::paint_spinner(&row, rect, TOOL_ICON, palette.secondary);
        } else if theme::icon_button(
            &mut row,
            tool.icon,
            TOOL_ICON,
            if tool.active {
                palette.accent
            } else {
                palette.secondary
            },
            palette.text,
            &tool.hint,
        )
        .clicked()
        {
            actions.extend(tool.actions);
        }
    }
}

/// Zoom out, how far the view is zoomed, and zoom in.
fn zoom_capsule(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: crate::i18n::Locale,
    rect: Rect,
    zoom: Zoom,
    actions: &mut Vec<Action>,
) {
    let gettext = |text| crate::i18n::gettext(locale, text);
    let mut row = capsule(ui, palette, rect);
    let step = |row: &mut egui::Ui, icon, hint: &str| {
        theme::icon_button(row, icon, TOOL_ICON, palette.secondary, palette.text, hint).clicked()
    };
    if step(&mut row, Icon::Minus, &gettext("Zoom out")) {
        actions.push(zoom.zoom_out);
    }
    // One control shows the scale and switches between fitting the view and
    // another size.
    let sense = if zoom.toggle.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (level, response) = row.allocate_exact_size(vec2(LEVEL, TOOL), sense);
    theme::reveal_focus(&response);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, row.is_enabled(), &zoom.label)
    });
    let lit = zoom.toggle.is_some() && (response.hovered() || response.has_focus());
    let color = if lit { palette.text } else { palette.secondary };
    row.painter().text(
        level.center(),
        egui::Align2::CENTER_CENTER,
        &zoom.label,
        theme::medium(13.0),
        color,
    );
    if let Some(toggle) = zoom.toggle {
        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(zoom.hint)
            .clicked()
        {
            actions.push(toggle);
        }
    } else {
        response.on_hover_text(zoom.hint);
    }
    if step(&mut row, Icon::Plus, &gettext("Zoom in")) {
        actions.push(zoom.zoom_in);
    }
}

/// Where the title stands between the controls at the left, which end at
/// `left`, and those at the right, which begin at `right`: in the middle of
/// the window while it has room there, else in the middle of what is free.
pub(crate) fn title_span(window: egui::Rangef, left: f32, right: f32) -> egui::Rangef {
    let left = left + theme::SPACE_L;
    let right = (right - theme::SPACE_L).max(left + 1.0);
    let middle = window.center();
    let half = (middle - left).min(right - middle);
    if 2.0 * half >= TITLE_ROOM {
        egui::Rangef::new(middle - half, middle + half)
    } else {
        egui::Rangef::new(left, right)
    }
}

/// Draws `bar` across `ui`'s rect, which is [`height`] tall for its width.
pub(crate) fn show(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: crate::i18n::Locale,
    bar: Bar,
    actions: &mut Vec<Action>,
) {
    let area = ui.max_rect();
    let row = Rect::from_min_size(area.min, vec2(area.width(), HEADER.min(area.height())));
    let two_rows = area.height() > HEADER;
    let place = |left: f32, width: f32, y: f32| {
        Rect::from_min_size(pos2(left, y - CAPSULE / 2.0), vec2(width, CAPSULE))
    };
    let mut left = row.left() + bar.inset;
    if let Some(back) = bar.back {
        let rect = place(left, CAPSULE, row.center().y);
        let mut corner = ui.new_child(UiBuilder::new().max_rect(rect));
        if theme::circle_button(
            &mut corner,
            back.icon,
            CAPSULE,
            capsule_fill(palette),
            palette.surface_hover,
            palette.text,
            &back.hint,
        )
        .clicked()
        {
            actions.extend(back.actions);
        }
        left = rect.right() + theme::SPACE_S;
    }
    let mut right = row.right() - EDGE;

    if let Some(zoom) = bar.zoom {
        let width = zoom_width();
        let rect = if two_rows {
            right -= width;
            place(right, width, row.center().y)
        } else {
            left += width;
            place(left - width, width, row.center().y)
        };
        zoom_capsule(ui, palette, locale, rect, zoom, actions);
    }

    let mut groups = bar.groups;
    groups.retain(|tools| !tools.is_empty());
    let width = groups
        .iter()
        .map(|tools| capsule_width(tools.len()))
        .sum::<f32>()
        + groups.len().saturating_sub(1) as f32 * theme::SPACE_S;
    let (mut x, y) = if two_rows {
        (
            area.center().x - width / 2.0,
            row.bottom() + (area.bottom() - row.bottom()) / 2.0,
        )
    } else {
        right -= width;
        (right, row.center().y)
    };
    for tools in groups {
        let width = capsule_width(tools.len());
        tool_capsule(ui, palette, place(x, width, y), tools, actions);
        x += width + theme::SPACE_S;
    }

    let span = title_span(area.x_range(), left, right);
    // A narrow tab leaves its page or line count out rather than scroll it.
    if bar.title.is_empty()
        && bar.byline.as_ref().is_none_or(|line| {
            let line = crate::ui::widgets::line(
                ui,
                line,
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
                f32::INFINITY,
                1,
            );
            line.size().x > span.span()
        })
    {
        return;
    }
    let line = |size| ui.fonts_mut(|fonts| fonts.row_height(&theme::regular(size)));
    let height = if bar.title.is_empty() {
        0.0
    } else {
        line(theme::TEXT_BODY)
    } + bar
        .byline
        .as_ref()
        .map_or(0.0, |_| line(theme::TEXT_CAPTION));
    let middle = egui::Rangef::new(row.center().y - height / 2.0, row.center().y + height / 2.0);
    let mut words = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_x_y_ranges(span, middle))
            .layout(Layout::top_down(Align::Center)),
    );
    words.spacing_mut().item_spacing.y = 0.0;
    let lines = [
        (!bar.title.is_empty())
            .then(|| (&bar.title, theme::semibold(theme::TEXT_BODY), palette.text)),
        bar.byline
            .as_ref()
            .map(|line| (line, theme::regular(theme::TEXT_CAPTION), palette.secondary)),
    ];
    for (text, font, color) in lines.into_iter().flatten() {
        crate::ui::widgets::scrolling_text(&mut words, text, font, color, bar.field);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The title stands in the middle of the window while the controls leave
    /// it room there, and keeps clear of them always. A narrow window's tools,
    /// all of them, fit across their own row.
    #[test]
    fn the_title_keeps_clear_of_the_controls() {
        let wide = title_span(egui::Rangef::new(0.0, 1400.0), 180.0, 1110.0);
        assert_eq!(wide.center(), 700.0);
        assert!(wide.max < 1110.0 && wide.min > 180.0);
        let tight = title_span(egui::Rangef::new(0.0, 720.0), 180.0, 430.0);
        assert!(tight.min > 180.0 && tight.max < 430.0);
        assert!(tight.span() > 200.0, "what is free is the title's");
        assert!(title_span(egui::Rangef::new(0.0, 100.0), 60.0, 50.0).span() > 0.0);
        let tools = capsule_width(5) + theme::SPACE_S + capsule_width(3);
        assert!(tools <= 360.0 - 2.0 * EDGE, "{tools}");
    }

    /// Ctrl or Cmd zooms whatever has the keyboard; the keys alone zoom only
    /// while nothing typed takes them, and never with Alt, or with Shift except
    /// on the + that many layouts type with it.
    #[test]
    fn zoom_keys_match_the_media_viewers() {
        use egui::{Key, Modifiers};
        assert_eq!(
            zoom_key(Key::Plus, Modifiers::COMMAND, true),
            Some(ZoomKey::In)
        );
        assert_eq!(
            zoom_key(Key::Minus, Modifiers::CTRL, false),
            Some(ZoomKey::Out)
        );
        assert_eq!(
            zoom_key(Key::Num0, Modifiers::COMMAND, false),
            Some(ZoomKey::Reset)
        );
        assert_eq!(
            zoom_key(Key::Equals, Modifiers::NONE, false),
            Some(ZoomKey::In)
        );
        assert_eq!(
            zoom_key(Key::Num0, Modifiers::NONE, false),
            Some(ZoomKey::Reset)
        );
        assert_eq!(
            zoom_key(Key::Plus, Modifiers::SHIFT, false),
            Some(ZoomKey::In)
        );
        assert_eq!(zoom_key(Key::Minus, Modifiers::SHIFT, false), None);
        assert_eq!(zoom_key(Key::Minus, Modifiers::NONE, true), None);
        assert_eq!(zoom_key(Key::Minus, Modifiers::ALT, false), None);
        assert_eq!(zoom_key(Key::A, Modifiers::COMMAND, false), None);
        assert_eq!(pdf_zoom(ZoomKey::Reset), Action::ZoomPdf(0.0));
        assert_eq!(
            markdown_zoom(ZoomKey::In),
            Action::ZoomMarkdown(crate::markdown::ZOOM_STEP)
        );
    }

    /// A document's header fits its controls on one row in a window that
    /// keeps them there, and on two in the narrowest a document window gets.
    #[test]
    fn a_documents_controls_fit_its_rows() {
        // Back, zoom, and two capsules of tools at the right.
        let one_row = EDGE
            + CAPSULE
            + theme::SPACE_S
            + zoom_width()
            + TITLE_ROOM
            + capsule_width(2)
            + theme::SPACE_S
            + capsule_width(3)
            + EDGE;
        assert!(one_row <= ONE_ROW, "{one_row}");
        assert_eq!(height(ONE_ROW), HEADER);
        assert_eq!(height(ONE_ROW - 1.0), HEADER + TOOLS_ROW);
        // The second row holds the tools across a 380 point window.
        let tools = capsule_width(2) + theme::SPACE_S + capsule_width(3);
        assert!(tools <= 380.0 - 2.0 * EDGE, "{tools}");
        // A tab's one row holds a Markdown file's five tools and the zoom in
        // the narrowest pane of a split.
        let tab = 2.0 * EDGE
            + zoom_width()
            + theme::SPACE_S
            + capsule_width(3)
            + theme::SPACE_S
            + capsule_width(2);
        assert!(tab <= crate::app::documents::MIN_PANE.x, "{tab}");
        // The first row, back and zoom at the edges, leaves the title room.
        assert!(EDGE + CAPSULE + zoom_width() + EDGE + 2.0 * theme::SPACE_L < 380.0);
    }
}
