//! Markdown documents from a chat: read once, parsed into blocks for the
//! reader (see `ui::markdown`), and kept as highlighted lines for its source
//! view. Parsing is pulldown-cmark's, with GitHub's extensions: tables, task
//! lists, strikethrough, footnotes, alerts (`> [!NOTE]`), heading ids,
//! definition lists, math spans and front matter. Nothing here touches the
//! network: an image from the web is named, never fetched.

use std::ops::Range;
use std::path::{Path, PathBuf};

use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd,
};

use crate::model::ChatId;

pub mod highlight;
pub mod search;

pub use highlight::Token;

/// Larger files open in their default app: the reader lays out every block
/// once to measure it.
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// Whether a document named `name`, sent as `mime`, reads as Markdown.
pub fn is_markdown(name: &str, mime: &str) -> bool {
    let mime = mime.to_ascii_lowercase();
    if mime == "text/markdown" || mime == "text/x-markdown" {
        return true;
    }
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "md" | "markdown" | "mdown" | "mkd" | "mkdn" | "mdwn" | "mdx"
            )
        })
}

/// A run of styled text, as one block lays it out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inline {
    pub text: String,
    /// Byte ranges of `text` with their style, in order and without gaps.
    pub runs: Vec<Run>,
    /// Link targets, which runs name by index.
    pub links: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub range: Range<usize>,
    pub style: Style,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub strong: bool,
    pub emphasis: bool,
    pub strike: bool,
    pub code: bool,
    pub math: bool,
    pub keyboard: bool,
    /// A footnote reference: drawn small and raised.
    pub note: bool,
    pub link: Option<usize>,
}

impl Inline {
    pub(crate) fn push(&mut self, text: &str, style: &Style) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        let end = self.text.len();
        match self.runs.last_mut() {
            Some(last) if last.style == *style && last.range.end == start => last.range.end = end,
            _ => self.runs.push(Run {
                range: start..end,
                style: style.clone(),
            }),
        }
    }

    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// The link under byte `at`, if any.
    pub fn link_at(&self, at: usize) -> Option<&str> {
        self.runs
            .iter()
            .find(|run| run.range.contains(&at))
            .and_then(|run| run.style.link)
            .and_then(|index| self.links.get(index))
            .map(String::as_str)
    }

    /// Adds `other` at the end, its runs and links kept.
    pub(crate) fn append(&mut self, other: Inline) {
        let shift = self.text.len();
        let links = self.links.len();
        self.text.push_str(&other.text);
        self.links.extend(other.links);
        for mut run in other.runs {
            run.range = run.range.start + shift..run.range.end + shift;
            if let Some(link) = run.style.link.as_mut() {
                *link += links;
            }
            match self.runs.last_mut() {
                Some(last) if last.style == run.style && last.range.end == run.range.start => {
                    last.range.end = run.range.end;
                }
                _ => self.runs.push(run),
            }
        }
    }

    /// Drops the whitespace a line break or a tag left at either end.
    pub(crate) fn trimmed(mut self) -> Self {
        let end = self.text.trim_end().len();
        self.text.truncate(end);
        self.runs.retain_mut(|run| {
            run.range.end = run.range.end.min(end);
            run.range.start < run.range.end
        });
        let start = self.text.len() - self.text.trim_start().len();
        if start > 0 {
            self.text.drain(..start);
            self.runs.retain_mut(|run| {
                run.range.start = run.range.start.saturating_sub(start);
                run.range.end = run.range.end.saturating_sub(start);
                run.range.start < run.range.end
            });
        }
        self
    }
}

/// GitHub's alert kinds, from a quote that starts `[!NOTE]` and the like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl Alert {
    pub fn label(self) -> &'static str {
        match self {
            Self::Note => "Note",
            Self::Tip => "Tip",
            Self::Important => "Important",
            Self::Warning => "Warning",
            Self::Caution => "Caution",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub src: String,
    pub alt: String,
    /// Where a click on it leads, when the image sits in a link (a badge).
    pub link: Option<String>,
    /// Its width and height in points, when the document says (an Office
    /// file does), so its room is kept before it is decoded.
    pub size: Option<[f32; 2]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// A task list item's box, ticked or not.
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading {
        level: u8,
        text: Inline,
        anchor: String,
    },
    Paragraph(Inline),
    Code {
        lang: String,
        text: String,
    },
    /// A display formula, shown as its TeX.
    Math(String),
    Quote {
        alert: Option<Alert>,
        blocks: Vec<Block>,
    },
    List {
        start: Option<u64>,
        items: Vec<Item>,
    },
    Table {
        align: Vec<Align>,
        head: Vec<Inline>,
        rows: Vec<Vec<Inline>>,
    },
    Rule,
    /// Images on a line of their own, side by side.
    Images(Vec<Image>),
    /// A definition's body, indented under its term.
    Indent(Vec<Block>),
    Footnote {
        anchor: String,
        number: usize,
        blocks: Vec<Block>,
    },
    /// A spreadsheet's sheet, drawn as a grid one screenful at a time.
    Sheet(std::sync::Arc<crate::office::Sheet>),
}

/// A parsed document: its blocks, and where each anchor (a heading's id, a
/// footnote) leads among the top-level blocks.
#[derive(Clone, Debug, Default)]
pub struct Document {
    pub blocks: Vec<Block>,
    pub anchors: Vec<(String, usize)>,
}

impl Document {
    pub fn anchor(&self, name: &str) -> Option<usize> {
        let name = name.trim_start_matches('#');
        let lower = name.to_lowercase();
        self.anchors
            .iter()
            .find(|(anchor, _)| *anchor == name || *anchor == lower)
            .map(|(_, index)| *index)
    }
}

