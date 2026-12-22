//! The Markdown reader: a card that flies out of the document's message, as
//! the PDF viewer's does, with the document rendered (headings, lists, task
//! lists, tables, quotes and GitHub's alerts, code with its colours, links,
//! pictures, footnotes) under a frosted toolbar. The toolbar switches to the
//! source, with line numbers and its own colours, copies it, saves it, opens
//! it in its default app, or pops the reader out into a window of its own.
//!
//! Text is laid out once per width: each top-level block remembers where it
//! starts, so a long document draws only the blocks on screen.

use std::path::Path;
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Color32, CornerRadius, FontId, Galley, Layout, Rect, Sense, Stroke, UiBuilder, Vec2,
    pos2, vec2,
};

use crate::app::App;
use crate::markdown::search;
use crate::markdown::{Alert, Align as Column, Block, Image, Inline, Reader, Style, Target, Token};
use crate::model::Action;
use crate::theme::{self, Icon, Palette};

use super::pdf::Place;
use super::viewer_bar::{self, Bar, Tool, Zoom};

/// The reading column's widest, as a book's measure.
const COLUMN: f32 = 760.0;
/// Body text, and the room between blocks.
const BODY: f32 = 15.0;
const GAP: f32 = 14.0;
/// Code and the source view.
const CODE: f32 = 13.0;
const SOURCE_ROW: f32 = 20.0;
/// Points one arrow key scrolls.
const LINE: f32 = 64.0;
/// Room drawn beyond the screen's edges before a block is skipped.
const AHEAD: f32 = 600.0;

fn view_id(reader: &Reader) -> egui::Id {
    egui::Id::new((
        "md-view",
        reader.path.as_path(),
        reader.message.as_str(),
        reader.window,
    ))
}

fn layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Foreground, egui::Id::new("md-reader"))
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let now = ctx.input(|input| input.time);
    let palette = app.palette;
    let locale = app.locale;
    if let Some((closed, retired)) = app.markdown_retired.as_mut() {
        let mut ignored = Vec::new();
        let landed = peek(ctx, retired, &palette, locale, false, now, &mut ignored);
        if landed || now - *closed > 1.0 {
            app.markdown_retired = None;
        }
    }
    let Some(mut reader) = app.markdown_viewer.take() else {
        return;
    };
    let mut actions = Vec::new();
    peek(ctx, &mut reader, &palette, locale, true, now, &mut actions);
    app.markdown_viewer = Some(reader);
    app.actions.extend(actions);
}

fn peek(
    ctx: &egui::Context,
    reader: &mut Reader,
    palette: &Palette,
    locale: crate::i18n::Locale,
    open: bool,
    now: f64,
    actions: &mut Vec<Action>,
) -> bool {
    let fresh = open && std::mem::take(&mut reader.fresh);
    let flight = super::pdf::Flight {
        layer: layer(),
        spring: egui::Id::new("md-peek"),
        source: super::pdf::source_rect(ctx, &reader.chat, &reader.message),
    };
    let landing = super::pdf::fly(ctx, flight, fresh, palette, open, |ui, card, radius| {
        contents(
            ui,
            reader,
            palette,
            locale,
            card,
            radius,
            Place::Card,
            now,
            actions,
        );
    });
    if open && landing.escape {
        actions.push(if reader.search.open {
            Action::CloseMarkdownSearch
        } else {
            Action::CloseMarkdown
        });
    }
    if open && landing.backdrop {
        actions.push(Action::CloseMarkdown);
    }
    landing.landed
}

/// Draws `reader` filling `rect` of a document window.
#[allow(clippy::too_many_arguments)]
pub(crate) fn window(
    ui: &mut egui::Ui,
    reader: &mut Reader,
    rect: Rect,
    radius: f32,
    focused: bool,
    palette: &Palette,
    locale: crate::i18n::Locale,
    now: f64,
    actions: &mut Vec<Action>,
) {
    // Named by the tab, so its scroll follows it to another pane or window.
    let id = view_id(reader).with("tab");
    let mut inner = ui.new_child(UiBuilder::new().max_rect(rect).id(id));
    contents(
        &mut inner,
        reader,
        palette,
        locale,
        rect,
        radius,
        Place::Tab { focused },
        now,
        actions,
    );
}

#[allow(clippy::too_many_arguments)]
fn contents(
    ui: &mut egui::Ui,
    reader: &mut Reader,
    palette: &Palette,
    locale: crate::i18n::Locale,
    card: Rect,
    radius: f32,
    place: Place,
    now: f64,
    actions: &mut Vec<Action>,
) {
    reader.take_read();
    if reader.show_source && reader.search.open {
        reader.close_search();
    }
    reader.start_index(ui.ctx());
    let id = view_id(reader);
    // Switching between the text and its source dips through nothing: the
    // one leaving fades out, the one arriving fades in.
    let mode = theme::animate(
        ui.ctx(),
        id.with("mode"),
        reader.show_source,
        theme::MOTION_PANEL,
    );
    let source = mode >= 0.5;
    // The wheel with Ctrl or Cmd, and a trackpad pinch, zoom the text as they
    // zoom a PDF; a plain wheel or two fingers still scroll.
    if ui.is_enabled()
        && let Some((factor, _)) = super::pdf::zoom_input(ui, card, crate::markdown::ZOOM_STEP)
    {
        reader.zoom_by(factor);
    }
    let fade = theme::ease_out((mode * 2.0 - 1.0).abs());
    let mut body = ui.new_child(UiBuilder::new().max_rect(card));
    body.set_opacity(fade);
    if source {
        source_view(&mut body, reader, palette, card, place, id);
    } else {
        reader_view(
            &mut body, reader, palette, locale, card, place, now, id, actions,
        );
    }
    header(ui, reader, palette, locale, card, radius, place, actions);
    search_card(ui, reader, palette, locale, card, place, id);
}

/// The search card under the header, as the PDF viewer's: sliding and
/// fading in as it opens and out as it closes.
fn search_card(
    ui: &mut egui::Ui,
    reader: &mut Reader,
    palette: &Palette,
    locale: crate::i18n::Locale,
    window: Rect,
    place: Place,
    id: egui::Id,
) {
    let open = theme::animate(
        ui.ctx(),
        id.with("search-open"),
        reader.search.open,
        theme::MOTION_PANEL,
    );
    // Drawn from the frame it opens, unseen, so its field takes what is
    // typed straight after Ctrl+F.
    if open <= 0.0 && !reader.search.open {
        return;
    }
    let gettext = |text| crate::i18n::gettext(locale, text).into_owned();
    let count = reader.search.hits.len();
    let status = if !reader.search.open || search::query(&reader.search.query).is_empty() {
        String::new()
    } else if !reader.search_ready() {
        gettext("Searching…")
    } else if count > 0 {
        let total = if reader.search.more {
            format!("{}+", grouped(count))
        } else {
            grouped(count)
        };
        gettext("{current} of {count}")
            .replace("{current}", &grouped(reader.search.current + 1))
            .replace("{count}", &total)
    } else {
        gettext("No matches")
    };
    let card = super::pdf::SearchCard {
        id: id.with("search-field"),
        open: reader.search.open,
        query: &mut reader.search.query,
        focus: std::mem::take(&mut reader.search.focus),
        status,
    };
    match super::pdf::search_card_ui(ui, palette, locale, window, place, open, card) {
        Some(super::pdf::SearchStep::Close) => reader.close_search(),
        Some(super::pdf::SearchStep::Next) => reader.step_hit(false),
        Some(super::pdf::SearchStep::Previous) => reader.step_hit(true),
        None => {}
    }
}

