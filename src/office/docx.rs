//! A Word document's body as reader blocks.

use std::collections::HashMap;

use quick_xml::events::{BytesStart, Event};

use super::{Out, PICTURE_PREFIX, Zip, part, relationships, text_of, xml};
use crate::markdown::{Block, Document, Image, Inline, Style};

/// The most cells one table keeps; a larger table is cut.
const MAX_TABLE_CELLS: usize = 5_000;

pub(super) fn read(zip: &mut Zip) -> std::io::Result<(Document, String, usize)> {
    let main = main_part(zip).ok_or_else(|| super::invalid("No Word document in the file"))?;
    let styles = Styles::read(zip, "word/styles.xml");
    let numbering = Numbering::read(zip, "word/numbering.xml");
    let rels = relationships(zip, &main);
    let source = part(zip, &main).ok_or_else(|| super::invalid("No Word document in the file"))?;
    let mut body = Body {
        styles: &styles,
        numbering: &numbering,
        rels: &rels,
        out: Out::default(),
        skip: 0,
        in_text: false,
        in_paragraph_props: false,
        in_run_props: false,
        paragraph: None,
        run: Style::default(),
        link: None,
        table: None,
        depth: 0,
    };
    let mut reader = xml::reader(source);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(element)) => body.open(&element),
            Ok(Event::Empty(element)) => {
                body.open(&element);
                body.close(element.local_name().as_ref());
            }
            Ok(Event::End(element)) => body.close(element.local_name().as_ref()),
            Ok(Event::Text(text)) => body.text(&xml::text(&text)),
            Ok(Event::GeneralRef(reference)) => {
                if let Some(text) = xml::reference(&reference) {
                    body.text(&text);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
        if body.out.cut {
            break;
        }
    }
    let document = body.out.finish();
    let text = text_of(&document);
    let words = super::words(&document.blocks);
    Ok((document, text, words))
}

/// The main document part: `word/document.xml`, or whatever the package's
/// root relationships name.
fn main_part(zip: &mut Zip) -> Option<String> {
    if zip.index_for_name("word/document.xml").is_some() {
        return Some("word/document.xml".to_owned());
    }
    let rels = relationships(zip, "");
    rels.into_values()
        .map(|(target, _)| target)
        .find(|target| target.starts_with("word/") && target.ends_with(".xml"))
}

#[derive(Default)]
struct StyleInfo {
    name: String,
    based_on: Option<String>,
    outline: Option<u8>,
    num: Option<String>,
    level: Option<u8>,
}

/// Paragraph styles: which are headings and which number their paragraphs.
#[derive(Default)]
struct Styles(HashMap<String, StyleInfo>);