/// Parses `source` into blocks.
pub fn parse(source: &str) -> Document {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
        | Options::ENABLE_MATH
        | Options::ENABLE_GFM
        | Options::ENABLE_DEFINITION_LIST;
    let mut builder = Builder::default();
    for event in Parser::new_ext(source, options) {
        builder.event(event);
    }
    builder.finish()
}

enum Container {
    Quote {
        alert: Option<Alert>,
        blocks: Vec<Block>,
    },
    List {
        start: Option<u64>,
        items: Vec<Item>,
    },
    Item {
        task: Option<bool>,
        blocks: Vec<Block>,
    },
    Footnote {
        label: String,
        blocks: Vec<Block>,
    },
    Indent(Vec<Block>),
}

#[derive(Default)]
struct Table {
    align: Vec<Align>,
    head: Vec<Inline>,
    rows: Vec<Vec<Inline>>,
    in_head: bool,
}

#[derive(Default)]
struct Builder {
    root: Vec<Block>,
    stack: Vec<Container>,
    inline: Option<Inline>,
    style: Style,
    /// What a raw block (code, HTML, front matter) has collected so far.
    raw: Option<(Raw, String)>,
    heading: Option<(u8, Option<String>)>,
    table: Option<Table>,
    /// An image being read: its target, and its alt text so far.
    image: Option<(String, String)>,
    /// Images met in the paragraph being read, with whether text came too.
    images: Vec<Image>,
    /// Link targets entered and not yet left.
    links: Vec<String>,
    footnotes: Vec<(String, Vec<Block>)>,
    numbers: Vec<String>,
    slugs: Vec<String>,
    anchors: Vec<(String, usize)>,
}

#[derive(Clone, PartialEq)]
enum Raw {
    Code(String),
    Html,
    Metadata,
}