/// The frosted bar across the top, with the media viewer's controls: the way
/// back at the left, then the text's zoom, the name over its size in the
/// middle, and at the right the switch to the source and Copy, then Save as,
/// Open in default app and (on the card) Pop out.
#[allow(clippy::too_many_arguments)]
fn header(
    ui: &mut egui::Ui,
    reader: &mut Reader,
    palette: &Palette,
    locale: crate::i18n::Locale,
    window: Rect,
    radius: f32,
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
    let text = match reader.office.as_ref() {
        // An Office file has no source to show; its text copies whole, a
        // workbook's grid does not.
        Some(_) if reader.source.is_empty() => Vec::new(),
        Some(_) => vec![Tool::new(
            Icon::Copy,
            gettext("Copy text"),
            vec![Action::CopyText(reader.source.clone())],
        )],
        None => vec![
            Tool {
                icon: Icon::FileText,
                hint: gettext(if reader.show_source {
                    "Show the document (Ctrl+U)"
                } else {
                    "Show the source (Ctrl+U)"
                }),
                busy: false,
                active: reader.show_source,
                actions: vec![Action::ToggleMarkdownSource],
            },
            Tool::new(
                Icon::Copy,
                gettext("Copy Markdown"),
                vec![Action::CopyText(reader.source.clone())],
            ),
        ],
    };
    let mut open = Vec::new();
    if place.on_card() {
        open.push(Action::CloseMarkdown);
    }
    open.push(Action::OpenFile(reader.path.clone()));
    let mut file = vec![
        Tool::new(
            Icon::Download,
            gettext("Save as…"),
            vec![Action::SaveAttachmentAs {
                path: reader.path.clone(),
                name: reader.title.clone(),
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
    let byline = match reader.office.as_ref() {
        Some(office) => office_byline(office, locale),
        None => {
            let lines = reader.line_count();
            if lines == 1 {
                gettext("Markdown · 1 line")
            } else {
                gettext("Markdown · {count} lines").replace("{count}", &lines.to_string())
            }
        }
    };
    let reading = reader
        .office
        .as_ref()
        .is_some_and(|office| office.reading.is_some());
    let searching = reader.search.open;
    let mut groups = Vec::new();
    if !reading && !reader.show_source && !reader.document.blocks.is_empty() {
        groups.push(vec![Tool {
            icon: Icon::Search,
            hint: gettext("Find in document (Ctrl+F)"),
            busy: false,
            active: searching,
            actions: vec![if searching {
                Action::CloseMarkdownSearch
            } else {
                Action::FindInMarkdown
            }],
        }]);
    }
    if !text.is_empty() {
        groups.push(text);
    }
    groups.push(file);
    let bar = Bar {
        inset: viewer_bar::EDGE,
        back: place
            .on_card()
            .then(|| super::pdf::back(locale, Action::CloseMarkdown)),
        zoom: Some(zoom_control(reader.zoom, locale)),
        groups,
        title: if place.on_card() {
            reader.title.clone()
        } else {
            String::new()
        },
        byline: Some(byline),
        field: palette.overlay,
    };
    let mut row = ui.new_child(UiBuilder::new().max_rect(rect));
    viewer_bar::show(&mut row, palette, locale, bar, actions);
}

/// What an Office file is and how much of it there is, under its name.
fn office_byline(office: &crate::markdown::Office, locale: crate::i18n::Locale) -> String {
    use crate::office::Kind;
    let gettext = |text| crate::i18n::gettext(locale, text).into_owned();
    let count = office.count;
    if office.reading.is_some() {
        return gettext(match office.kind {
            Kind::Word => "Word document",
            Kind::Excel => "Excel workbook",
            Kind::PowerPoint => "PowerPoint",
        });
    }
    let (one, many) = match office.kind {
        Kind::Word => ("Word document · 1 word", "Word document · {count} words"),
        Kind::Excel => (
            "Excel workbook · 1 sheet",
            "Excel workbook · {count} sheets",
        ),
        Kind::PowerPoint => ("PowerPoint · 1 slide", "PowerPoint · {count} slides"),
    };
    if count == 1 {
        gettext(one)
    } else {
        gettext(many).replace("{count}", &grouped(count))
    }
}

/// `12345` as `12,345`.
fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, c) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The text's zoom capsule, as the media viewer's: its level reads the
/// size the text is drawn at, and sets it back to the usual one.
fn zoom_control(zoom: f32, locale: crate::i18n::Locale) -> Zoom {
    let gettext = |text| crate::i18n::gettext(locale, text).into_owned();
    let usual = (zoom - 1.0).abs() < 0.005;
    Zoom {
        label: format!("{:.0}%", zoom * 100.0),
        hint: gettext(if usual {
            "Actual size"
        } else {
            "Actual size (0)"
        }),
        toggle: (!usual).then_some(Action::ZoomMarkdown(0.0)),
        zoom_out: Action::ZoomMarkdown(1.0 / crate::markdown::ZOOM_STEP),
        zoom_in: Action::ZoomMarkdown(crate::markdown::ZOOM_STEP),
    }
}

/// The keys that move through the document while nothing typed takes them.
fn key_scroll(ui: &egui::Ui, base: f32, screen: f32, height: f32) -> Option<f32> {
    if ui.ctx().text_edit_focused() || !ui.is_enabled() {
        return None;
    }
    ui.input_mut(|input| {
        use egui::{Key, Modifiers};
        let page = screen * 0.9;
        let mut to = None;
        if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
            to = Some(base + LINE);
        }
        if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
            to = Some(base - LINE);
        }
        if input.consume_key(Modifiers::NONE, Key::PageDown)
            || input.consume_key(Modifiers::NONE, Key::Space)
        {
            to = Some(base + page);
        }
        if input.consume_key(Modifiers::NONE, Key::PageUp)
            || input.consume_key(Modifiers::SHIFT, Key::Space)
        {
            to = Some(base - page);
        }
        if input.consume_key(Modifiers::NONE, Key::Home) {
            to = Some(0.0);
        }
        if input.consume_key(Modifiers::NONE, Key::End) {
            to = Some(height);
        }
        to
    })
}

/// Where a glide toward a place has the scroll this frame, if one runs.
/// Whether every block has been measured, so matches can be placed.
fn known_tops(reader: &Reader) -> bool {
    reader.tops.len() == reader.document.blocks.len() + 1
}

/// Where a match is, down the document, as far as the measured blocks
/// tell: its block's top, or a sheet cell's own row.
fn target_top(reader: &Reader, target: search::Target) -> Option<f32> {
    let top = *reader.tops.get(target.block)?;
    match (target.part, reader.document.blocks.get(target.block)) {
        (search::Part::Cell(index), Some(Block::Sheet(sheet))) => {
            let row = (24.0 * reader.zoom).round();
            Some(top + row * (sheet.row_of(index as usize) as f32 + 1.0))
        }
        _ => Some(top),
    }
}

fn hit_top(reader: &Reader, hit: search::Hit) -> Option<f32> {
    target_top(reader, reader.hit_target(hit)?)
}

fn glide(ui: &egui::Ui, reader: &mut Reader, now: f64) -> Option<f32> {
    let (from, to, start) = reader.glide?;
    let seconds = theme::motion_time(ui.ctx(), theme::MOTION_PANEL);
    let t = if seconds > 0.0 {
        ((now - start) as f32 / seconds).clamp(0.0, 1.0)
    } else {
        1.0
    };
    if t >= 1.0 {
        reader.glide = None;
    } else {
        ui.ctx().request_repaint();
    }
    Some(from + (to - from) * theme::ease_out(t))
}

/// What drawing the blocks needs besides the blocks.
struct Draw<'a> {
    palette: &'a Palette,
    folder: Option<&'a Path>,
    /// A link clicked this frame.
    clicked: Option<String>,
    /// A code block's text, its Copy button pressed this frame.
    copied: Option<String>,
    /// Text size, smaller in footnotes.
    size: f32,
    /// How large everything is drawn, 1 being its usual size.
    zoom: f32,
    depth: usize,
    /// An Office file's pictures.
    package: Option<&'a crate::office::Package>,
    /// Where the frosted bar ends on screen, for a sheet's sticky header.
    chrome: f32,
    locale: crate::i18n::Locale,
    /// The folded query whose matches are lit, and the one being looked at.
    query: Option<&'a str>,
    current: Option<search::Target>,
    /// The top-level block being drawn.
    block: usize,
    /// Where the current match was drawn this frame, on screen.
    found: Option<Rect>,
    /// Whether the current match is being brought into view, so a sheet
    /// scrolls sideways to its cell.
    revealing: bool,
}

/// The current match's light: as the PDF viewer's, behind text.
const CURRENT_LIT: Color32 = Color32::from_rgba_premultiplied(107, 59, 0, 107);

impl Draw<'_> {
    /// Which of `part`'s matches is the current one, when it is in the block
    /// being drawn.
    fn current_nth(&self, part: search::Part) -> Option<usize> {
        let current = self.current?;
        (current.block == self.block && current.part == part).then_some(current.nth)
    }
}