impl Styles {
    fn read(zip: &mut Zip, name: &str) -> Self {
        let mut styles = Self::default();
        let Some(source) = part(zip, name) else {
            return styles;
        };
        let mut reader = xml::reader(source);
        let mut buf = Vec::new();
        let mut current: Option<(String, StyleInfo)> = None;
        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::Start(element) | Event::Empty(element)) => {
                    match element.local_name().as_ref() {
                        b"style" => {
                            let paragraph =
                                xml::attr(&element, b"type").is_none_or(|kind| kind == "paragraph");
                            current = xml::attr(&element, b"styleId")
                                .filter(|_| paragraph)
                                .map(|id| (id, StyleInfo::default()));
                        }
                        name => {
                            if let Some((_, info)) = current.as_mut() {
                                let value = || xml::attr(&element, b"val");
                                match name {
                                    b"name" => info.name = value().unwrap_or_default(),
                                    b"basedOn" => info.based_on = value(),
                                    b"outlineLvl" => {
                                        info.outline = value().and_then(|v| v.parse().ok());
                                    }
                                    b"numId" => info.num = value(),
                                    b"ilvl" => info.level = value().and_then(|v| v.parse().ok()),
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                Ok(Event::End(element)) if element.local_name().as_ref() == b"style" => {
                    if let Some((id, info)) = current.take() {
                        styles.0.insert(id, info);
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
        styles
    }

    /// The styles from `id` up its `basedOn` chain.
    fn chain<'a>(&'a self, id: &str) -> impl Iterator<Item = &'a StyleInfo> + 'a {
        let mut next = self.0.get(id);
        let mut steps = 0;
        std::iter::from_fn(move || {
            let info = next?;
            steps += 1;
            next = if steps < 12 {
                info.based_on.as_deref().and_then(|id| self.0.get(id))
            } else {
                None
            };
            Some(info)
        })
    }

    /// The heading level a paragraph of this style is, if any.
    fn heading(&self, id: &str) -> Option<u8> {
        for info in self.chain(id) {
            let name = info.name.to_ascii_lowercase();
            if name == "title" {
                return Some(1);
            }
            if let Some(level) = name.strip_prefix("heading ") {
                return level.trim().parse::<u8>().ok().filter(|level| *level >= 1);
            }
            if let Some(outline) = info.outline {
                return (outline < 9).then_some(outline + 1);
            }
        }
        None
    }

    /// The numbering a paragraph of this style carries, if any.
    fn numbering(&self, id: &str) -> Option<(String, u8)> {
        self.chain(id)
            .find_map(|info| Some((info.num.clone()?, info.level.unwrap_or(0))))
    }
}

/// Which list levels are numbered rather than bulleted.
#[derive(Default)]
struct Numbering {
    /// An abstract definition's numbered levels, by level.
    abstracts: HashMap<String, [bool; 9]>,
    /// A list's abstract definition.
    lists: HashMap<String, String>,
}

impl Numbering {
    fn read(zip: &mut Zip, name: &str) -> Self {
        let mut numbering = Self::default();
        let Some(source) = part(zip, name) else {
            return numbering;
        };
        let mut reader = xml::reader(source);
        let mut buf = Vec::new();
        let mut abstract_id: Option<String> = None;
        let mut level: usize = 0;
        let mut list: Option<String> = None;
        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::Start(element) | Event::Empty(element)) => {
                    match element.local_name().as_ref() {
                        b"abstractNum" => {
                            abstract_id = xml::attr(&element, b"abstractNumId");
                            list = None;
                        }
                        b"lvl" => {
                            level = xml::attr(&element, b"ilvl")
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(0);
                        }
                        b"numFmt" => {
                            if let (Some(id), Some(format)) =
                                (abstract_id.as_ref(), xml::attr(&element, b"val"))
                            {
                                let levels = numbering.abstracts.entry(id.clone()).or_default();
                                if let Some(slot) = levels.get_mut(level) {
                                    *slot = !matches!(format.as_str(), "bullet" | "none");
                                }
                            }
                        }
                        b"num" => {
                            abstract_id = None;
                            list = xml::attr(&element, b"numId");
                        }
                        b"abstractNumId" => {
                            if let (Some(list), Some(target)) =
                                (list.as_ref(), xml::attr(&element, b"val"))
                            {
                                numbering.lists.insert(list.clone(), target);
                            }
                        }
                        _ => {}
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
        numbering
    }

    fn ordered(&self, list: &str, level: u8) -> bool {
        self.lists
            .get(list)
            .and_then(|id| self.abstracts.get(id))
            .and_then(|levels| levels.get(usize::from(level)))
            .copied()
            .unwrap_or(false)
    }
}

#[derive(Default)]
struct Paragraph {
    text: Inline,
    style: Option<String>,
    list: Option<String>,
    level: Option<u8>,
    outline: Option<u8>,
    images: Vec<Image>,
    alt: String,
    /// The next picture's size on the page, from its drawing's extent.
    size: Option<[f32; 2]>,
}

struct Table {
    rows: Vec<Vec<Inline>>,
    cell: Option<Inline>,
    /// Columns the open cell spans.
    span: usize,
}

struct Body<'a> {
    styles: &'a Styles,
    numbering: &'a Numbering,
    rels: &'a HashMap<String, (String, bool)>,
    out: Out,
    /// How deep inside an element that is not shown (deleted text, field
    /// codes, the fallback copy of a drawing, text boxes).
    skip: usize,
    in_text: bool,
    in_paragraph_props: bool,
    in_run_props: bool,
    paragraph: Option<Paragraph>,
    run: Style,
    link: Option<String>,
    table: Option<Table>,
    depth: usize,
}

impl Body<'_> {
    fn open(&mut self, element: &BytesStart<'_>) {
        if self.skip > 0 {
            self.skip += 1;
            return;
        }
        let name = element.local_name();
        let name = name.as_ref();
        if matches!(
            name,
            b"delText"
                | b"instrText"
                | b"Fallback"
                | b"txbxContent"
                | b"del"
                | b"moveFrom"
                | b"pPrChange"
                | b"rPrChange"
                | b"sectPr"
        ) {
            self.skip = 1;
            return;
        }
        let value = || xml::attr(element, b"val");
        match name {
            b"p" => {
                self.paragraph = Some(Paragraph::default());
                self.link = None;
            }
            b"pPr" => self.in_paragraph_props = true,
            b"rPr" => self.in_run_props = true,
            b"r" => self.run = Style::default(),
            b"t" => self.in_text = true,
            b"tab" if !self.in_paragraph_props => self.insert(" "),
            b"br" | b"cr" if !self.in_paragraph_props => {
                if !matches!(
                    xml::attr(element, b"type").as_deref(),
                    Some("page" | "column")
                ) {
                    self.insert("\n");
                }
            }
            b"noBreakHyphen" => self.insert("-"),
            b"b" | b"i" | b"strike" | b"dstrike"
                if self.in_run_props && !self.in_paragraph_props =>
            {
                let on = xml::on(element);
                match name {
                    b"b" => self.run.strong = on,
                    b"i" => self.run.emphasis = on,
                    _ => self.run.strike = on,
                }
            }
            b"pStyle" => {
                if let Some(paragraph) = self.paragraph.as_mut() {
                    paragraph.style = value();
                }
            }
            b"numId" if self.in_paragraph_props => {
                if let Some(paragraph) = self.paragraph.as_mut() {
                    paragraph.list = value();
                }
            }
            b"ilvl" if self.in_paragraph_props => {
                if let Some(paragraph) = self.paragraph.as_mut() {
                    paragraph.level = value().and_then(|v| v.parse().ok());
                }
            }
            b"outlineLvl" if self.in_paragraph_props => {
                if let Some(paragraph) = self.paragraph.as_mut() {
                    paragraph.outline = value().and_then(|v| v.parse().ok());
                }
            }
            b"hyperlink" => {
                self.link = match xml::relation(element, b"id") {
                    Some(id) => self
                        .rels
                        .get(&id)
                        .filter(|(_, external)| *external)
                        .map(|(target, _)| target.clone()),
                    None => xml::attr(element, b"anchor").map(|anchor| format!("#{anchor}")),
                };
            }
            b"bookmarkStart" if self.table.is_none() => {
                if let Some(name) = xml::attr(element, b"name") {
                    self.out.mark(name);
                }
            }
            b"docPr" => {
                if let Some(paragraph) = self.paragraph.as_mut() {
                    paragraph.alt = xml::attr(element, b"descr").unwrap_or_default();
                }
            }
            b"extent" => {
                if let Some(paragraph) = self.paragraph.as_mut() {
                    paragraph.size = super::extent(element);
                }
            }
            b"blip" | b"imagedata" => {
                let id = xml::relation(element, b"embed").or_else(|| xml::relation(element, b"id"));
                let target = id
                    .and_then(|id| self.rels.get(&id))
                    .filter(|(_, external)| !*external)
                    .map(|(target, _)| target.clone());
                if let (Some(target), Some(paragraph)) = (target, self.paragraph.as_mut()) {
                    let alt = std::mem::take(&mut paragraph.alt);
                    let size = paragraph.size.take();
                    paragraph.images.push(Image {
                        src: format!("{PICTURE_PREFIX}{target}"),
                        alt,
                        link: None,
                        size,
                    });
                }
            }
            b"tbl" => {
                self.depth += 1;
                if self.depth == 1 {
                    self.out.flush_list();
                    self.table = Some(Table {
                        rows: Vec::new(),
                        cell: None,
                        span: 1,
                    });
                }
            }
            b"tr" if self.depth == 1 => {
                if let Some(table) = self.table.as_mut() {
                    table.rows.push(Vec::new());
                }
            }
            b"tc" if self.depth == 1 => {
                if let Some(table) = self.table.as_mut() {
                    table.cell = Some(Inline::default());
                    table.span = 1;
                }
            }
            b"gridSpan" if self.depth == 1 => {
                // A merged cell takes its columns: empty ones follow it.
                if let Some(table) = self.table.as_mut() {
                    table.span = value()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(1)
                        .clamp(1, 64);
                }
            }
            _ => {}
        }
    }

    fn close(&mut self, name: &[u8]) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        match name {
            b"t" => self.in_text = false,
            b"pPr" => self.in_paragraph_props = false,
            b"rPr" => self.in_run_props = false,
            b"hyperlink" => self.link = None,
            b"p" => {
                if let Some(paragraph) = self.paragraph.take() {
                    self.finish_paragraph(paragraph);
                }
            }
            b"tc" if self.depth == 1 => {
                if let Some(table) = self.table.as_mut()
                    && let (Some(cell), Some(row)) = (table.cell.take(), table.rows.last_mut())
                {
                    row.push(cell.trimmed());
                    for _ in 1..table.span {
                        row.push(Inline::default());
                    }
                }
            }
            b"tbl" => {
                if self.depth == 1
                    && let Some(table) = self.table.take()
                {
                    self.finish_table(table);
                }
                self.depth = self.depth.saturating_sub(1);
            }
            _ => {}
        }
    }

    /// Text from the XML: only what sits in a `<w:t>` is the document's.
    fn text(&mut self, text: &str) {
        if self.in_text {
            self.insert(text);
        }
    }

    fn insert(&mut self, text: &str) {
        if self.skip > 0 {
            return;
        }
        let Some(paragraph) = self.paragraph.as_mut() else {
            return;
        };
        let mut style = self.run.clone();
        if let Some(link) = self.link.as_ref() {
            let links = &mut paragraph.text.links;
            let index = match links.iter().position(|known| known == link) {
                Some(index) => index,
                None => {
                    links.push(link.clone());
                    links.len() - 1
                }
            };
            style.link = Some(index);
        }
        paragraph.text.push(text, &style);
    }

    fn finish_paragraph(&mut self, paragraph: Paragraph) {
        let Paragraph {
            text,
            style,
            list,
            level,
            outline,
            images,
            ..
        } = paragraph;
        let text = text.trimmed();
        if let Some(table) = self.table.as_mut() {
            if let Some(cell) = table.cell.as_mut() {
                if text.is_blank() {
                    return;
                }
                if !cell.text.is_empty() {
                    cell.push("\n", &Style::default());
                }
                cell.append(text);
            }
            return;
        }
        let style = style.as_deref().unwrap_or("Normal");
        let heading = match outline {
            Some(outline) => (outline < 9).then_some(outline + 1),
            None => self.styles.heading(style),
        };
        let numbering = match list {
            Some(list) => Some((list, level.unwrap_or(0))),
            None => self
                .styles
                .numbering(style)
                .map(|(list, styled)| (list, level.unwrap_or(styled))),
        }
        .filter(|(list, _)| list != "0");
        if let Some(level) = heading {
            self.out.heading(level, text);
        } else if let Some((list, level)) = numbering {
            if !text.is_blank() || !images.is_empty() {
                let ordered = self.numbering.ordered(&list, level);
                let mut blocks = vec![Block::Paragraph(text)];
                if !images.is_empty() {
                    blocks.push(Block::Images(images));
                }
                self.out.item(level, ordered, blocks);
                return;
            }
        } else {
            self.out.paragraph(text);
        }
        if !images.is_empty() {
            self.out.push(Block::Images(images));
        }
    }

    fn finish_table(&mut self, table: Table) {
        // A table past the cap keeps its first rows.
        let mut rows: Vec<Vec<Inline>> = table
            .rows
            .into_iter()
            .filter(|row| !row.is_empty())
            .collect();
        let mut cells = 0;
        rows.retain(|row| {
            cells += row.len();
            cells <= MAX_TABLE_CELLS
        });
        if rows.is_empty() {
            return;
        }
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        for row in &mut rows {
            row.resize_with(columns, Inline::default);
        }
        let head = rows.remove(0);
        self.out.push(Block::Table {
            align: vec![crate::markdown::Align::Left; columns],
            head,
            rows,
        });
    }
}
