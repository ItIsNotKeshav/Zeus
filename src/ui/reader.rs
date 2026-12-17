//! The link reader's sheet: a link's article on frosted glass over the
//! window, its title set large, its text in a comfortable column, its
//! pictures loaded as they scroll near. It eases in and out like a dialog,
//! and a page that is not an article says so and offers the browser.

use std::ops::Range;
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, Sense, Stroke, UiBuilder, Vec2,
    pos2, vec2,
};

use crate::app::App;
use crate::model::Action;
use crate::reader::{Article, Block, Marker, Page, Reason, Span, State, Summary, Texture};
use crate::theme::{self, Icon, Palette};

const HEADER: f32 = 56.0;
/// The text column's widest.
const COLUMN: f32 = 640.0;
const BODY: f32 = 17.0;
const BODY_LINE: f32 = 27.0;
/// Pictures held before far-off ones are let go: at 1600 px wide, about
/// 120 MB of textures at most.
const KEPT_PICTURES: usize = 12;

fn id() -> egui::Id {
    egui::Id::new("link-reader")
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(view) = &app.reader else {
        return;
    };
    let url = view.current().to_owned();
    let can_go_back = view.stack.len() > 1;
    let changed = view.changed;
    let state = crate::reader::page(ctx, &url);
    let palette = app.palette;
    let locale = app.locale;
    let screen = ctx.content_rect();
    let width = (screen.width() - 48.0).clamp(280.0, 780.0);
    // As far from the window's bottom as from the caption strip on Windows.
    let margin = super::frame::strip_height(ctx).max(24.0);
    let height = (screen.height() - 2.0 * margin).clamp(240.0, 1100.0);
    let frame = Frame::new()
        .fill(palette.menu_glass())
        .stroke(Stroke::new(1.0, palette.outline))
        .corner_radius(CornerRadius::same(theme::RADIUS_DIALOG))
        .inner_margin(Margin::ZERO)
        .shadow(palette.modal_shadow());
    let layer = egui::LayerId::new(egui::Order::Foreground, id());
    let frost = super::widgets::Frost::reserve(ctx, layer, theme::RADIUS_DIALOG);
    let mut actions = Vec::new();
    let mut outline = None;
    let response = egui::Modal::new(id())
        .frame(frame)
        .backdrop_color(palette.shadow)
        .show(ctx, |ui| {
            let (sheet, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            outline = Some(sheet);
            header(
                ui,
                &palette,
                locale,
                sheet,
                &url,
                &state,
                can_go_back,
                &mut actions,
            );
            let body = Rect::from_min_max(pos2(sheet.left(), sheet.top() + HEADER), sheet.max);
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(body)
                    .layout(Layout::top_down(Align::Min)),
            );
            child.set_clip_rect(body.intersect(ui.clip_rect()));
            let Some(view) = app.reader.as_mut() else {
                return;
            };
            content(
                &mut child,
                view,
                &palette,
                locale,
                &url,
                &state,
                changed,
                &mut actions,
            );
        });
    if let Some(outline) = outline {
        frost.place(outline);
        super::closing::surface(ctx, layer, outline.center(), theme::MOTION_PANEL);
    }
    // Back by keys, as in a browser.
    let back = ctx.input_mut(|input| {
        input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft)
            || input.consume_shortcut(&egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::OpenBracket,
            ))
    });
    if back && can_go_back {
        actions.push(Action::ReaderBack);
    }
    if response.should_close() {
        actions.push(Action::CloseReader);
    }
    app.actions.extend(actions);
}