#[allow(clippy::too_many_arguments)]
fn reader_view(
    ui: &mut egui::Ui,
    reader: &mut Reader,
    palette: &Palette,
    locale: crate::i18n::Locale,
    area: Rect,
    place: Place,
    now: f64,
    id: egui::Id,
    actions: &mut Vec<Action>,
) {
    let pad = (area.width() * 0.06).clamp(20.0, 56.0);
    // Zoomed text widens the measure with it, as far as the window allows.
    let column = (area.width() - 2.0 * pad).clamp(120.0, COLUMN * reader.zoom);
    let header = place.header(area);
    // A new width lays every block out again.
    if (reader.laid_width - column).abs() > 0.5 {
        // Whatever was being read stays in view, as after a zoom.
        reader.keep_place();
        reader.tops.clear();
        reader.laid_width = column;
    }
    let screen = area.height() - header;
    // The last entry is where a block after the last would start; the
    // foot's space follows it.
    let height = reader
        .tops
        .last()
        .map_or(0.0, |end| end + theme::SPACE_MAJOR);
    let max_offset = (height - area.height()).max(0.0);
    // An anchor clicked, once the blocks are measured: eased to.
    if let Some(index) = reader.jump
        && let Some(&top) = reader.tops.get(index)
    {
        reader.jump = None;
        let to = (top - header - 12.0).clamp(0.0, max_offset);
        reader.glide = Some((reader.offset, to, now));
    }
    // Back where the view was before a zoom, once the blocks are measured
    // at the new size.
    if reader.tops.len() == reader.document.blocks.len() + 1
        && let Some(fraction) = reader.refit.take()
    {
        let to = (fraction * height).clamp(0.0, max_offset);
        reader.glide = Some((to, to, 0.0));
    }
    // The matches, counted again when the query or the text changed, the
    // current one the first at or after the top of the view.
    if reader.recount() {
        let top = reader.offset + header;
        reader.search.current = if known_tops(reader) {
            reader
                .search
                .hits
                .partition_point(|hit| hit_top(reader, *hit).is_some_and(|y| y < top))
        } else {
            0
        };
        if reader.search.current >= reader.search.hits.len() {
            reader.search.current = 0;
        }
        reader.search.reveal = !reader.search.hits.is_empty();
    }
    let current = reader
        .search_query()
        .and_then(|_| reader.search_target(reader.search.current));
    // A match to bring into view: roughly first, from where its block is,
    // then exactly once it is drawn.
    let view = |to: f32| (to - header - screen / 2.0).clamp(0.0, max_offset);
    if reader.search.reveal && reader.glide.is_none() {
        match current.and_then(|target| target_top(reader, target)) {
            Some(y)
                if y < reader.offset + header + 8.0 || y > reader.offset + area.height() - 40.0 =>
            {
                reader.glide = Some((reader.offset, view(y), now));
            }
            Some(_) => {}
            None => reader.search.reveal = false,
        }
    }
    let base = reader.glide.map_or(reader.offset, |(_, to, _)| to);
    if place.takes_keys()
        && let Some(to) = key_scroll(ui, base, screen, height)
    {
        reader.glide = Some((reader.offset, to.clamp(0.0, max_offset), now));
    }
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt(id.with("reader"))
        .auto_shrink(false)
        .scroll_bar_rect(Rect::from_min_max(
            pos2(area.left(), area.top() + header),
            area.max,
        ));
    if let Some(offset) = glide(ui, reader, now) {
        scroll = scroll.vertical_scroll_offset(offset.clamp(0.0, max_offset));
    }
    let query = reader.search_query().map(str::to_owned);
    let blocks = &reader.document.blocks;
    let mut draw = Draw {
        palette,
        folder: reader.path.parent(),
        clicked: None,
        copied: None,
        size: BODY,
        zoom: reader.zoom,
        depth: 0,
        package: reader.office.as_ref().map(|office| &*office.package),
        chrome: area.top() + header,
        locale,
        query: query.as_deref(),
        current,
        block: 0,
        found: None,
        revealing: reader.search.reveal,
    };
    // A sheet takes the whole width the window gives, not the column.
    let wide = (area.width() - 2.0 * pad).max(column);
    let known = reader.tops.len() == blocks.len() + 1;
    let tops = &reader.tops;
    let mut stage = ui.new_child(UiBuilder::new().max_rect(area));
    let output = scroll.show_viewport(&mut stage, |ui, viewport| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.set_width(area.width());
        let origin = ui.max_rect().top();
        let left = ui.max_rect().left() + (area.width() - column) / 2.0;
        ui.add_space(header + 28.0);
        let mut measured = Vec::with_capacity(blocks.len() + 1);
        for (index, block) in blocks.iter().enumerate() {
            let top = ui.cursor().top() - origin;
            measured.push(top);
            if known
                && (tops[index + 1] < viewport.top() - AHEAD
                    || tops[index] > viewport.bottom() + AHEAD)
            {
                ui.allocate_space(vec2(column, tops[index + 1] - tops[index]));
                continue;
            }
            let (left, width) = if matches!(block, Block::Sheet(_)) {
                (ui.max_rect().left() + (area.width() - wide) / 2.0, wide)
            } else {
                (left, column)
            };
            let rect =
                Rect::from_min_size(pos2(left, ui.cursor().top()), vec2(width, f32::INFINITY));
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Min))
                    .id_salt(("block", index)),
                |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.set_width(width);
                    draw.block = index;
                    block_view(ui, &mut draw, block, index == 0);
                },
            );
            ui.add_space(GAP * reader.zoom);
        }
        // Where a block after the last would start: what a last block
        // that is not drawn takes, so the document keeps its height.
        measured.push(ui.cursor().top() - origin);
        if blocks.is_empty() {
            ui.add_space(theme::SPACE_SECTION);
            ui.vertical_centered(|ui| {
                theme::text(
                    ui,
                    crate::i18n::gettext(locale, "This document is empty"),
                    theme::regular(theme::TEXT_BODY),
                    palette.secondary,
                );
            });
        }
        ui.add_space(theme::SPACE_MAJOR);
        measured
    });
    reader.tops = output.inner;
    reader.offset = output.state.offset.y;
    if reader.search.reveal
        && let Some(found) = draw.found
    {
        // Where the match is down the document, and whether it shows with
        // the document scrolled to `offset`: below the bar and a sheet's
        // column letters, above the window's foot.
        let (above, below) = (
            reader.offset + found.top() - area.top(),
            reader.offset + found.bottom() - area.top(),
        );
        let shows = |offset: f32| {
            above >= offset + header + 8.0 + (24.0 * reader.zoom).round()
                && below <= offset + area.height() - 8.0
        };
        match reader.glide {
            None if shows(reader.offset) => reader.search.reveal = false,
            Some((_, aim, _)) if shows(aim) => {}
            _ => {
                let to = view((above + below) / 2.0);
                reader.glide = Some((reader.offset, to, now));
            }
        }
    }
    if let Some(text) = draw.copied {
        actions.push(Action::CopyText(text));
    }
    if let Some(link) = draw.clicked {
        match reader.resolve(&link) {
            Target::Block(index) => reader.jump = Some(index),
            Target::Web(url) => actions.push(Action::OpenUrl(url)),
            Target::File(path) => actions.push(Action::ViewDocument {
                title: path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path,
                mime: String::new(),
                chat: reader.chat.clone(),
                message: reader.message.clone(),
            }),
            Target::Nowhere => {}
        }
    }
}

fn blocks_view(ui: &mut egui::Ui, draw: &mut Draw, blocks: &[Block], gap: f32) {
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            ui.add_space(gap);
        }
        ui.push_id(index, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            block_view(ui, draw, block, index == 0);
        });
    }
}

fn block_view(ui: &mut egui::Ui, draw: &mut Draw, block: &Block, first: bool) {
    let palette = draw.palette;
    match block {
        Block::Heading { level, text, .. } => {
            let (size, weight) = match level {
                1 => (28.0, Weight::Bold),
                2 => (22.0, Weight::Bold),
                3 => (18.5, Weight::Semibold),
                4 => (16.0, Weight::Semibold),
                5 => (15.0, Weight::Semibold),
                _ => (14.0, Weight::Semibold),
            };
            if !first {
                ui.add_space(if *level <= 2 { 14.0 } else { 6.0 });
            }
            let color = if *level >= 6 {
                palette.secondary
            } else {
                palette.text
            };
            rich(ui, draw, text, size, color, weight);
            if *level <= 2 {
                ui.add_space(8.0);
                let y = ui.cursor().top();
                ui.painter().hline(
                    ui.max_rect().x_range(),
                    y,
                    Stroke::new(1.0, palette.tint(0.12)),
                );
                ui.add_space(2.0);
            }
        }
        Block::Paragraph(text) => {
            rich(ui, draw, text, draw.size, palette.text, Weight::Regular);
        }
        Block::Code { lang, text } => code_block(ui, draw, lang, text),
        Block::Math(text) => code_block(ui, draw, "math", text),
        Block::Quote { alert, blocks } => quote(ui, draw, *alert, blocks),
        Block::List { start, items } => {
            let depth = draw.depth;
            draw.depth += 1;
            let row = draw.size * draw.zoom * 1.55;
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    ui.add_space(4.0);
                }
                let gutter = if start.is_some() { 30.0 } else { 24.0 };
                let top = ui.cursor().top();
                let left = ui.max_rect().left();
                let rect = Rect::from_min_max(
                    pos2(left + gutter, top),
                    pos2(ui.max_rect().right(), f32::INFINITY),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(rect)
                        .layout(Layout::top_down(Align::Min))
                        .id_salt(("item", index)),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        blocks_view(ui, draw, &item.blocks, 8.0);
                    },
                );
                // The marker sits on the first line's middle, which the
                // tall line spacing puts a little above the row's.
                let middle = top + row / 2.0 - 1.5;
                let marker = pos2(left + gutter - 12.0, middle);
                match (item.task, start) {
                    (Some(done), _) => {
                        task_box(ui, palette, pos2(left + gutter - 13.0, middle), done)
                    }
                    (None, Some(first)) => {
                        let number = first + index as u64;
                        ui.painter().text(
                            pos2(left + gutter - 7.0, middle),
                            egui::Align2::RIGHT_CENTER,
                            format!("{number}."),
                            theme::regular(draw.size * draw.zoom),
                            palette.secondary,
                        );
                    }
                    (None, None) => bullet(ui, palette, marker, depth),
                }
            }
            draw.depth = depth;
        }
        Block::Table { align, head, rows } => table(ui, draw, align, head, rows),
        Block::Rule => {
            ui.add_space(6.0);
            let y = ui.cursor().top();
            ui.painter().hline(
                ui.max_rect().x_range(),
                y,
                Stroke::new(1.0, palette.tint(0.14)),
            );
            ui.add_space(7.0);
        }
        Block::Images(images) => images_view(ui, draw, images),
        Block::Indent(blocks) => {
            let rect = Rect::from_min_max(
                ui.cursor().min + vec2(24.0, 0.0),
                pos2(ui.max_rect().right(), f32::INFINITY),
            );
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| blocks_view(ui, draw, blocks, 8.0),
            );
        }
        Block::Footnote { number, blocks, .. } => {
            let size = draw.size;
            draw.size = 13.0;
            let top = ui.cursor().top();
            let left = ui.max_rect().left();
            ui.painter().text(
                pos2(left + 20.0, top + 8.5 * draw.zoom),
                egui::Align2::RIGHT_CENTER,
                format!("{number}."),
                theme::regular(13.0 * draw.zoom),
                palette.secondary,
            );
            let rect = Rect::from_min_max(
                pos2(left + 28.0, top),
                pos2(ui.max_rect().right(), f32::INFINITY),
            );
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| blocks_view(ui, draw, blocks, 6.0),
            );
            draw.size = size;
        }
        Block::Sheet(sheet) => sheet_view(ui, draw, sheet),
    }
}