impl Builder {
    fn event(&mut self, event: Event<'_>) {
        if let Some((kind, buffer)) = &mut self.raw {
            match event {
                Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                    buffer.push_str(&text);
                    return;
                }
                Event::End(TagEnd::CodeBlock) if matches!(kind, Raw::Code(_)) => {}
                Event::End(TagEnd::HtmlBlock) if *kind == Raw::Html => {}
                Event::End(TagEnd::MetadataBlock(_)) if *kind == Raw::Metadata => {}
                _ => return,
            }
        }
        if let Some((_, alt)) = &mut self.image {
            match event {
                Event::Text(text) | Event::Code(text) => {
                    alt.push_str(&text);
                    return;
                }
                Event::End(TagEnd::Image) => {}
                _ => return,
            }
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.text(&text),
            Event::Code(text) => {
                let style = Style {
                    code: true,
                    ..self.style.clone()
                };
                self.inline().push(&text, &style);
            }
            Event::InlineMath(text) => {
                let style = Style {
                    math: true,
                    ..self.style.clone()
                };
                self.inline().push(&text, &style);
            }
            Event::DisplayMath(text) => {
                self.flush();
                self.block(Block::Math(text.trim().to_owned()));
            }
            Event::Html(html) => {
                // A lone HTML line inside a list item or quote.
                self.inline_html(&html);
            }
            Event::InlineHtml(html) => self.inline_html(&html),
            Event::FootnoteReference(label) => {
                let number = self.number(&label);
                let style = Style {
                    note: true,
                    link: Some(self.link_index(format!("#fn-{}", slug_of(&label)))),
                    ..self.style.clone()
                };
                self.inline().push(&number.to_string(), &style);
            }
            Event::SoftBreak => {
                let style = self.style.clone();
                self.inline().push(" ", &style);
            }
            Event::HardBreak => {
                let style = self.style.clone();
                self.inline().push("\n", &style);
            }
            Event::Rule => {
                self.flush();
                self.block(Block::Rule);
            }
            Event::TaskListMarker(done) => {
                if let Some(Container::Item { task, .. }) = self.stack.last_mut() {
                    *task = Some(done);
                }
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => self.flush(),
            Tag::Heading { level, id, .. } => {
                self.flush();
                let level = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                };
                self.heading = Some((level, id.map(|id| id.to_string())));
            }
            Tag::BlockQuote(kind) => {
                self.flush();
                self.stack.push(Container::Quote {
                    alert: kind.map(|kind| match kind {
                        BlockQuoteKind::Note => Alert::Note,
                        BlockQuoteKind::Tip => Alert::Tip,
                        BlockQuoteKind::Important => Alert::Important,
                        BlockQuoteKind::Warning => Alert::Warning,
                        BlockQuoteKind::Caution => Alert::Caution,
                    }),
                    blocks: Vec::new(),
                });
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split(|c: char| c.is_whitespace() || c == ',' || c == '{')
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.raw = Some((Raw::Code(lang), String::new()));
            }
            Tag::HtmlBlock => {
                self.flush();
                self.raw = Some((Raw::Html, String::new()));
            }
            Tag::MetadataBlock(_) => {
                self.flush();
                self.raw = Some((Raw::Metadata, String::new()));
            }
            Tag::List(start) => {
                self.flush();
                self.stack.push(Container::List {
                    start,
                    items: Vec::new(),
                });
            }
            Tag::Item => {
                self.flush();
                self.stack.push(Container::Item {
                    task: None,
                    blocks: Vec::new(),
                });
            }
            Tag::FootnoteDefinition(label) => {
                self.flush();
                self.number(&label);
                self.stack.push(Container::Footnote {
                    label: label.to_string(),
                    blocks: Vec::new(),
                });
            }
            Tag::DefinitionList => self.flush(),
            Tag::DefinitionListTitle => {
                self.flush();
                self.style.strong = true;
            }
            Tag::DefinitionListDefinition => {
                self.flush();
                self.stack.push(Container::Indent(Vec::new()));
            }
            Tag::Table(align) => {
                self.flush();
                self.table = Some(Table {
                    align: align
                        .into_iter()
                        .map(|align| match align {
                            Alignment::Center => Align::Center,
                            Alignment::Right => Align::Right,
                            Alignment::Left | Alignment::None => Align::Left,
                        })
                        .collect(),
                    ..Table::default()
                });
            }
            Tag::TableHead => {
                if let Some(table) = &mut self.table {
                    table.in_head = true;
                }
            }
            Tag::TableRow => {
                if let Some(table) = &mut self.table {
                    table.rows.push(Vec::new());
                }
            }
            Tag::TableCell => self.inline = Some(Inline::default()),
            Tag::Emphasis => self.style.emphasis = true,
            Tag::Strong => self.style.strong = true,
            Tag::Strikethrough => self.style.strike = true,
            Tag::Superscript | Tag::Subscript => {}
            Tag::Link { dest_url, .. } => {
                self.links.push(dest_url.to_string());
                let index = self.link_index(dest_url.to_string());
                self.style.link = Some(index);
            }
            Tag::Image { dest_url, .. } => {
                self.image = Some((dest_url.to_string(), String::new()));
            }
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.flush(),
            TagEnd::Heading(_) => {
                let text = self.inline.take().unwrap_or_default().trimmed();
                let (level, id) = self.heading.take().unwrap_or((1, None));
                let anchor = self.slug(id.unwrap_or_else(|| slug_of(&text.text)));
                if self.stack.is_empty() {
                    self.anchors.push((anchor.clone(), self.root.len()));
                }
                self.images.clear();
                self.block(Block::Heading {
                    level,
                    text,
                    anchor,
                });
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                if let Some(Container::Quote { alert, blocks }) = self.stack.pop() {
                    self.block(Block::Quote { alert, blocks });
                }
            }
            TagEnd::CodeBlock => {
                if let Some((Raw::Code(lang), mut text)) = self.raw.take() {
                    if text.ends_with('\n') {
                        text.pop();
                    }
                    self.block(Block::Code { lang, text });
                }
            }
            TagEnd::HtmlBlock => {
                if let Some((_, html)) = self.raw.take() {
                    self.html_block(&html);
                }
            }
            TagEnd::MetadataBlock(_) => {
                if let Some((_, text)) = self.raw.take() {
                    let text = text.trim_end().to_owned();
                    if !text.is_empty() {
                        self.block(Block::Code {
                            lang: "yaml".into(),
                            text,
                        });
                    }
                }
            }
            TagEnd::List(_) => {
                self.flush();
                if let Some(Container::List { start, items }) = self.stack.pop() {
                    self.block(Block::List { start, items });
                }
            }
            TagEnd::Item => {
                self.flush();
                if let Some(Container::Item { task, blocks }) = self.stack.pop()
                    && let Some(Container::List { items, .. }) = self.stack.last_mut()
                {
                    items.push(Item { task, blocks });
                }
            }
            TagEnd::FootnoteDefinition => {
                self.flush();
                if let Some(Container::Footnote { label, blocks }) = self.stack.pop() {
                    self.footnotes.push((label, blocks));
                }
            }
            TagEnd::DefinitionList => self.flush(),
            TagEnd::DefinitionListTitle => {
                self.flush();
                self.style.strong = false;
            }
            TagEnd::DefinitionListDefinition => {
                self.flush();
                if let Some(Container::Indent(blocks)) = self.stack.pop() {
                    self.block(Block::Indent(blocks));
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    let columns = table.align.len();
                    let mut rows = table.rows;
                    for row in &mut rows {
                        row.resize_with(columns, Inline::default);
                    }
                    let mut head = table.head;
                    head.resize_with(columns, Inline::default);
                    self.block(Block::Table {
                        align: table.align,
                        head,
                        rows,
                    });
                }
            }
            TagEnd::TableHead => {
                if let Some(table) = &mut self.table {
                    table.in_head = false;
                }
            }
            TagEnd::TableRow => {}
            TagEnd::TableCell => {
                let cell = self.inline.take().unwrap_or_default().trimmed();
                self.images.clear();
                if let Some(table) = &mut self.table {
                    if table.in_head {
                        table.head.push(cell);
                    } else if let Some(row) = table.rows.last_mut() {
                        row.push(cell);
                    }
                }
            }
            TagEnd::Emphasis => self.style.emphasis = false,
            TagEnd::Strong => self.style.strong = false,
            TagEnd::Strikethrough => self.style.strike = false,
            TagEnd::Superscript | TagEnd::Subscript => {}
            TagEnd::Link => {
                self.links.pop();
                self.style.link = self.links.last().cloned().map(|link| self.link_index(link));
            }
            TagEnd::Image => {
                if let Some((src, alt)) = self.image.take() {
                    self.add_image(src, alt);
                }
            }
        }
    }

    fn text(&mut self, text: &str) {
        let style = self.style.clone();
        self.inline().push(text, &style);
    }

    fn inline(&mut self) -> &mut Inline {
        self.inline.get_or_insert_with(Inline::default)
    }

    fn link_index(&mut self, link: String) -> usize {
        let inline = self.inline();
        match inline.links.iter().position(|known| *known == link) {
            Some(index) => index,
            None => {
                inline.links.push(link);
                inline.links.len() - 1
            }
        }
    }

    /// An image in running text. On a line of its own (with only other
    /// images and spaces) it becomes a picture; amid words it stays a link
    /// that names it.
    fn add_image(&mut self, src: String, alt: String) {
        let link = self.links.last().cloned();
        self.images.push(Image {
            src: src.clone(),
            alt: alt.clone(),
            link,
            size: None,
        });
        let label = if alt.trim().is_empty() {
            file_name_of(&src)
        } else {
            alt
        };
        // Kept in the text too, in case words come after it.
        let index = self.link_index(src);
        let style = Style {
            link: Some(index),
            ..self.style.clone()
        };
        let marker = format!("\u{1F5BC} {label}");
        self.inline().push(&marker, &style);
    }

    /// HTML amid text: line breaks, keyboard keys, links and images are
    /// kept; every other tag is dropped and its text shown.
    fn inline_html(&mut self, html: &str) {
        for piece in html_pieces(html) {
            match piece {
                HtmlPiece::Text(text) => {
                    let text = decode_entities(&text);
                    self.text(&text);
                }
                HtmlPiece::Tag {
                    name,
                    closing,
                    attrs,
                } => match name.as_str() {
                    "br" => self.text("\n"),
                    "kbd" | "code" | "samp" => self.style.keyboard = !closing,
                    "b" | "strong" => self.style.strong = !closing,
                    "i" | "em" => self.style.emphasis = !closing,
                    "s" | "del" | "strike" => self.style.strike = !closing,
                    "a" if closing => {
                        self.links.pop();
                        self.style.link = None;
                    }
                    "a" => {
                        if let Some(href) = attr(&attrs, "href") {
                            self.links.push(href.clone());
                            let index = self.link_index(href);
                            self.style.link = Some(index);
                        }
                    }
                    "img" => {
                        if let Some(src) = attr(&attrs, "src") {
                            self.add_image(src, attr(&attrs, "alt").unwrap_or_default());
                        }
                    }
                    _ => {}
                },
            }
        }
    }

    /// An HTML block, as GitHub's READMEs use them: centred logos and badges,
    /// `<details>`, line breaks. Tags go; text, links and images stay.
    fn html_block(&mut self, html: &str) {
        let mut paragraph = Inline::default();
        let mut images = Vec::new();
        let mut style = Style::default();
        let mut link: Option<String> = None;
        let flush = |paragraph: &mut Inline, images: &mut Vec<Image>, out: &mut Vec<Block>| {
            let text = std::mem::take(paragraph).trimmed();
            if !text.is_blank() {
                if !images.is_empty() {
                    out.push(Block::Images(std::mem::take(images)));
                }
                out.push(Block::Paragraph(text));
            } else if !images.is_empty() {
                out.push(Block::Images(std::mem::take(images)));
            }
        };
        let mut out = Vec::new();
        for piece in html_pieces(html) {
            match piece {
                HtmlPiece::Text(text) => {
                    let text = decode_entities(&collapse_spaces(&text));
                    paragraph.push(&text, &style);
                }
                HtmlPiece::Tag {
                    name,
                    closing,
                    attrs,
                } => match name.as_str() {
                    "br" => paragraph.push("\n", &style),
                    "p" | "div" | "details" | "summary" | "li" | "ul" | "ol" | "table" | "tr"
                    | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "hr" | "center" | "section"
                    | "picture" | "blockquote" | "pre" => {
                        style.strong = !closing && (name.starts_with('h') || name == "summary");
                        flush(&mut paragraph, &mut images, &mut out);
                    }
                    "b" | "strong" => style.strong = !closing,
                    "i" | "em" => style.emphasis = !closing,
                    "kbd" | "code" => style.keyboard = !closing,
                    "a" if closing => {
                        link = None;
                        style.link = None;
                    }
                    "a" => {
                        link = attr(&attrs, "href");
                        style.link = link.clone().map(|href| {
                            match paragraph.links.iter().position(|known| *known == href) {
                                Some(index) => index,
                                None => {
                                    paragraph.links.push(href);
                                    paragraph.links.len() - 1
                                }
                            }
                        });
                    }
                    "img" | "source" if !closing => {
                        if let Some(src) = attr(&attrs, "src").or_else(|| attr(&attrs, "srcset")) {
                            // A <picture>'s dark and light sources name one
                            // image; the <img> after them is the one kept.
                            if name == "img" {
                                images.push(Image {
                                    src: src.split_whitespace().next().unwrap_or("").to_owned(),
                                    alt: attr(&attrs, "alt").unwrap_or_default(),
                                    link: link.clone(),
                                    size: None,
                                });
                            }
                        }
                    }
                    _ => {}
                },
            }
        }
        flush(&mut paragraph, &mut images, &mut out);
        for block in out {
            self.block(block);
        }
    }

    /// Ends the paragraph being read, if any.
    fn flush(&mut self) {
        let images = std::mem::take(&mut self.images);
        let Some(inline) = self.inline.take() else {
            return;
        };
        if self.heading.is_some() || self.table.is_some() {
            // Not a paragraph's: put back for the heading or cell.
            self.inline = Some(inline);
            self.images = images;
            return;
        }
        // A line of images alone (badges, a logo) shows the pictures; the
        // markers they left are all its text.
        let only_images = !images.is_empty() && {
            let mut rest = inline.text.clone();
            for image in &images {
                let label = if image.alt.trim().is_empty() {
                    file_name_of(&image.src)
                } else {
                    image.alt.clone()
                };
                rest = rest.replacen(&format!("\u{1F5BC} {label}"), "", 1);
            }
            rest.trim().is_empty()
        };
        if only_images {
            self.block(Block::Images(images));
            return;
        }
        let inline = inline.trimmed();
        if !inline.is_blank() {
            self.block(Block::Paragraph(inline));
        }
    }

    fn block(&mut self, block: Block) {
        let blocks = match self.stack.last_mut() {
            Some(
                Container::Quote { blocks, .. }
                | Container::Item { blocks, .. }
                | Container::Footnote { blocks, .. }
                | Container::Indent(blocks),
            ) => blocks,
            // A block straight inside a list (not in an item) has nowhere
            // better to go than a new item.
            Some(Container::List { items, .. }) => {
                items.push(Item {
                    task: None,
                    blocks: vec![block],
                });
                return;
            }
            None => &mut self.root,
        };
        blocks.push(block);
    }

    /// A footnote's number: the order it was first met in.
    fn number(&mut self, label: &str) -> usize {
        match self.numbers.iter().position(|known| known == label) {
            Some(index) => index + 1,
            None => {
                self.numbers.push(label.to_owned());
                self.numbers.len()
            }
        }
    }

    /// `base`, or with `-1`, `-2` after it when a heading already took it,
    /// as GitHub numbers repeated headings.
    fn slug(&mut self, base: String) -> String {
        let mut slug = base.clone();
        let mut n = 0;
        while self.slugs.contains(&slug) {
            n += 1;
            slug = format!("{base}-{n}");
        }
        self.slugs.push(slug.clone());
        slug
    }

    fn finish(mut self) -> Document {
        self.flush();
        while let Some(container) = self.stack.pop() {
            let block = match container {
                Container::Quote { alert, blocks } => Block::Quote { alert, blocks },
                Container::List { start, items } => Block::List { start, items },
                Container::Item { task, blocks } => Block::List {
                    start: None,
                    items: vec![Item { task, blocks }],
                },
                Container::Footnote { label, blocks } => {
                    self.footnotes.push((label, blocks));
                    continue;
                }
                Container::Indent(blocks) => Block::Indent(blocks),
            };
            self.block(block);
        }
        // Footnotes gather at the end, in the order they are numbered.
        if !self.footnotes.is_empty() {
            if self.root.last() != Some(&Block::Rule) {
                self.root.push(Block::Rule);
            }
            let mut notes = std::mem::take(&mut self.footnotes);
            notes.sort_by_key(|(label, _)| {
                self.numbers
                    .iter()
                    .position(|known| known == label)
                    .unwrap_or(usize::MAX)
            });
            for (label, blocks) in notes {
                let number = self.number(&label);
                let anchor = format!("fn-{}", slug_of(&label));
                self.anchors.push((anchor.clone(), self.root.len()));
                self.root.push(Block::Footnote {
                    anchor,
                    number,
                    blocks,
                });
            }
        }
        Document {
            blocks: self.root,
            anchors: self.anchors,
        }
    }
}