#[allow(clippy::too_many_arguments)]
fn header(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: crate::i18n::Locale,
    sheet: Rect,
    url: &str,
    state: &State,
    can_go_back: bool,
    actions: &mut Vec<Action>,
) {
    let rect = Rect::from_min_max(sheet.min, pos2(sheet.right(), sheet.top() + HEADER));
    ui.painter()
        .hline(rect.x_range(), rect.bottom() - 0.5, palette.glass_edge());
    let gettext = |text| crate::i18n::gettext(locale, text);
    let mut bar = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(theme::SPACE_M, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    if theme::icon_button(
        &mut bar,
        Icon::X,
        18.0,
        palette.secondary,
        palette.text,
        &gettext("Close (Esc)"),
    )
    .clicked()
    {
        actions.push(Action::CloseReader);
    }
    if theme::icon_button(
        &mut bar,
        Icon::ExternalLink,
        18.0,
        palette.secondary,
        palette.text,
        &gettext("Open in browser"),
    )
    .clicked()
    {
        actions.push(Action::OpenUrl(url.to_owned()));
    }
    if theme::icon_button(
        &mut bar,
        Icon::Copy,
        18.0,
        palette.secondary,
        palette.text,
        &gettext("Copy link"),
    )
    .clicked()
    {
        actions.push(Action::CopyText(url.to_owned()));
    }
    bar.with_layout(Layout::left_to_right(Align::Center), |ui| {
        if can_go_back
            && theme::icon_button(
                ui,
                Icon::ChevronLeft,
                20.0,
                palette.secondary,
                palette.text,
                &gettext("Back"),
            )
            .clicked()
        {
            actions.push(Action::ReaderBack);
        }
        let site = match state {
            State::Ready(page) => match &**page {
                Page::Article(article) => article.site.clone(),
                Page::Unreadable { summary, .. } => summary.site.clone().unwrap_or_default(),
                Page::Picture(_) => String::new(),
            },
            State::Loading => String::new(),
        };
        let host = crate::reader::host(url);
        let (title, detail) = if site.is_empty() || site.eq_ignore_ascii_case(&host) {
            (host, gettext("Reader").into_owned())
        } else {
            (site, host)
        };
        let text = ui.available_width();
        ui.add_space(if can_go_back { 0.0 } else { theme::SPACE_XS });
        ui.allocate_ui_with_layout(vec2(text, 34.0), Layout::top_down(Align::Min), |ui| {
            ui.set_max_width(text);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(title)
                        .font(theme::semibold(theme::TEXT_BODY))
                        .color(palette.text),
                )
                .truncate()
                .selectable(false),
            );
            ui.add(
                egui::Label::new(
                    egui::RichText::new(detail)
                        .font(theme::regular(theme::TEXT_CAPTION))
                        .color(palette.secondary),
                )
                .truncate()
                .selectable(false),
            );
        });
    });
}

/// How far the page has faded in, from when it was ready to read.
fn arrival(ui: &egui::Ui, url: &str, ready: bool, changed: f64) -> f32 {
    if crate::motion::reduced(ui.ctx()) {
        return 1.0;
    }
    let key = id().with(("ready", url));
    let now = ui.input(|input| input.time);
    if !ready {
        ui.ctx().data_mut(|data| data.remove::<f64>(key));
        return 0.0;
    }
    let since = ui.ctx().data_mut(|data| {
        *data.get_temp_mut_or_insert_with(key, || {
            // Ready long before it was looked at (a demo): already in.
            if now - changed > 1.0 {
                changed
            } else {
                now.max(changed)
            }
        })
    });
    let t = ((now - since) as f32 / theme::MOTION_PANEL).clamp(0.0, 1.0);
    if t < 1.0 {
        ui.ctx().request_repaint();
    }
    theme::ease_out(t)
}

#[allow(clippy::too_many_arguments)]
fn content(
    ui: &mut egui::Ui,
    view: &mut crate::reader::ReaderView,
    palette: &Palette,
    locale: crate::i18n::Locale,
    url: &str,
    state: &State,
    changed: f64,
    actions: &mut Vec<Action>,
) {
    let page = match state {
        State::Ready(page) => Some(page.clone()),
        State::Loading => None,
    };
    let shown = arrival(ui, url, page.is_some(), changed);
    let area = ui.max_rect();
    let column = (area.width() - 2.0 * theme::SPACE_XXL).clamp(200.0, COLUMN);
    let side = ((area.width() - column) / 2.0).max(0.0);
    egui::ScrollArea::vertical()
        .id_salt(("link-reader", url))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(theme::SPACE_SECTION);
            ui.horizontal(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(column);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    match &page {
                        None => skeleton(ui, palette, column),
                        Some(page) => {
                            ui.multiply_opacity(shown);
                            match &**page {
                                Page::Article(article) => article_view(
                                    ui, view, palette, locale, url, article, column, actions,
                                ),
                                Page::Picture(src) => {
                                    picture(ui, view, palette, src, column, true);
                                }
                                Page::Unreadable { reason, summary } => unreadable(
                                    ui, view, palette, locale, url, reason, summary, column,
                                    actions,
                                ),
                            }
                        }
                    }
                });
            });
            ui.add_space(theme::SPACE_MAJOR);
        });
    // The text fades under the header's edge instead of being cut.
    super::widgets::fade_top(
        ui,
        Rect::from_min_size(area.min, vec2(area.width(), 14.0)),
        14.0,
        palette.menu_glass(),
    );
    super::widgets::fade_bottom(ui, area, 18.0, palette.menu_glass());
}