/// A sheet as a grid: row numbers down the left and column letters along the
/// top, both kept in view while the cells scroll under them. The whole
/// sheet's size is taken, but only the rows and columns on screen are laid
/// out and painted, so a sheet of a hundred thousand rows draws as fast as
/// one of ten.
fn sheet_view(ui: &mut egui::Ui, draw: &mut Draw, sheet: &crate::office::Sheet) {
    let palette = draw.palette;
    let zoom = draw.zoom;
    let size = 13.0 * zoom;
    let row_height = (24.0 * zoom).round();
    let pad = 7.0 * zoom;
    let rows = sheet.rows();
    let digits = sheet.number(rows.saturating_sub(1)).max(1).ilog10() as f32 + 1.0;
    let gutter = (digits * 7.5 + 18.0) * zoom;
    let widths: Vec<f32> = sheet.columns.iter().map(|width| width * zoom).collect();
    let mut lefts = Vec::with_capacity(widths.len() + 1);
    let mut x = gutter;
    for width in &widths {
        lefts.push(x);
        x += width;
    }
    lefts.push(x);
    let total = vec2(x.max(gutter + 80.0), row_height * (rows as f32 + 1.0));
    let font = theme::regular(size);
    let line = Stroke::new(1.0, palette.tint(0.10));
    let chrome = draw.chrome;
    let current = draw
        .current
        .filter(|current| current.block == draw.block)
        .and_then(|current| match current.part {
            search::Part::Cell(index) => Some(index as usize),
            search::Part::Text(_) => None,
        });
    let query = draw.query;
    let mut found = None;
    let mut scroll = egui::ScrollArea::horizontal()
        .id_salt("sheet")
        .auto_shrink([false, true]);
    // The current match's column, brought into view sideways.
    if draw.revealing
        && let Some(index) = current
        && let Some(cell) = sheet.cells().get(index)
        && let Some(&left) = lefts.get(usize::from(cell.column))
    {
        let width = ui.available_width();
        let state = egui::scroll_area::State::load(ui.ctx(), ui.make_persistent_id("sheet"));
        let offset = state.map_or(0.0, |state| state.offset.x);
        let right = left + widths[usize::from(cell.column)];
        if left - gutter < offset || right > offset + width {
            let to = (left - gutter - (width - gutter - (right - left)).max(0.0) / 2.0)
                .clamp(0.0, (total.x - width).max(0.0));
            scroll = scroll.horizontal_scroll_offset(to);
        }
    }
    scroll.show(ui, |ui| {
        let (rect, response) = ui.allocate_exact_size(total, Sense::hover());
        let clip = ui.clip_rect().intersect(rect);
        if clip.is_negative() {
            return;
        }
        let painter = ui.painter_at(clip);
        let radius = CornerRadius::same(theme::RADIUS_SMALL);
        painter.rect_filled(rect, radius, palette.tint(0.02));
        // The rows on screen, under the column letters.
        let body_top = rect.top() + row_height;
        let first = (((clip.top() - body_top) / row_height).floor().max(0.0)) as usize;
        let last = ((((clip.bottom() - body_top) / row_height).ceil()).max(0.0) as usize).min(rows);
        // The columns on screen, right of the row numbers.
        let cells_left = clip.left() + gutter;
        let visible = |column: usize| {
            rect.left() + lefts[column + 1] > cells_left
                && rect.left() + lefts[column] < clip.right()
        };
        let pointer = response.hover_pos();
        let mut hovered: Option<String> = None;
        for row in first..last {
            let top = body_top + row as f32 * row_height;
            let row_rect = Rect::from_min_size(pos2(rect.left(), top), vec2(total.x, row_height));
            if row % 2 == 1 {
                painter.rect_filled(row_rect, 0.0, palette.tint(0.025));
            }
            painter.hline(clip.x_range(), top + row_height - 0.5, line);
            let start = sheet.row_start(row);
            for (at, &cell) in sheet.row(row).iter().enumerate() {
                let column = usize::from(cell.column);
                if column >= widths.len() || widths[column] <= 0.0 || !visible(column) {
                    continue;
                }
                let (text, number) = sheet.display(cell);
                if text.is_empty() {
                    continue;
                }
                let left = rect.left() + lefts[column];
                let cell_rect =
                    Rect::from_min_size(pos2(left, top), vec2(widths[column], row_height));
                if current == Some(start + at) {
                    painter.rect_filled(cell_rect.shrink(1.0), 0.0, CURRENT_LIT);
                    painter.rect_stroke(
                        cell_rect.shrink(1.0),
                        0.0,
                        Stroke::new(1.5, super::pdf::CURRENT_HIT),
                        egui::StrokeKind::Inside,
                    );
                    found = Some(cell_rect);
                } else if let Some(query) = query
                    && !search::find(&text, query).is_empty()
                {
                    painter.rect_filled(cell_rect.shrink(1.0), 0.0, super::pdf::HIT);
                }
                let shown: String = text
                    .chars()
                    .take(256)
                    .map(|c| if c == '\n' { ' ' } else { c })
                    .collect();
                let galley = painter.layout_no_wrap(shown, font.clone(), palette.text);
                let inner = cell_rect.shrink2(vec2(pad, 0.0));
                let at = if number {
                    pos2(
                        inner.right() - galley.size().x,
                        inner.center().y - galley.size().y / 2.0,
                    )
                } else {
                    pos2(inner.left(), inner.center().y - galley.size().y / 2.0)
                };
                let cut = galley.size().x > inner.width();
                let clipped = inner
                    .intersect(clip)
                    .intersect(Rect::everything_right_of(cells_left));
                if clipped.is_positive() {
                    painter
                        .with_clip_rect(clipped)
                        .galley(at, galley, palette.text);
                }
                if cut && pointer.is_some_and(|pointer| cell_rect.contains(pointer)) {
                    hovered = Some(text.into_owned());
                }
            }
        }
        for column in 0..widths.len() {
            if visible(column) && widths[column] > 0.0 {
                let x = rect.left() + lefts[column + 1] - 0.5;
                painter.vline(x, clip.y_range(), line);
            }
        }
        // Column letters, held under the bar while the rows scroll.
        let head_top = clip
            .top()
            .max(chrome)
            .max(rect.top())
            .min(rect.bottom() - row_height);
        let head = Rect::from_min_size(pos2(clip.left(), head_top), vec2(clip.width(), row_height));
        painter.rect_filled(head, 0.0, palette.overlay.to_opaque());
        painter.rect_filled(head, 0.0, palette.tint(0.07));
        painter.hline(head.x_range(), head.bottom() - 0.5, line);
        let caption = theme::medium(12.0 * zoom);
        for column in 0..widths.len() {
            if !visible(column) || widths[column] <= 0.0 {
                continue;
            }
            let left = rect.left() + lefts[column];
            let cell = Rect::from_min_size(pos2(left, head_top), vec2(widths[column], row_height));
            painter
                .with_clip_rect(
                    cell.intersect(Rect::everything_right_of(cells_left))
                        .intersect(clip),
                )
                .text(
                    cell.center(),
                    egui::Align2::CENTER_CENTER,
                    crate::office::column_name(column),
                    caption.clone(),
                    palette.secondary,
                );
            painter.vline(cell.right() - 0.5, head.y_range(), line);
        }
        // Row numbers, held at the left while the columns scroll.
        let gutter_rect = Rect::from_min_max(
            pos2(clip.left(), clip.top()),
            pos2(clip.left() + gutter, clip.bottom()),
        );
        painter.rect_filled(gutter_rect, 0.0, palette.overlay.to_opaque());
        painter.rect_filled(gutter_rect, 0.0, palette.tint(0.07));
        for row in first..last {
            let top = body_top + row as f32 * row_height;
            if top + row_height <= head.bottom() {
                continue;
            }
            let cell = Rect::from_min_size(pos2(gutter_rect.left(), top), vec2(gutter, row_height));
            painter
                .with_clip_rect(Rect::from_min_max(
                    pos2(cell.left(), head.bottom()),
                    cell.max,
                ))
                .text(
                    cell.center(),
                    egui::Align2::CENTER_CENTER,
                    sheet.number(row).to_string(),
                    caption.clone(),
                    palette.secondary,
                );
        }
        painter.vline(gutter_rect.right() - 0.5, clip.y_range(), line);
        // The corner over both.
        let corner = Rect::from_min_size(head.min, vec2(gutter, row_height));
        painter.rect_filled(corner, 0.0, palette.overlay.to_opaque());
        painter.rect_filled(corner, 0.0, palette.tint(0.09));
        painter.rect_stroke(rect, radius, line, egui::StrokeKind::Inside);
        if let Some(text) = hovered {
            response.on_hover_text(text);
        }
    });
    if found.is_some() {
        draw.found = found;
    }
    if sheet.cut {
        ui.add_space(8.0 * zoom);
        let note = crate::i18n::gettext(
            draw.locale,
            "This sheet is too large to show whole. Open it in its app to see the rest.",
        );
        theme::text(ui, note, theme::regular(13.0 * zoom), palette.secondary);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Weight {
    Regular,
    Semibold,
    Bold,
}

fn font(weight: Weight, size: f32) -> FontId {
    match weight {
        Weight::Regular => theme::regular(size),
        Weight::Semibold => theme::semibold(size),
        Weight::Bold => theme::bold(size),
    }
}

fn format(draw: &Draw, style: &Style, size: f32, color: Color32, weight: Weight) -> TextFormat {
    let palette = draw.palette;
    let mono = style.code || style.keyboard || style.math;
    let size = size * draw.zoom;
    let size = if style.note { size * 0.72 } else { size };
    let font_id = if mono {
        FontId::monospace(size * 0.88)
    } else if style.strong && weight == Weight::Regular {
        theme::semibold(size)
    } else if style.strong {
        theme::bold(size)
    } else {
        font(weight, size)
    };
    let link = style.link.is_some();
    let color = if link { palette.link } else { color };
    TextFormat {
        font_id,
        color,
        line_height: (!mono).then_some(size * 1.55),
        italics: style.emphasis || style.math,
        background: if mono && !style.math {
            palette.tint(if palette.dark { 0.10 } else { 0.07 })
        } else {
            Color32::TRANSPARENT
        },
        expand_bg: if mono { 1.0 } else { 0.0 },
        strikethrough: if style.strike {
            Stroke::new(1.0, color)
        } else {
            Stroke::NONE
        },
        underline: if link && !style.note {
            Stroke::new(1.0, color.gamma_multiply(0.45))
        } else {
            Stroke::NONE
        },
        valign: if style.note {
            Align::TOP
        } else if mono {
            Align::Center
        } else {
            Align::BOTTOM
        },
        ..TextFormat::default()
    }
}

fn layout(
    ui: &egui::Ui,
    draw: &Draw,
    inline: &Inline,
    size: f32,
    color: Color32,
    weight: Weight,
    wrap: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    for run in &inline.runs {
        job.append(
            &inline.text[run.range.clone()],
            0.0,
            format(draw, &run.style, size, color, weight),
        );
    }
    if let Some(query) = draw.query {
        let current = draw.current_nth(search::Part::Text(search::key(inline)));
        mark(&mut job, &search::find(&inline.text, query), current);
    }
    ui.painter().layout_job(job)
}

/// Lights `hits`, byte ranges of the job's text, behind the text, and the
/// `current` one of them brighter.
fn mark(job: &mut LayoutJob, hits: &[std::ops::Range<usize>], current: Option<usize>) {
    if hits.is_empty() {
        return;
    }
    let mut sections = Vec::with_capacity(job.sections.len() + hits.len() * 2);
    for section in std::mem::take(&mut job.sections) {
        let range: std::ops::Range<usize> =
            section.byte_range.start.into()..section.byte_range.end.into();
        let mut at = range.start;
        let mut piece = |from: usize, to: usize, background: Option<Color32>| {
            let mut format = section.format.clone();
            if let Some(background) = background {
                format.background = background;
            }
            sections.push(egui::text::LayoutSection {
                leading_space: if from == range.start {
                    section.leading_space
                } else {
                    0.0
                },
                byte_range: egui::text::ByteIndex(from)..egui::text::ByteIndex(to),
                format,
            });
        };
        for (nth, hit) in hits.iter().enumerate() {
            let (start, end) = (hit.start.max(at), hit.end.min(range.end));
            if start >= end {
                continue;
            }
            if start > at {
                piece(at, start, None);
            }
            let lit = if current == Some(nth) {
                CURRENT_LIT
            } else {
                super::pdf::HIT
            };
            piece(start, end, Some(lit));
            at = end;
        }
        if at < range.end {
            piece(at, range.end, None);
        }
    }
    job.sections = sections;
}

/// Where the current match of `inline` was drawn, its galley at `origin`.
fn found_in(
    draw: &Draw,
    part: search::Part,
    text: &str,
    galley: &Galley,
    origin: egui::Pos2,
) -> Option<Rect> {
    let nth = draw.current_nth(part)?;
    let query = draw.query?;
    let hit = search::find(text, query).into_iter().nth(nth)?;
    let chars = |byte: usize| text[..byte].chars().count();
    let start = galley.pos_from_cursor(egui::text::CCursor::new(chars(hit.start)));
    let end = galley.pos_from_cursor(egui::text::CCursor::new(chars(hit.end)));
    let rect = if (start.top() - end.top()).abs() < 1.0 {
        start.union(end)
    } else {
        start
    };
    Some(rect.translate(origin.to_vec2()))
}

/// Text that can be swept and copied, whose links follow a click.
fn rich(
    ui: &mut egui::Ui,
    draw: &mut Draw,
    inline: &Inline,
    size: f32,
    color: Color32,
    weight: Weight,
) {
    let galley = layout(ui, draw, inline, size, color, weight, ui.available_width());
    rich_galley(ui, draw, inline, galley);
}

fn rich_galley(ui: &mut egui::Ui, draw: &mut Draw, inline: &Inline, galley: Arc<Galley>) {
    let response = ui.add(
        egui::Label::new(galley.clone())
            .selectable(true)
            .sense(Sense::click()),
    );
    if let Some(found) = found_in(
        draw,
        search::Part::Text(search::key(inline)),
        &inline.text,
        &galley,
        response.rect.min,
    ) {
        draw.found = Some(found);
    }
    let Some(pointer) = response.hover_pos() else {
        return;
    };
    let cursor = galley.cursor_from_pos(pointer - response.rect.min);
    let byte = inline
        .text
        .char_indices()
        .nth(cursor.index.into())
        .map_or(inline.text.len(), |(at, _)| at);
    // The cursor lands between characters: the one before it is under the
    // pointer when it sits at a run's end.
    let link = inline
        .link_at(byte)
        .or_else(|| byte.checked_sub(1).and_then(|at| inline.link_at(at)));
    if let Some(link) = link {
        // Only over the glyphs themselves, not the space after a line.
        let row_hit = galley.rows.iter().any(|row| {
            row.rect()
                .translate(response.rect.min.to_vec2())
                .contains(pointer)
        });
        if !row_hit {
            return;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if response.clicked() {
            draw.clicked = Some(link.to_owned());
        }
        let link = link.to_owned();
        response.on_hover_text_at_pointer(link);
    }
}

/// The colour of a highlighted stretch of code, after Xcode's default
/// themes, chosen to stay readable on both the Dark and Light themes' code
/// cards.
pub fn token_color(token: Token, dark: bool) -> Color32 {
    let rgb = |r, g, b| Color32::from_rgb(r, g, b);
    match (token, dark) {
        (Token::Keyword, true) => rgb(0xFC, 0x5F, 0xA3),
        (Token::Keyword, false) => rgb(0xAD, 0x3D, 0xA4),
        (Token::Type, true) => rgb(0x5D, 0xD8, 0xFF),
        (Token::Type, false) => rgb(0x0B, 0x4F, 0x79),
        (Token::Function, true) => rgb(0x67, 0xB7, 0xA4),
        (Token::Function, false) => rgb(0x32, 0x6D, 0x74),
        (Token::String, true) => rgb(0xFC, 0x6A, 0x5D),
        (Token::String, false) => rgb(0xC4, 0x1A, 0x16),
        (Token::Number, true) => rgb(0xD0, 0xBF, 0x69),
        (Token::Number, false) => rgb(0x1C, 0x00, 0xCF),
        (Token::Comment, true) => rgb(0x7F, 0x8C, 0x98),
        (Token::Comment, false) => rgb(0x5D, 0x6C, 0x79),
        (Token::Markup, true) => rgb(0xA1, 0x67, 0xE6),
        (Token::Markup, false) => rgb(0x6C, 0x36, 0xA9),
        (Token::Heading, true) => rgb(0x79, 0xC0, 0xFF),
        (Token::Heading, false) => rgb(0x05, 0x50, 0xAE),
        (Token::Inserted, true) => rgb(0x5A, 0xD0, 0x7A),
        (Token::Inserted, false) => rgb(0x1A, 0x7F, 0x37),
        (Token::Deleted, true) => rgb(0xFF, 0x7B, 0x72),
        (Token::Deleted, false) => rgb(0xCF, 0x22, 0x2E),
    }
}

/// `code` laid out in its colours on one line per line, unwrapped.
fn code_job(
    code: &str,
    spans: &[(std::ops::Range<usize>, Token)],
    palette: &Palette,
    size: f32,
    line_height: Option<f32>,
) -> LayoutJob {
    let plain = TextFormat {
        font_id: FontId::monospace(size),
        color: palette.text,
        line_height,
        ..TextFormat::default()
    };
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let mut at = 0;
    for (range, token) in spans {
        if range.start < at || range.end > code.len() {
            continue;
        }
        if range.start > at {
            job.append(&code[at..range.start], 0.0, plain.clone());
        }
        let mut format = plain.clone();
        format.color = token_color(*token, palette.dark);
        job.append(&code[range.clone()], 0.0, format);
        at = range.end;
    }
    if at < code.len() {
        job.append(&code[at..], 0.0, plain);
    }
    job
}

fn code_block(ui: &mut egui::Ui, draw: &mut Draw, lang: &str, text: &str) {
    let palette = draw.palette;
    let spans = crate::markdown::highlight::highlight(lang, text);
    let mut job = code_job(
        text,
        &spans,
        palette,
        CODE * draw.zoom,
        Some(SOURCE_ROW * draw.zoom),
    );
    let part = search::Part::Text(search::code_key(text));
    if let Some(query) = draw.query {
        mark(&mut job, &search::find(text, query), draw.current_nth(part));
    }
    let galley = ui.painter().layout_job(job);
    let fill = palette.tint(if palette.dark { 0.06 } else { 0.045 });
    egui::Frame::new()
        .fill(fill)
        .stroke(palette.glass_edge())
        .corner_radius(CornerRadius::same(theme::RADIUS_CONTROL))
        .inner_margin(egui::Margin {
            left: 14,
            right: 8,
            top: 6,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(28.0);
                let label = if lang == "math" { "TeX" } else { lang };
                theme::text(
                    ui,
                    label,
                    theme::medium(theme::TEXT_MICRO),
                    palette.secondary,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // The copy button lights while the pointer is on the card.
                    let hovered = ui.rect_contains_pointer(ui.max_rect().expand(400.0));
                    let shown = theme::animate(
                        ui.ctx(),
                        ui.id().with("copy"),
                        hovered,
                        theme::MOTION_QUICK,
                    );
                    let button = theme::icon_button(
                        ui,
                        Icon::Copy,
                        15.0,
                        palette.secondary.gamma_multiply(0.45 + 0.55 * shown),
                        palette.text,
                        "Copy code",
                    );
                    if button.clicked() {
                        draw.copied = Some(text.to_owned());
                    }
                });
            });
            ui.add_space(4.0);
            egui::ScrollArea::horizontal()
                .id_salt("code")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let rect = ui
                        .add(egui::Label::new(galley.clone()).selectable(true))
                        .rect;
                    if let Some(found) = found_in(draw, part, text, &galley, rect.min) {
                        draw.found = Some(found);
                    }
                    ui.add_space(6.0);
                });
        });
}