/// GitHub's anchor for a heading: lower case, spaces to hyphens, and
/// punctuation other than hyphens and underscores dropped.
pub fn slug_of(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                Some(c)
            } else if c.is_whitespace() {
                Some('-')
            } else {
                None
            }
        })
        .collect()
}

fn file_name_of(src: &str) -> String {
    src.rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(src)
        .split(['?', '#'])
        .next()
        .unwrap_or(src)
        .to_owned()
}

fn collapse_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

enum HtmlPiece {
    Text(String),
    Tag {
        name: String,
        closing: bool,
        attrs: String,
    },
}

/// Splits HTML into text and tags, dropping comments. Forgiving: a `<` that
/// starts no tag is text.
fn html_pieces(html: &str) -> Vec<HtmlPiece> {
    let mut pieces = Vec::new();
    let mut rest = html;
    while !rest.is_empty() {
        let Some(open) = rest.find('<') else {
            pieces.push(HtmlPiece::Text(rest.to_owned()));
            break;
        };
        if open > 0 {
            pieces.push(HtmlPiece::Text(rest[..open].to_owned()));
        }
        rest = &rest[open..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        let Some(close) = rest.find('>') else {
            pieces.push(HtmlPiece::Text(rest.to_owned()));
            break;
        };
        let inner = &rest[1..close];
        let closing = inner.starts_with('/');
        let inner = inner.trim_start_matches('/').trim_end_matches('/');
        let name: String = inner
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        if name.is_empty() {
            pieces.push(HtmlPiece::Text(rest[..=close].to_owned()));
        } else {
            pieces.push(HtmlPiece::Tag {
                attrs: inner[name.len()..].to_owned(),
                name,
                closing,
            });
        }
        rest = &rest[close + 1..];
    }
    pieces
}

/// The value of attribute `name` in a tag's attribute text.
fn attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let before_ok = at == 0
            || lower[..at]
                .chars()
                .last()
                .is_some_and(|c| c.is_whitespace());
        let after = lower[from..].trim_start();
        if !before_ok || !after.starts_with('=') {
            continue;
        }
        let value_start = attrs.len() - after.len() + 1;
        let value = attrs[value_start..].trim_start();
        let parsed = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..].split(quote).next().unwrap_or(""),
            _ => value.split_whitespace().next().unwrap_or(""),
        };
        return Some(decode_entities(parsed));
    }
    None
}

fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    text.replace("&nbsp;", "\u{a0}")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&copy;", "©")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&amp;", "&")
}

/// The smallest and largest the reader's text is zoomed to, and each step.
pub const ZOOM_MIN: f32 = 0.5;
pub const ZOOM_MAX: f32 = 3.0;
pub const ZOOM_STEP: f32 = 1.2;

/// A Markdown document open in the reader.
#[derive(Clone)]
pub struct Reader {
    pub path: PathBuf,
    pub title: String,
    pub chat: ChatId,
    pub message: String,
    pub source: String,
    pub document: Document,
    /// The source's lines, as byte ranges, each with its highlighting.
    pub lines: highlight::Lines,
    /// Whether the source shows instead of the rendered text.
    pub show_source: bool,
    /// How large the text is drawn, 1 being its usual size.
    pub zoom: f32,
    /// Where each top-level block's top lies, and the width they were laid
    /// out at: what lets only the blocks on screen be drawn.
    pub tops: Vec<f32>,
    pub laid_width: f32,
    /// The reader's scroll, and a glide toward a place.
    pub offset: f32,
    pub glide: Option<(f32, f32, f64)>,
    /// An anchor to scroll to once the blocks are measured.
    pub jump: Option<usize>,
    /// After a zoom or a new width, the share of the document the view was at, to return
    /// to once the blocks are measured again.
    pub refit: Option<f32>,
    /// Set when the reader shows in a document window, to its tab's number,
    /// to keep its view state apart from the same document's card.
    pub window: Option<u64>,
    /// Until the view first draws it, so its flight starts from the message.
    pub fresh: bool,
    /// Set when the document is a Word, Excel or PowerPoint file read into
    /// the same blocks; `source` then holds its plain text, for Copy.
    pub office: Option<Office>,
    pub search: Search,
}