/// Grey bars where the title, byline and paragraphs will be, breathing
/// gently while the page loads.
fn skeleton(ui: &mut egui::Ui, palette: &Palette, column: f32) {
    let pulse = if crate::motion::reduced(ui.ctx()) {
        1.0
    } else {
        crate::motion::request_loop_frame(ui.ctx());
        let t = ui.input(|input| input.time) as f32;
        0.75 + 0.25 * (t * std::f32::consts::TAU / 1.6).sin()
    };
    let fill = palette.text.gamma_multiply(0.07 * pulse);
    let bar = |ui: &mut egui::Ui, width: f32, height: f32, gap: f32| {
        let (rect, _) = ui.allocate_exact_size(vec2(column, height), Sense::hover());
        ui.painter().rect_filled(
            Rect::from_min_size(rect.min, vec2(width, height)),
            CornerRadius::same(theme::RADIUS_SMALL),
            fill,
        );
        ui.add_space(gap);
    };
    bar(ui, column * 0.3, 12.0, theme::SPACE_L);
    bar(ui, column * 0.92, 28.0, theme::SPACE_S);
    bar(ui, column * 0.6, 28.0, theme::SPACE_L);
    bar(ui, column * 0.4, 14.0, theme::SPACE_XXL);
    let (rect, _) = ui.allocate_exact_size(vec2(column, column * 0.5), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS), fill);
    ui.add_space(theme::SPACE_XXL);
    for paragraph in 0..3 {
        for line in 0..4 {
            let width = if line == 3 {
                0.55 + 0.1 * paragraph as f32
            } else {
                1.0
            };
            bar(ui, column * width, 14.0, 13.0);
        }
        ui.add_space(theme::SPACE_M);
    }
}