fn alert_look(alert: Alert, dark: bool) -> (Color32, Icon) {
    let rgb = |r, g, b| Color32::from_rgb(r, g, b);
    match (alert, dark) {
        (Alert::Note, true) => (rgb(0x44, 0x93, 0xF8), Icon::Info),
        (Alert::Note, false) => (rgb(0x09, 0x69, 0xDA), Icon::Info),
        (Alert::Tip, true) => (rgb(0x3F, 0xB9, 0x50), Icon::SparklesFill),
        (Alert::Tip, false) => (rgb(0x1A, 0x7F, 0x37), Icon::SparklesFill),
        (Alert::Important, true) => (rgb(0xAB, 0x7D, 0xF8), Icon::MessageCircle),
        (Alert::Important, false) => (rgb(0x82, 0x50, 0xDF), Icon::MessageCircle),
        (Alert::Warning, true) => (rgb(0xD2, 0x99, 0x22), Icon::CircleAlert),
        (Alert::Warning, false) => (rgb(0x9A, 0x67, 0x00), Icon::CircleAlert),
        (Alert::Caution, true) => (rgb(0xF8, 0x51, 0x49), Icon::CircleX),
        (Alert::Caution, false) => (rgb(0xCF, 0x22, 0x2E), Icon::CircleX),
    }
}