/// Find in document: the query, its matches and the one being looked at.
#[derive(Debug, Default)]
pub struct Search {
    pub open: bool,
    pub query: String,
    /// Set to give the field the keyboard.
    pub focus: bool,
    /// The document's text folded for search, on its own thread until it
    /// is ready; let go when the search closes.
    index: Option<std::sync::Arc<std::sync::OnceLock<search::Index>>>,
    pub hits: Vec<search::Hit>,
    /// Whether more matched than [`search::MAX_HITS`].
    pub more: bool,
    pub current: usize,
    /// The folded query `hits` were counted for.
    counted: Option<String>,
    /// Set when the current match should be brought into view.
    pub reveal: bool,
}

/// A copy of a reader starts with its search closed: its matches name the
/// first reader's text.
impl Clone for Search {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// What the reader keeps of an Office file besides its blocks.
#[derive(Clone, Debug)]
pub struct Office {
    pub kind: crate::office::Kind,
    /// Words, slides or sheets, for the header.
    pub count: usize,
    /// The file, for its pictures.
    pub package: std::sync::Arc<crate::office::Package>,
    /// Set while the file is still being read on a thread of its own, as a
    /// PDF is, so a large workbook never holds up the interface.
    pub reading: Option<Reading>,
}

/// Where a document read off the interface thread arrives.
pub type Reading = std::sync::Arc<std::sync::OnceLock<Result<crate::office::Opened, String>>>;

/// How long opening waits for a document read on its own thread, so a usual
/// file opens already drawn and only a large one shows the empty reader
/// first.
const READ_WAIT: std::time::Duration = std::time::Duration::from_millis(50);

impl Reader {
    /// Reads and parses `path`. Larger files than [`MAX_FILE_BYTES`] return
    /// an error so the caller can hand them to their default app.
    pub fn open(
        path: PathBuf,
        title: String,
        chat: ChatId,
        message: String,
    ) -> std::io::Result<Self> {
        if std::fs::metadata(&path)?.len() > MAX_FILE_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Markdown file exceeds in-app reader size limit",
            ));
        }
        let bytes = std::fs::read(&path)?;
        let mut source = String::from_utf8_lossy(&bytes).into_owned();
        if source.starts_with('\u{feff}') {
            source.drain(..'\u{feff}'.len_utf8());
        }
        // Windows line ends would show as stray characters in the source.
        if source.contains('\r') {
            source = source.replace("\r\n", "\n").replace('\r', "\n");
        }
        Ok(Self::from_source(path, title, chat, message, source))
    }

    pub fn from_source(
        path: PathBuf,
        title: String,
        chat: ChatId,
        message: String,
        source: String,
    ) -> Self {
        let document = parse(&source);
        let lines = highlight::markdown_lines(&source);
        Self {
            path,
            title,
            chat,
            message,
            source,
            document,
            lines,
            show_source: false,
            zoom: 1.0,
            tops: Vec::new(),
            laid_width: 0.0,
            offset: 0.0,
            glide: None,
            jump: None,
            refit: None,
            window: None,
            fresh: true,
            office: None,
            search: Search::default(),
        }
    }

    /// Reads a Word, Excel or PowerPoint file into the reader. Files larger
    /// than [`crate::office::MAX_FILE_BYTES`], damaged or of another kind
    /// return an error so the caller can hand them to their default app.
    pub fn open_office(
        path: PathBuf,
        title: String,
        chat: ChatId,
        message: String,
        kind: crate::office::Kind,
        wait: bool,
        ctx: &egui::Context,
    ) -> std::io::Result<Self> {
        if std::fs::metadata(&path)?.len() > crate::office::MAX_FILE_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Office file exceeds in-app reader size limit",
            ));
        }
        let reading = Reading::default();
        let (done, arrived) = std::sync::mpsc::sync_channel(1);
        {
            let (path, reading, ctx) = (path.clone(), reading.clone(), ctx.clone());
            std::thread::Builder::new()
                .name("office-read".to_owned())
                .spawn(move || {
                    let opened =
                        crate::office::open(&path, kind).map_err(|error| error.to_string());
                    let _ = reading.set(opened);
                    let _ = done.send(());
                    ctx.request_repaint();
                })?;
        }
        if wait {
            let _ = arrived.recv_timeout(READ_WAIT);
        }
        let mut reader = Self::from_source(path.clone(), title, chat, message, String::new());
        reader.office = Some(Office {
            kind,
            count: 0,
            package: std::sync::Arc::new(crate::office::Package::new(path)),
            reading: Some(reading),
        });
        reader.take_read();
        Ok(reader)
    }

    /// Takes in the document once its thread has read it. A file that could
    /// not be read shows a line saying so.
    pub fn take_read(&mut self) {
        let Some(office) = self.office.as_mut() else {
            return;
        };
        let Some(result) = office.reading.as_ref().and_then(|reading| reading.get()) else {
            return;
        };
        match result {
            Ok(opened) => {
                self.source.clone_from(&opened.text);
                self.document = opened.document.clone();
                office.count = opened.count;
                office.package = opened.package.clone();
            }
            Err(error) => {
                log::warn!("could not read an Office document: {error}");
                self.document = crate::office::unreadable();
            }
        }
        office.reading = None;
        self.tops.clear();
        // The text a search had started on was the empty reader's.
        self.search.index = None;
        self.search.counted = None;
    }

    /// Opens the search, or gives its field the keyboard again, and starts
    /// folding the text unless it is folded already. A document still being
    /// read is folded once it arrives.
    pub fn find(&mut self, ctx: &egui::Context) {
        self.show_source = false;
        self.search.open = true;
        self.search.focus = true;
        self.start_index(ctx);
    }

    /// Folds the document's text for search on a thread of its own, unless
    /// it is folded or being folded, or still being read.
    pub fn start_index(&mut self, ctx: &egui::Context) {
        if !self.search.open
            || self.search.index.is_some()
            || self
                .office
                .as_ref()
                .is_some_and(|office| office.reading.is_some())
        {
            return;
        }
        let ready = std::sync::Arc::new(std::sync::OnceLock::new());
        let pieces = search::pieces(&self.document);
        let done = std::sync::Arc::clone(&ready);
        let ctx = ctx.clone();
        let started = std::thread::Builder::new()
            .name("reader-search".into())
            .spawn(move || {
                let _ = done.set(search::Index::build(pieces));
                ctx.request_repaint();
            });
        if started.is_ok() {
            self.search.index = Some(ready);
            self.search.counted = None;
        }
    }

    /// Closes the search and lets its folded text go.
    pub fn close_search(&mut self) {
        let query = std::mem::take(&mut self.search.query);
        self.search = Search {
            query,
            ..Search::default()
        };
    }

    /// Whether the text is folded and searchable yet.
    pub fn search_ready(&self) -> bool {
        self.search
            .index
            .as_ref()
            .is_some_and(|index| index.get().is_some())
    }

    /// Counts the matches again when the query or the text changed; true
    /// when it did.
    pub fn recount(&mut self) -> bool {
        let Some(index) = self.search.index.as_ref().and_then(|index| index.get()) else {
            return false;
        };
        let query = search::query(&self.search.query);
        if self.search.counted.as_ref() == Some(&query) {
            return false;
        }
        (self.search.hits, self.search.more) = index.search(&query);
        self.search.current = 0;
        self.search.counted = Some(query);
        true
    }

    /// The folded query the matches are for, while any are lit.
    pub fn search_query(&self) -> Option<&str> {
        self.search
            .counted
            .as_deref()
            .filter(|query| self.search.open && !query.is_empty())
    }

    /// Where the match `index` is in the document.
    pub fn search_target(&self, index: usize) -> Option<search::Target> {
        let hit = *self.search.hits.get(index)?;
        self.search.index.as_ref()?.get()?.target(hit)
    }

    /// How much the folded text for search holds, once it is folded.
    pub fn search_bytes(&self) -> Option<usize> {
        Some(self.search.index.as_ref()?.get()?.bytes())
    }

    /// Where `hit` is in the document.
    pub fn hit_target(&self, hit: search::Hit) -> Option<search::Target> {
        self.search.index.as_ref()?.get()?.target(hit)
    }

    /// Moves to the next match, or the previous, and brings it into view.
    pub fn step_hit(&mut self, back: bool) {
        let count = self.search.hits.len();
        if count == 0 {
            return;
        }
        self.search.current = if back {
            (self.search.current + count - 1) % count
        } else {
            (self.search.current + 1) % count
        };
        self.search.reveal = true;
    }

    /// Zooms the text by `factor`, within its limits; 0 sets it back to its
    /// usual size. The scroll keeps its place in the document.
    pub fn zoom_by(&mut self, factor: f32) {
        let zoom = if factor > 0.0 {
            (self.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX)
        } else {
            1.0
        };
        if (zoom - self.zoom).abs() > f32::EPSILON {
            self.keep_place();
            self.zoom = zoom;
            self.tops.clear();
        }
    }

    /// Notes where the view is, as a share of the document, to scroll back to
    /// once every block is laid out again at a new size or width.
    pub fn keep_place(&mut self) {
        let height = self.tops.last().copied().unwrap_or(0.0);
        // One still waiting for its measuring is the truer place.
        if height > 0.0 && self.refit.is_none() {
            self.refit = Some(self.glide.map_or(self.offset, |(_, to, _)| to) / height);
            self.glide = None;
        }
    }

    /// A copy for a tab of a document window, at the same place and mode.
    pub fn for_window(&self, window: u64) -> Self {
        let mut copy = self.clone();
        copy.window = Some(window);
        copy.fresh = true;
        copy.glide = None;
        copy
    }

    /// Where a link in the document leads: an anchor in it, a page on the
    /// web, or a file beside it.
    pub fn resolve(&self, link: &str) -> Target {
        let link = link.trim();
        if let Some(anchor) = link.strip_prefix('#') {
            return self
                .document
                .anchor(anchor)
                .map_or(Target::Nowhere, Target::Block);
        }
        let lower = link.to_ascii_lowercase();
        if lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("mailto:")
        {
            return Target::Web(link.to_owned());
        }
        // An Office file's other links name files on its author's computer.
        if self.office.is_some() {
            return Target::Nowhere;
        }
        let file = link.split(['#', '?']).next().unwrap_or(link);
        let file = file.strip_prefix("file://").unwrap_or(file);
        if file.is_empty() || file.contains("://") {
            return Target::Nowhere;
        }
        match self.local(file) {
            Some(path) => Target::File(path),
            None => Target::Nowhere,
        }
    }

    /// A file named relative to the document's folder (or absolutely, but
    /// never on another computer), when it exists.
    pub fn local(&self, name: &str) -> Option<PathBuf> {
        let name = percent_decode(name);
        if names_a_share(&name) {
            return None;
        }
        let path = Path::new(&name);
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.path.parent()?.join(path)
        };
        path.is_file().then_some(path)
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }
}