#[allow(clippy::too_many_arguments)]
fn article_view(
    ui: &mut egui::Ui,
    view: &mut crate::reader::ReaderView,
    palette: &Palette,
    locale: crate::i18n::Locale,
    url: &str,
    article: &Article,
    column: f32,
    actions: &mut Vec<Action>,
) {
    let gettext = |text| crate::i18n::gettext(locale, text);
    // Where it comes from and when.
    let mut above = article.site.to_uppercase();
    if let Some(date) = &article.published {
        if !above.is_empty() {
            above.push_str("  ·  ");
        }
        above.push_str(date);
    }
    if !above.is_empty() {
        plain(
            ui,
            &above,
            theme::semibold(theme::TEXT_CAPTION),
            palette.secondary,
            column,
        );
        ui.add_space(theme::SPACE_M);
    }
    plain(
        ui,
        &article.title,
        theme::display(30.0),
        palette.text,
        column,
    );
    ui.add_space(theme::SPACE_M);
    let minutes =
        gettext("{minutes} min read").replace("{minutes}", &article.minutes().to_string());
    let below = match &article.byline {
        Some(byline) => format!("{byline}  ·  {minutes}"),
        None => minutes,
    };
    plain(
        ui,
        &below,
        theme::regular(theme::TEXT_BODY),
        palette.secondary,
        column,
    );
    ui.add_space(theme::SPACE_XXL);
    if let Some(lead) = &article.lead_image {
        picture(ui, view, palette, lead, column, false);
    }
    for block in &article.blocks {
        match block {
            Block::Heading { level, text } => {
                ui.add_space(theme::SPACE_S);
                let size = match level {
                    1 | 2 => 23.0,
                    3 => 20.0,
                    _ => 18.0,
                };
                plain(ui, text, theme::semibold(size), palette.text, column);
                ui.add_space(theme::SPACE_M);
            }
            Block::Paragraph(spans) => {
                rich(
                    ui, palette, article, spans, column, 0.0, None, false, actions,
                );
                ui.add_space(theme::SPACE_L);
            }
            Block::Quote(spans) => {
                let top = ui.cursor().top();
                rich(
                    ui,
                    palette,
                    article,
                    spans,
                    column,
                    theme::SPACE_L,
                    None,
                    true,
                    actions,
                );
                let bottom = ui.min_rect().bottom();
                let x = ui.min_rect().left() + 1.5;
                ui.painter().line_segment(
                    [pos2(x, top + 2.0), pos2(x, bottom - 2.0)],
                    Stroke::new(3.0, palette.accent.gamma_multiply(0.7)),
                );
                ui.add_space(theme::SPACE_L);
            }
            Block::Item {
                marker,
                depth,
                spans,
            } => {
                let indent = theme::SPACE_XL * (f32::from(*depth) + 1.0);
                let marker = match marker {
                    Marker::Bullet => "•".to_owned(),
                    Marker::Number(n) => format!("{n}."),
                };
                rich(
                    ui,
                    palette,
                    article,
                    spans,
                    column,
                    indent,
                    Some(&marker),
                    false,
                    actions,
                );
                ui.add_space(theme::SPACE_S);
            }
            Block::Code(text) => {
                Frame::new()
                    .fill(palette.text.gamma_multiply(0.06))
                    .corner_radius(CornerRadius::same(theme::RADIUS_CONTROL))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(column - 28.0);
                        plain(
                            ui,
                            text,
                            egui::FontId::monospace(14.0),
                            palette.text,
                            column - 28.0,
                        );
                    });
                ui.add_space(theme::SPACE_L);
            }
            Block::Image { src, caption, .. } => {
                if picture(ui, view, palette, src, column, false)
                    && let Some(caption) = caption.as_deref().filter(|c| !c.is_empty())
                {
                    ui.add_space(-theme::SPACE_M);
                    plain(
                        ui,
                        caption,
                        theme::regular(theme::TEXT_CAPTION),
                        palette.secondary,
                        column,
                    );
                    ui.add_space(theme::SPACE_XL);
                }
            }
            Block::Caption(text) => {
                plain(
                    ui,
                    text,
                    theme::regular(theme::TEXT_CAPTION),
                    palette.secondary,
                    column,
                );
                ui.add_space(theme::SPACE_L);
            }
            Block::Rule => {
                ui.add_space(theme::SPACE_S);
                let (rect, _) = ui.allocate_exact_size(vec2(column, 1.0), Sense::hover());
                let middle = rect.center().x;
                ui.painter().hline(
                    (middle - column * 0.15)..=(middle + column * 0.15),
                    rect.center().y,
                    Stroke::new(1.0, palette.outline),
                );
                ui.add_space(theme::SPACE_XL);
            }
        }
    }
    ui.add_space(theme::SPACE_XL);
    let (rect, _) = ui.allocate_exact_size(vec2(column, 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, palette.outline),
    );
    ui.add_space(theme::SPACE_L);
    ui.horizontal(|ui| {
        if theme::pill_button(ui, palette, &gettext("Open original"), false).clicked() {
            actions.push(Action::OpenUrl(url.to_owned()));
        }
    });
}

fn plain(ui: &mut egui::Ui, text: &str, font: egui::FontId, color: Color32, width: f32) {
    ui.add(
        egui::Label::new(egui::RichText::new(text).font(font).color(color))
            .wrap()
            .selectable(true),
    );
    let _ = width;
}