fn quote(ui: &mut egui::Ui, draw: &mut Draw, alert: Option<Alert>, blocks: &[Block]) {
    let palette = draw.palette;
    let look = alert.map(|alert| alert_look(alert, palette.dark));
    let bar_color = look.map_or(palette.tint(0.22), |(color, _)| color);
    let background = ui.painter().add(egui::Shape::Noop);
    let top = ui.cursor().top();
    let left = ui.max_rect().left();
    let pad = if alert.is_some() { 10.0 } else { 2.0 };
    let rect = Rect::from_min_max(
        pos2(left + 16.0, top + pad),
        pos2(
            ui.max_rect().right() - if alert.is_some() { 12.0 } else { 0.0 },
            f32::INFINITY,
        ),
    );
    let inner = ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if let (Some(alert), Some((color, icon))) = (alert, look) {
                ui.horizontal(|ui| {
                    theme::icon(ui, icon, 16.0, color);
                    ui.add_space(6.0);
                    theme::text(
                        ui,
                        alert.label(),
                        theme::semibold(draw.size * draw.zoom),
                        color,
                    );
                });
                ui.add_space(6.0);
            }
            blocks_view(ui, draw, blocks, 10.0);
        },
    );
    let bottom = inner.response.rect.bottom() + pad;
    ui.allocate_space(vec2(0.0, (bottom - inner.response.rect.bottom()).max(0.0)));
    let outer = Rect::from_min_max(pos2(left, top), pos2(ui.max_rect().right(), bottom));
    if let Some((color, _)) = look {
        ui.painter().set(
            background,
            egui::Shape::rect_filled(
                outer,
                CornerRadius::same(theme::RADIUS_SMALL),
                color.gamma_multiply(if palette.dark { 0.10 } else { 0.07 }),
            ),
        );
    }
    let bar = Rect::from_min_max(pos2(left, top), pos2(left + 3.0, bottom));
    ui.painter()
        .rect_filled(bar, CornerRadius::same(2), bar_color);
}

fn bullet(ui: &egui::Ui, palette: &Palette, at: egui::Pos2, depth: usize) {
    let color = palette.secondary;
    match depth % 3 {
        0 => {
            ui.painter().circle_filled(at, 2.8, color);
        }
        1 => {
            ui.painter().circle_stroke(at, 2.6, Stroke::new(1.2, color));
        }
        _ => {
            ui.painter().rect_filled(
                Rect::from_center_size(at, Vec2::splat(4.6)),
                CornerRadius::same(1),
                color,
            );
        }
    }
}

fn task_box(ui: &egui::Ui, palette: &Palette, at: egui::Pos2, done: bool) {
    let rect = Rect::from_center_size(at, Vec2::splat(15.0));
    let corners = CornerRadius::same(4);
    if done {
        ui.painter().rect_filled(rect, corners, palette.accent_fill);
        theme::paint_icon(ui, Icon::Check, rect.shrink(1.5), 12.0, palette.on_accent);
    } else {
        ui.painter().rect_stroke(
            rect,
            corners,
            Stroke::new(1.3, palette.secondary.gamma_multiply(0.8)),
            egui::StrokeKind::Inside,
        );
    }
}