/// Where a click on a link goes.
#[derive(Debug, PartialEq)]
pub enum Target {
    Block(usize),
    Web(String),
    File(PathBuf),
    Nowhere,
}

/// Whether `name` starts as a Windows network or device path does
/// (`\\host\share`, `//host/share`). Only looking for such a file signs in
/// to the host it names.
fn names_a_share(name: &str) -> bool {
    let mut bytes = name.bytes();
    let mut slash = || matches!(bytes.next(), Some(b'/' | b'\\'));
    slash() && slash()
}

/// Whether `name` is a path from the document's own folder: no root, drive,
/// network share or device, on any platform.
pub(crate) fn is_relative(name: &str) -> bool {
    let bytes = name.as_bytes();
    !matches!(bytes.first(), None | Some(b'/' | b'\\')) && bytes.get(1) != Some(&b':')
}

/// Turns `%20` and the like back into the bytes they stand for. Works on
/// bytes, so a `%` next to a character of several bytes is kept as it is.
pub(crate) fn percent_decode(text: &str) -> String {
    fn hex(byte: u8) -> Option<u8> {
        char::from(byte).to_digit(16).map(|digit| digit as u8)
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(high), Some(low)) = (
                bytes.get(i + 1).copied().and_then(hex),
                bytes.get(i + 2).copied().and_then(hex),
            )
        {
            out.push(high << 4 | low);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looking for a file on a share signs in to the computer it names, so a
    /// document never leads there.
    #[test]
    fn a_path_to_another_computer_is_never_followed() {
        for name in [
            r"\\host\share\a.png",
            "//host/share/a.png",
            r"\/host\a",
            r"\\?\UNC\h\s",
        ] {
            assert!(names_a_share(name), "{name}");
            assert!(!is_relative(name), "{name}");
        }
        for name in ["/etc/hosts", r"C:\a.png", "C:a.png", r"\a.png", ""] {
            assert!(!names_a_share(name), "{name}");
            assert!(!is_relative(name), "{name}");
        }
        for name in ["a.png", "images/a.png", "../a.png", "./a b.png"] {
            assert!(is_relative(name), "{name}");
        }
    }

    /// A pinch zooms in many small factors a frame; they add up, stay inside
    /// the reader's range, and 0 goes back to the usual size.
    #[test]
    fn a_pinch_zooms_the_text_within_its_range() {
        let mut reader = Reader::from_source(
            PathBuf::from("notes.md"),
            "notes.md".into(),
            "chat".into(),
            "message".into(),
            "# Notes\n\nSome text.\n".into(),
        );
        for _ in 0..10 {
            reader.zoom_by(1.02);
        }
        assert!(
            (reader.zoom - 1.02_f32.powi(10)).abs() < 1e-4,
            "{}",
            reader.zoom
        );
        for _ in 0..200 {
            reader.zoom_by(1.1);
        }
        assert_eq!(reader.zoom, ZOOM_MAX);
        for _ in 0..200 {
            reader.zoom_by(0.9);
        }
        assert_eq!(reader.zoom, ZOOM_MIN);
        reader.zoom_by(0.0);
        assert_eq!(reader.zoom, 1.0);
    }

    #[test]
    fn percent_decoding_keeps_text_it_cannot_read() {
        assert_eq!(percent_decode("My%20Notes.md"), "My Notes.md");
        assert_eq!(percent_decode("caf%C3%A9"), "café");
        assert_eq!(percent_decode("%é1"), "%é1");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%4"), "%4");
    }

    #[test]
    fn markdown_is_known_by_name_or_type() {
        assert!(is_markdown("README.md", "application/octet-stream"));
        assert!(is_markdown("notes.MARKDOWN", ""));
        assert!(is_markdown("notes", "text/markdown"));
        assert!(!is_markdown("report.pdf", "application/pdf"));
    }

    #[test]
    fn blocks_come_out_in_order() {
        let document = parse(
            "# Title\n\nSome *words* and `code`.\n\n- [x] done\n- [ ] not yet\n\n\
             | a | b |\n|:-|-:|\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n\n> [!WARNING]\n> Careful\n",
        );
        let kinds: Vec<&str> = document
            .blocks
            .iter()
            .map(|block| match block {
                Block::Heading { .. } => "heading",
                Block::Paragraph(_) => "paragraph",
                Block::List { .. } => "list",
                Block::Table { .. } => "table",
                Block::Code { .. } => "code",
                Block::Quote { .. } => "quote",
                _ => "other",
            })
            .collect();
        assert_eq!(
            kinds,
            ["heading", "paragraph", "list", "table", "code", "quote"]
        );
        let Block::List { items, .. } = &document.blocks[2] else {
            unreachable!()
        };
        assert_eq!(items[0].task, Some(true));
        assert_eq!(items[1].task, Some(false));
        let Block::Quote { alert, .. } = &document.blocks[5] else {
            unreachable!()
        };
        assert_eq!(*alert, Some(Alert::Warning));
        assert_eq!(document.anchor("#title"), Some(0));
    }

    #[test]
    fn a_line_of_badges_becomes_pictures() {
        let document = parse("[![CI](https://x/ci.svg)](https://x) ![logo](logo.png)\n");
        assert!(matches!(&document.blocks[..], [Block::Images(images)] if images.len() == 2));
    }

    #[test]
    fn footnotes_gather_at_the_end() {
        let document = parse("Text[^a].\n\n[^a]: The note.\n\nMore.\n");
        assert!(matches!(
            document.blocks.last(),
            Some(Block::Footnote { number: 1, .. })
        ));
        assert!(document.anchor("fn-a").is_some());
    }

    #[test]
    fn html_attributes_are_read() {
        assert_eq!(
            attr(r#" src="a.png" alt='A logo' width=40"#, "alt").as_deref(),
            Some("A logo")
        );
        assert_eq!(attr(" width=40", "width").as_deref(), Some("40"));
    }
}