/// A paragraph of styled runs, its links clickable and its text selectable.
#[allow(clippy::too_many_arguments)]
fn rich(
    ui: &mut egui::Ui,
    palette: &Palette,
    article: &Article,
    spans: &[Span],
    column: f32,
    indent: f32,
    marker: Option<&str>,
    quote: bool,
    actions: &mut Vec<Action>,
) {
    let mut job = LayoutJob::default();
    job.wrap.max_width = column - indent;
    let mut links: Vec<(Range<usize>, u32)> = Vec::new();
    let mut chars = 0;
    for span in spans {
        let font = if span.style.code {
            egui::FontId::monospace(BODY - 2.0)
        } else if span.style.bold {
            theme::semibold(BODY)
        } else {
            theme::regular(BODY)
        };
        let mut format = TextFormat {
            font_id: font,
            color: if quote {
                palette.secondary
            } else {
                palette.text
            },
            line_height: Some(BODY_LINE),
            italics: span.style.italic || quote,
            ..TextFormat::default()
        };
        if span.style.code {
            format.background = palette.text.gamma_multiply(0.07);
        }
        if let Some(link) = span.link {
            format.color = palette.link;
            format.underline = Stroke::new(1.0, palette.link.gamma_multiply(0.45));
            let count = span.text.chars().count();
            links.push((chars..chars + count, link));
        }
        chars += span.text.chars().count();
        job.append(&span.text, 0.0, format);
    }
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let size = vec2(column, galley.size().y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let pos = rect.min + vec2(indent, 0.0);
    if let Some(marker) = marker {
        let mark =
            ui.painter()
                .layout_no_wrap(marker.to_owned(), theme::regular(BODY), palette.secondary);
        let at = pos2(
            pos.x - mark.size().x - theme::SPACE_S,
            pos.y + (BODY_LINE - mark.size().y) / 2.0,
        );
        ui.painter().galley(at, mark, palette.secondary);
    }
    let hovered_link = response.hover_pos().and_then(|hover| {
        let local = hover - pos;
        if !galley.rect.contains(local.to_pos2()) {
            return None;
        }
        let index = galley.cursor_from_pos(local).index.0;
        links
            .iter()
            .find(|(range, _)| range.contains(&index))
            .map(|(_, link)| *link)
    });
    if let Some(link) = hovered_link.and_then(|i| article.links.get(i as usize)) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if response.clicked() {
            actions.push(Action::ReaderFollow(link.clone()));
        }
        response.clone().on_hover_text_at_pointer(link);
    }
    egui::text_selection::LabelSelectionState::label_text_selection(
        ui,
        &response,
        pos,
        Arc::clone(&galley),
        palette.text,
        Stroke::NONE,
    );
}

/// A picture of the page, fetched when it scrolls near and drawn as wide
/// as the column allows. Gives whether it is shown (or on its way).
fn picture(
    ui: &mut egui::Ui,
    view: &mut crate::reader::ReaderView,
    palette: &Palette,
    src: &str,
    column: f32,
    alone: bool,
) -> bool {
    let ppp = ui.pixels_per_point();
    let size = match view.textures.get(src) {
        Some(Texture::Failed) => {
            if alone {
                ui.label(
                    egui::RichText::new("This picture could not be shown.")
                        .color(palette.secondary),
                );
            }
            return false;
        }
        Some(Texture::Ready(texture)) => {
            let natural = texture.size_vec2() / ppp.max(1.0);
            let width = natural.x.min(column).max(1.0);
            vec2(width, natural.y * width / natural.x.max(1.0))
        }
        None => vec2(column, (column * 9.0 / 16.0).round()),
    };
    let (rect, _) = ui.allocate_exact_size(vec2(column, size.y), Sense::hover());
    let rect = Rect::from_min_size(
        pos2(rect.left() + (column - size.x) / 2.0, rect.top()),
        size,
    );
    match view.textures.get(src) {
        // A long article keeps only the pictures near the view once it holds
        // many: one far away is let go and fetched again if it comes back.
        Some(Texture::Ready(_))
            if view.textures.len() > KEPT_PICTURES && !ui.is_rect_visible(rect.expand(2000.0)) =>
        {
            view.textures.remove(src);
        }
        Some(Texture::Ready(texture)) => {
            egui::Image::new((texture.id(), size))
                .corner_radius(CornerRadius::same(theme::RADIUS))
                .paint_at(ui, rect);
        }
        _ => {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(theme::RADIUS),
                palette.text.gamma_multiply(0.06),
            );
            // Asked for only once it is near the view.
            if ui.is_rect_visible(rect.expand(600.0)) {
                match crate::reader::picture(ui.ctx(), src) {
                    crate::reader::Picture::Ready(image) => {
                        let texture = ui.ctx().load_texture(
                            format!("reader:{src}"),
                            image,
                            egui::TextureOptions::LINEAR,
                        );
                        view.textures
                            .insert(src.to_owned(), Texture::Ready(texture));
                        ui.ctx().request_repaint();
                    }
                    crate::reader::Picture::Failed => {
                        view.textures.insert(src.to_owned(), Texture::Failed);
                    }
                    crate::reader::Picture::Loading => {}
                }
            }
        }
    }
    ui.add_space(theme::SPACE_XL);
    true
}