fn table(
    ui: &mut egui::Ui,
    draw: &mut Draw,
    align: &[Column],
    head: &[Inline],
    rows: &[Vec<Inline>],
) {
    let columns = align.len();
    if columns == 0 {
        return;
    }
    let palette = draw.palette;
    let pad = vec2(12.0, 8.0);
    let available = ui.available_width();
    // Each column's natural width, from its widest cell on one line.
    let natural: Vec<f32> = (0..columns)
        .map(|column| {
            std::iter::once(&head[column])
                .chain(rows.iter().map(|row| &row[column]))
                .map(|cell| {
                    layout(
                        ui,
                        draw,
                        cell,
                        14.0,
                        palette.text,
                        Weight::Semibold,
                        f32::INFINITY,
                    )
                    .size()
                    .x
                })
                .fold(0.0, f32::max)
                .clamp(24.0, 420.0)
                + pad.x * 2.0
        })
        .collect();
    let total: f32 = natural.iter().sum();
    let widths: Vec<f32> = if total <= available {
        natural
    } else {
        let scale = available / total;
        natural
            .iter()
            .map(|width| (width * scale).max(72.0))
            .collect()
    };
    let width: f32 = widths.iter().sum();
    let draw_table = |ui: &mut egui::Ui, draw: &mut Draw| {
        let all =
            std::iter::once((true, head)).chain(rows.iter().map(|row| (false, row.as_slice())));
        let laid: Vec<(bool, Vec<Arc<Galley>>)> = all
            .map(|(is_head, cells)| {
                let galleys = cells
                    .iter()
                    .zip(&widths)
                    .map(|(cell, column)| {
                        layout(
                            ui,
                            draw,
                            cell,
                            14.0,
                            palette.text,
                            if is_head {
                                Weight::Semibold
                            } else {
                                Weight::Regular
                            },
                            column - pad.x * 2.0,
                        )
                    })
                    .collect();
                (is_head, galleys)
            })
            .collect();
        let heights: Vec<f32> = laid
            .iter()
            .map(|(_, galleys)| {
                galleys
                    .iter()
                    .map(|galley| galley.size().y)
                    .fold(0.0, f32::max)
                    .max(16.0)
                    + pad.y * 2.0
            })
            .collect();
        let (outer, _) = ui.allocate_exact_size(vec2(width, heights.iter().sum()), Sense::hover());
        let radius = CornerRadius::same(theme::RADIUS_SMALL);
        let line = Stroke::new(1.0, palette.tint(0.12));
        let mut y = outer.top();
        for (row_index, ((is_head, galleys), height)) in laid.into_iter().zip(&heights).enumerate()
        {
            let row_rect = Rect::from_min_size(pos2(outer.left(), y), vec2(width, *height));
            let fill = if is_head {
                palette.tint(0.07)
            } else if row_index % 2 == 0 {
                palette.tint(0.025)
            } else {
                Color32::TRANSPARENT
            };
            let corners = if is_head {
                CornerRadius {
                    nw: theme::RADIUS_SMALL,
                    ne: theme::RADIUS_SMALL,
                    sw: 0,
                    se: 0,
                }
            } else if row_index == heights.len() - 1 {
                CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: theme::RADIUS_SMALL,
                    se: theme::RADIUS_SMALL,
                }
            } else {
                CornerRadius::ZERO
            };
            ui.painter().rect_filled(row_rect, corners, fill);
            if row_index > 0 {
                ui.painter().hline(row_rect.x_range(), y, line);
            }
            let mut x = outer.left();
            let cells: &[Inline] = if is_head { head } else { &rows[row_index - 1] };
            for (column, galley) in galleys.into_iter().enumerate() {
                let cell =
                    Rect::from_min_size(pos2(x, y), vec2(widths[column], *height)).shrink2(pad);
                let offset = match align[column] {
                    Column::Left => 0.0,
                    Column::Center => (cell.width() - galley.size().x) / 2.0,
                    Column::Right => cell.width() - galley.size().x,
                };
                let place = Rect::from_min_size(
                    pos2(cell.left() + offset.max(0.0), cell.top()),
                    vec2(galley.size().x.min(cell.width()), cell.height()),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(place)
                        .layout(Layout::top_down(Align::Min))
                        .id_salt(("cell", row_index, column)),
                    |ui| rich_galley(ui, draw, &cells[column], galley),
                );
                if column > 0 {
                    ui.painter().vline(x, row_rect.y_range(), line);
                }
                x += widths[column];
            }
            y += height;
        }
        ui.painter()
            .rect_stroke(outer, radius, line, egui::StrokeKind::Inside);
    };
    if width > available + 0.5 {
        egui::ScrollArea::horizontal()
            .id_salt("table")
            .auto_shrink([false, true])
            .show(ui, |ui| draw_table(ui, draw));
    } else {
        draw_table(ui, draw);
    }
}

fn images_view(ui: &mut egui::Ui, draw: &mut Draw, images: &[Image]) {
    let palette = draw.palette;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for (index, image) in images.iter().enumerate() {
            let office = draw
                .package
                .filter(|_| image.src.starts_with(crate::office::PICTURE_PREFIX));
            if let (Some(package), Some(size)) = (office, image.size) {
                office_picture(ui, draw, package, image, size);
                continue;
            }
            let local = match office {
                Some(package) => match package.picture(ui.ctx(), &image.src) {
                    crate::office::Picture::Ready(path) => Some(path),
                    crate::office::Picture::Pending => {
                        ui.allocate_space(vec2(ui.available_width().clamp(48.0, 240.0), 160.0));
                        continue;
                    }
                    crate::office::Picture::Missing => None,
                },
                None => local_image(draw.folder, &image.src),
            };
            match local {
                Some(path) => {
                    // An Office file's picture is decoded off the interface
                    // thread at the size it is drawn, as a chat's photo is.
                    let uri = if office.is_some() {
                        crate::image_cache::fit_uri_within(
                            ui.ctx(),
                            &path,
                            vec2(ui.available_width().max(48.0), 480.0),
                        )
                    } else {
                        format!("file://{}", path.display())
                    };
                    let response = ui.add(
                        egui::Image::new(uri)
                            .max_width(ui.available_width().max(48.0))
                            .max_height(480.0)
                            .corner_radius(CornerRadius::same(theme::RADIUS_SMALL))
                            .sense(Sense::click()),
                    );
                    let response = if image.alt.trim().is_empty() {
                        response
                    } else {
                        response.on_hover_text(&image.alt)
                    };
                    if response.clicked() {
                        draw.clicked =
                            Some(image.link.clone().unwrap_or_else(|| image.src.clone()));
                    }
                    if image.link.is_some() {
                        response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    }
                }
                None => {
                    // A picture from the web is never fetched, which would
                    // tell its server who reads the document: it is named,
                    // and a click opens it in the browser.
                    let label = if image.alt.trim().is_empty() {
                        image
                            .src
                            .rsplit('/')
                            .next()
                            .unwrap_or(&image.src)
                            .to_owned()
                    } else {
                        image.alt.clone()
                    };
                    let host = image
                        .src
                        .split("://")
                        .nth(1)
                        .and_then(|rest| rest.split('/').next())
                        .unwrap_or("");
                    let response = ui
                        .push_id(index, |ui| image_chip(ui, palette, &label, host))
                        .inner;
                    if response.clicked() {
                        draw.clicked =
                            Some(image.link.clone().unwrap_or_else(|| image.src.clone()));
                    }
                }
            }
        }
    });
}

/// An Office file's picture whose size the document gives: its room is
/// taken at once, so nothing moves as it arrives, and it is only copied out
/// and decoded once it comes near the screen. Until then, and while it
/// decodes, a soft tile stands in; one that cannot be drawn names itself.
fn office_picture(
    ui: &mut egui::Ui,
    draw: &mut Draw,
    package: &crate::office::Package,
    image: &Image,
    [width, height]: [f32; 2],
) {
    let palette = draw.palette;
    let zoom = draw.zoom;
    let room = vec2(ui.available_width().max(48.0), 480.0 * zoom);
    let natural = vec2(width * zoom, height * zoom);
    let scale = (room.x / natural.x).min(room.y / natural.y).min(1.0);
    let size = (natural * scale).max(vec2(8.0, 8.0)).round();
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let near = rect.expand2(vec2(0.0, AHEAD)).intersects(ui.clip_rect());
    if !near {
        return;
    }
    let radius = CornerRadius::same(theme::RADIUS_SMALL);
    ui.painter().rect_filled(
        rect,
        radius,
        palette.tint(if palette.dark { 0.06 } else { 0.05 }),
    );
    match package.picture(ui.ctx(), &image.src) {
        crate::office::Picture::Ready(path) => {
            let uri = crate::image_cache::fit_uri_within(ui.ctx(), &path, size);
            egui::Image::new(uri)
                .corner_radius(radius)
                .show_loading_spinner(false)
                .paint_at(ui, rect);
        }
        crate::office::Picture::Pending => {}
        crate::office::Picture::Missing => {
            let label = if image.alt.trim().is_empty() {
                image.src.rsplit('/').next().unwrap_or(&image.src)
            } else {
                image.alt.as_str()
            };
            ui.painter().with_clip_rect(rect.shrink(6.0)).text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                theme::regular(theme::TEXT_CAPTION),
                palette.secondary,
            );
        }
    }
    let response = if image.alt.trim().is_empty() {
        response
    } else {
        response.on_hover_text(&image.alt)
    };
    if response.clicked() {
        draw.clicked = Some(image.link.clone().unwrap_or_else(|| image.src.clone()));
    }
}