#[allow(clippy::too_many_arguments)]
fn unreadable(
    ui: &mut egui::Ui,
    view: &mut crate::reader::ReaderView,
    palette: &Palette,
    locale: crate::i18n::Locale,
    url: &str,
    reason: &Reason,
    summary: &Summary,
    column: f32,
    actions: &mut Vec<Action>,
) {
    let gettext = |text| crate::i18n::gettext(locale, text).into_owned();
    let (icon, headline, detail) = match reason {
        Reason::NoArticle => (
            Icon::FileText,
            gettext("No article to show"),
            gettext("This page needs a full browser to show what it has."),
        ),
        Reason::File(kind) => (
            Icon::Download,
            gettext("This link is a file"),
            format!(
                "{} {}",
                gettext("Zeus doesn't open this kind of file in the reader:"),
                kind.to_lowercase()
            ),
        ),
        Reason::NotPublic => (
            Icon::Shield,
            gettext("Not opened in the reader"),
            gettext("The address is on your own network, so Zeus doesn't fetch it for you."),
        ),
        Reason::NotWeb => (
            Icon::Link,
            gettext("Not a web page"),
            gettext("The reader only opens web addresses."),
        ),
        Reason::TimedOut => (
            Icon::Clock,
            gettext("The page took too long"),
            gettext("The site didn't answer in time."),
        ),
        Reason::Status(code) => (
            Icon::CircleAlert,
            gettext("The site refused"),
            format!("{} {code}.", gettext("It answered with error")),
        ),
        Reason::TooLarge => (
            Icon::FileText,
            gettext("The page is too large"),
            gettext("Open it in your browser to read all of it."),
        ),
        Reason::Unreachable => (
            Icon::WifiOff,
            gettext("Couldn't reach the site"),
            gettext("Check your connection, or open it in your browser."),
        ),
    };
    ui.add_space(theme::SPACE_XL);
    // What the page says about itself, as a card, when it says anything.
    let has_summary = summary.title.is_some() || summary.description.is_some();
    if has_summary {
        Frame::new()
            .fill(palette.text.gamma_multiply(0.04))
            .stroke(Stroke::new(1.0, palette.outline))
            .corner_radius(CornerRadius::same(theme::RADIUS_CARD))
            .inner_margin(Margin::same(theme::SPACE_L as i8))
            .show(ui, |ui| {
                let inner = column - 2.0 * theme::SPACE_L;
                ui.set_width(inner);
                if let Some(image) = &summary.image {
                    picture(ui, view, palette, image, inner, false);
                }
                if let Some(site) = &summary.site {
                    plain(
                        ui,
                        &site.to_uppercase(),
                        theme::semibold(theme::TEXT_CAPTION),
                        palette.secondary,
                        inner,
                    );
                    ui.add_space(theme::SPACE_S);
                }
                if let Some(title) = &summary.title {
                    plain(
                        ui,
                        title,
                        theme::display(theme::TEXT_DISPLAY),
                        palette.text,
                        inner,
                    );
                    ui.add_space(theme::SPACE_S);
                }
                if let Some(description) = &summary.description {
                    plain(
                        ui,
                        description,
                        theme::regular(theme::TEXT_BODY + 1.0),
                        palette.secondary,
                        inner,
                    );
                }
            });
        ui.add_space(theme::SPACE_XXL);
    }
    ui.vertical_centered(|ui| {
        if !has_summary {
            ui.add_space(theme::SPACE_MAJOR);
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
            theme::paint_icon(ui, icon, rect, 32.0, palette.secondary);
            ui.add_space(theme::SPACE_L);
        }
        ui.label(
            egui::RichText::new(headline)
                .font(theme::semibold(theme::TEXT_SECTION))
                .color(palette.text),
        );
        ui.add_space(theme::SPACE_XS);
        ui.label(
            egui::RichText::new(detail)
                .font(theme::regular(theme::TEXT_BODY))
                .color(palette.secondary),
        );
        ui.add_space(theme::SPACE_XL);
        if theme::pill_button(ui, palette, &gettext("Open in browser"), true).clicked() {
            actions.push(Action::OpenUrl(url.to_owned()));
        }
    });
}