/// A picture that is not shown: its alt text and where it lives, in a pill.
fn image_chip(ui: &mut egui::Ui, palette: &Palette, label: &str, host: &str) -> egui::Response {
    let text = ui.painter().layout_no_wrap(
        label.to_owned(),
        theme::medium(theme::TEXT_CAPTION),
        palette.text,
    );
    let detail = ui.painter().layout_no_wrap(
        host.to_owned(),
        theme::regular(theme::TEXT_MICRO),
        palette.secondary,
    );
    let width = (14.0
        + 16.0
        + 6.0
        + text.size().x
        + if host.is_empty() {
            0.0
        } else {
            6.0 + detail.size().x
        }
        + 14.0)
        .min(ui.available_width().max(80.0));
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    let hover = theme::animate(
        ui.ctx(),
        response.id,
        response.hovered(),
        theme::MOTION_QUICK,
    );
    ui.painter()
        .rect_filled(rect, rect.height() / 2.0, palette.tint(0.06 + 0.05 * hover));
    ui.painter().rect_stroke(
        rect,
        rect.height() / 2.0,
        palette.glass_edge(),
        egui::StrokeKind::Inside,
    );
    let painter = ui.painter_at(rect.shrink2(vec2(8.0, 0.0)));
    let icon = Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), Vec2::splat(16.0));
    theme::paint_icon(ui, Icon::Image, icon, 15.0, palette.secondary);
    let x = icon.right() + 6.0;
    painter.galley(
        pos2(x, rect.center().y - text.size().y / 2.0),
        text.clone(),
        palette.text,
    );
    if !host.is_empty() {
        painter.galley(
            pos2(
                x + text.size().x + 6.0,
                rect.center().y - detail.size().y / 2.0,
            ),
            detail,
            palette.secondary,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A picture beside the document that exists, as an image the loaders read.
/// It is shown without a click, in a document anyone may have sent, so it is
/// never one named by a full path: on Windows a path such as
/// `\\host\share\a.png` would sign in to that host. Nor is it an SVG,
/// whose renderer opens whatever files the picture names.
fn local_image(folder: Option<&Path>, src: &str) -> Option<std::path::PathBuf> {
    if src.contains("://") {
        return None;
    }
    let name = src.split(['?', '#']).next().unwrap_or(src);
    let name = crate::markdown::percent_decode(name);
    if !crate::markdown::is_relative(&name) {
        return None;
    }
    let path = folder?.join(&name);
    let image = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
            )
        });
    (image && path.is_file()).then_some(path)
}

/// The source, line by line with numbers, in its colours. Only the lines on
/// screen are laid out.
fn source_view(
    ui: &mut egui::Ui,
    reader: &mut Reader,
    palette: &Palette,
    area: Rect,
    place: Place,
    id: egui::Id,
) {
    let rows = reader.lines.len();
    let header = place.header(area);
    let code = CODE * reader.zoom;
    let row = SOURCE_ROW * reader.zoom;
    let digits = rows.max(1).to_string().len() as f32;
    let char_width = ui
        .painter()
        .layout_no_wrap("0".into(), FontId::monospace(code), palette.text)
        .size()
        .x;
    let gutter = 20.0 + digits * char_width;
    let widest = reader
        .lines
        .iter()
        .map(|(range, _)| reader.source[range.clone()].chars().count())
        .max()
        .unwrap_or(0) as f32;
    let top_pad = header + 14.0;
    let content = vec2(
        (gutter + 18.0 + widest * char_width + 32.0).max(area.width()),
        top_pad + rows as f32 * row + 32.0,
    );
    let mut stage = ui.new_child(UiBuilder::new().max_rect(area));
    egui::ScrollArea::both()
        .id_salt(id.with("source"))
        .auto_shrink(false)
        .scroll_bar_rect(Rect::from_min_max(
            pos2(area.left(), area.top() + header),
            area.max,
        ))
        .show_viewport(&mut stage, |ui, viewport| {
            ui.set_min_size(content);
            let origin = ui.max_rect().min;
            // The numbers' strip, a shade off the page.
            ui.painter().rect_filled(
                Rect::from_min_size(
                    pos2(origin.x + viewport.left(), origin.y + viewport.top()),
                    vec2(gutter + 6.0, viewport.height()),
                ),
                0.0,
                palette.tint(0.03),
            );
            let first = ((viewport.top() - top_pad) / row).floor().max(0.0) as usize;
            let last = (((viewport.bottom() - top_pad) / row).ceil().max(0.0) as usize).min(rows);
            for index in first..last {
                let (range, spans) = &reader.lines[index];
                let y = origin.y + top_pad + index as f32 * row;
                ui.painter().text(
                    pos2(origin.x + viewport.left() + gutter - 6.0, y + row / 2.0),
                    egui::Align2::RIGHT_CENTER,
                    (index + 1).to_string(),
                    FontId::monospace(code - reader.zoom),
                    palette.dim,
                );
                let line = &reader.source[range.clone()];
                if line.is_empty() {
                    continue;
                }
                let galley = ui
                    .painter()
                    .layout_job(code_job(line, spans, palette, code, None));
                ui.painter().galley(
                    pos2(origin.x + gutter + 18.0, y + (row - galley.size().y) / 2.0),
                    galley,
                    palette.text,
                );
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_from_the_web_is_never_read_as_a_file() {
        assert_eq!(local_image(None, "https://example.com/a.png"), None);
        assert_eq!(
            local_image(Some(Path::new("/nowhere")), "missing.png"),
            None
        );
    }

    /// A received document shows its pictures without being asked, so only
    /// ones beside it count, and none that can open other files.
    #[test]
    fn a_picture_is_only_read_from_beside_the_document() {
        let root = tempfile::tempdir().unwrap();
        for name in ["a.png", "b c.png", "logo.svg"] {
            std::fs::write(root.path().join(name), b"x").unwrap();
        }
        let folder = Some(root.path());
        assert!(local_image(folder, "a.png").is_some());
        assert!(local_image(folder, "./b%20c.png").is_some());
        assert_eq!(local_image(folder, "logo.svg"), None);
        let full = root.path().join("a.png");
        assert_eq!(local_image(folder, &full.to_string_lossy()), None);
        assert_eq!(
            local_image(folder, &format!("file://{}", full.display())),
            None
        );
    }

    #[test]
    fn a_long_document_keeps_its_height_while_its_end_is_not_drawn() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("long.md");
        let text: String = (0..300)
            .map(|n| format!("Paragraph {n} with a few words in it.\n\n"))
            .collect();
        std::fs::write(&path, text).unwrap();
        let mut reader =
            Reader::open(path, "long.md".into(), "chat".into(), String::new()).unwrap();
        let ctx = egui::Context::default();
        let palette = Palette::dark();
        let mut heights = Vec::new();
        for frame in 0..8 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 700.0))),
                time: Some(f64::from(frame) / 60.0),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let area = ui.max_rect();
                reader_view(
                    ui,
                    &mut reader,
                    &palette,
                    crate::i18n::Locale::default(),
                    area,
                    Place::Card,
                    f64::from(frame) / 60.0,
                    egui::Id::new("reader"),
                    &mut Vec::new(),
                );
            });
            output.textures_delta.clear();
            heights.push(*reader.tops.last().unwrap());
        }
        assert_eq!(reader.tops.len(), reader.document.blocks.len() + 1);
        assert!(
            heights[2..].iter().all(|height| *height == heights[2]),
            "the height stays put once measured: {heights:?}"
        );
    }

    #[test]
    fn a_match_is_lit_without_losing_or_moving_a_character() {
        let palette = Palette::dark();
        let code = "let total = total + 1;";
        let spans = crate::markdown::highlight::highlight("rust", code);
        let mut job = code_job(code, &spans, &palette, CODE, None);
        let hits = search::find(code, "total");
        assert_eq!(hits, [4..9, 12..17]);
        mark(&mut job, &hits, Some(1));
        assert_eq!(job.text, code);
        let mut at = 0;
        for section in &job.sections {
            let (start, end): (usize, usize) = (
                section.byte_range.start.into(),
                section.byte_range.end.into(),
            );
            assert_eq!(start, at, "the sections follow one another");
            at = end;
        }
        assert_eq!(at, code.len());
        let lit = |range: std::ops::Range<usize>| {
            job.sections
                .iter()
                .find(|section| usize::from(section.byte_range.start) == range.start)
                .map(|section| section.format.background)
        };
        assert_eq!(lit(4..9), Some(super::super::pdf::HIT));
        assert_eq!(lit(12..17), Some(CURRENT_LIT));
    }

    #[test]
    fn code_keeps_every_character_once_coloured() {
        let palette = Palette::dark();
        let code = "fn main() {}";
        let spans = crate::markdown::highlight::highlight("rust", code);
        assert_eq!(code_job(code, &spans, &palette, CODE, None).text, code);
    }
}
