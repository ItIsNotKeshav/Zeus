//! A presentation's slides as reader blocks: each slide's title as a heading,
//! then its text, tables and pictures from top to bottom.

use std::collections::HashMap;

use quick_xml::events::{BytesStart, Event};

use super::{Out, PICTURE_PREFIX, Zip, part, relationships, text_of, xml};
use crate::markdown::{Align, Block, Document, Image, Inline, Style};

/// The most slides read; a longer deck is cut with a note.
const MAX_SLIDES: usize = 1_000;

pub(super) fn read(zip: &mut Zip) -> std::io::Result<(Document, String, usize)> {
    let slides = slide_parts(zip);
    if slides.is_empty() && zip.index_for_name("ppt/presentation.xml").is_none() {
        return Err(super::invalid("No presentation in the file"));
    }
    let mut out = Out::default();
    for (index, name) in slides.iter().take(MAX_SLIDES).enumerate() {
        let shapes = read_slide(zip, name);
        if index > 0 {
            out.push(Block::Rule);
        }
        let title = shapes
            .iter()
            .find(|shape| shape.role == Role::Title)
            .map(|shape| shape.title_text())
            .filter(|title| !title.trim().is_empty());
        let mut heading = Inline::default();
        let number = index + 1;
        let label = match title {
            Some(title) => format!("{number}. {}", title.trim()),
            None => format!("Slide {number}"),
        };
        heading.push(&label, &Style::default());
        out.heading(2, heading);
        for shape in shapes.into_iter().filter(|shape| shape.role != Role::Title) {
            shape.emit(&mut out);
            out.flush_list();
        }
        if out.cut {
            break;
        }
    }
    if slides.len() > MAX_SLIDES {
        out.cut = true;
    }
    let document = out.finish();
    let text = text_of(&document);
    Ok((document, text, slides.len()))
}

/// The slides' parts in show order, from the presentation's slide list.
fn slide_parts(zip: &mut Zip) -> Vec<String> {
    let main = "ppt/presentation.xml";
    let rels = relationships(zip, main);
    let Some(source) = part(zip, main) else {
        return Vec::new();
    };
    let mut reader = xml::reader(source);
    let mut buf = Vec::new();
    let mut slides = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(element) | Event::Empty(element))
                if element.local_name().as_ref() == b"sldId" =>
            {
                if let Some((target, false)) =
                    xml::relation(&element, b"id").and_then(|id| rels.get(&id))
                {
                    slides.push(target.clone());
                }
            }
            Ok(Event::End(element)) if element.local_name().as_ref() == b"sldIdLst" => break,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    slides
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Title,
    /// A body placeholder, whose paragraphs are bullet points unless told
    /// otherwise.
    Body,
    Other,
    /// A date, footer or slide number placeholder: not shown.
    Hidden,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bullet {
    Default,
    None,
    Mark,
    Number,
}

struct Paragraph {
    level: u8,
    bullet: Bullet,
    text: Inline,
}

struct Shape {
    role: Role,
    at: Option<(i64, i64)>,
    paragraphs: Vec<Paragraph>,
    images: Vec<Image>,
    alt: String,
    table: Option<Vec<Vec<Inline>>>,
    /// Its size on the slide, from its first extent: a picture's.
    size: Option<[f32; 2]>,
}

impl Shape {
    fn new() -> Self {
        Self {
            role: Role::Other,
            at: None,
            paragraphs: Vec::new(),
            images: Vec::new(),
            alt: String::new(),
            table: None,
            size: None,
        }
    }

    fn title_text(&self) -> String {
        let lines: Vec<&str> = self
            .paragraphs
            .iter()
            .map(|paragraph| paragraph.text.text.trim())
            .filter(|line| !line.is_empty())
            .collect();
        lines.join(" ").replace('\n', " ")
    }

    fn emit(self, out: &mut Out) {
        if let Some(mut rows) = self.table {
            rows.retain(|row| !row.is_empty());
            if !rows.is_empty() {
                let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
                for row in &mut rows {
                    row.resize_with(columns, Inline::default);
                }
                let head = rows.remove(0);
                out.push(Block::Table {
                    align: vec![Align::Left; columns],
                    head,
                    rows,
                });
            }
        }
        for paragraph in self.paragraphs {
            let text = paragraph.text.trimmed();
            if text.is_blank() {
                continue;
            }
            let bulleted = match paragraph.bullet {
                Bullet::Default => self.role == Role::Body,
                Bullet::None => false,
                Bullet::Mark | Bullet::Number => true,
            };
            if bulleted {
                out.item(
                    paragraph.level,
                    paragraph.bullet == Bullet::Number,
                    vec![Block::Paragraph(text)],
                );
            } else {
                out.paragraph(text);
            }
        }
        if !self.images.is_empty() {
            let mut images = self.images;
            // A picture's extent follows its blip, in the shape's own frame.
            if let [image] = images.as_mut_slice() {
                image.size = image.size.or(self.size);
            }
            out.push(Block::Images(images));
        }
    }
}

fn read_slide(zip: &mut Zip, name: &str) -> Vec<Shape> {
    let rels = relationships(zip, name);
    let Some(source) = part(zip, name) else {
        return Vec::new();
    };
    let mut slide = Slide {
        rels: &rels,
        shapes: Vec::new(),
        shape: None,
        nesting: 0,
        skip: 0,
        in_text: false,
        run: Style::default(),
        link: None,
        cell: None,
        span: 1,
    };
    let mut reader = xml::reader(source);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(element)) => slide.open(&element),
            Ok(Event::Empty(element)) => {
                slide.open(&element);
                slide.close(element.local_name().as_ref());
            }
            Ok(Event::End(element)) => slide.close(element.local_name().as_ref()),
            Ok(Event::Text(text)) if slide.in_text => slide.text(&xml::text(&text)),
            Ok(Event::GeneralRef(reference)) if slide.in_text => {
                if let Some(text) = xml::reference(&reference) {
                    slide.text(&text);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    let mut shapes = slide.shapes;
    shapes.retain(|shape| shape.role != Role::Hidden);
    // Reading order: the title first, then top to bottom, left to right.
    // A shape with no position (it takes its layout's) sits where it is.
    shapes.sort_by_key(|shape| (shape.role != Role::Title, shape.at.unwrap_or((i64::MAX, 0))));
    shapes
}

struct Slide<'a> {
    rels: &'a HashMap<String, (String, bool)>,
    shapes: Vec<Shape>,
    shape: Option<Shape>,
    /// How deep the open shape's own element is nested in shapes, so a
    /// group's children each count as one shape.
    nesting: usize,
    skip: usize,
    in_text: bool,
    run: Style,
    link: Option<String>,
    cell: Option<Inline>,
    span: usize,
}

impl Slide<'_> {
    fn open(&mut self, element: &BytesStart<'_>) {
        if self.skip > 0 {
            self.skip += 1;
            return;
        }
        let name = element.local_name();
        let name = name.as_ref();
        match name {
            b"Fallback" | b"extLst" => {
                self.skip = 1;
                return;
            }
            b"sp" | b"pic" | b"graphicFrame" | b"cxnSp" => {
                self.nesting += 1;
                if self.nesting == 1 {
                    self.shape = Some(Shape::new());
                }
                return;
            }
            _ => {}
        }
        let Some(shape) = self.shape.as_mut() else {
            return;
        };
        match name {
            b"ph" => {
                shape.role = match xml::attr(element, b"type").as_deref() {
                    Some("title" | "ctrTitle") => Role::Title,
                    Some("body" | "obj") | None => Role::Body,
                    Some("dt" | "ftr" | "sldNum" | "hdr") => Role::Hidden,
                    Some(_) => Role::Other,
                };
            }
            b"off" if shape.at.is_none() => {
                let coordinate = |key| {
                    xml::attr(element, key)
                        .and_then(|v| v.parse::<i64>().ok())
                        .unwrap_or(0)
                };
                shape.at = Some((coordinate(b"y"), coordinate(b"x")));
            }
            b"ext" if shape.size.is_none() => shape.size = super::extent(element),
            b"cNvPr" => shape.alt = xml::attr(element, b"descr").unwrap_or_default(),
            b"blip" => {
                if let Some((target, false)) =
                    xml::relation(element, b"embed").and_then(|id| self.rels.get(&id))
                {
                    let alt = std::mem::take(&mut shape.alt);
                    shape.images.push(Image {
                        src: format!("{PICTURE_PREFIX}{target}"),
                        alt,
                        link: None,
                        size: None,
                    });
                }
            }
            b"tbl" => shape.table = Some(Vec::new()),
            b"tr" => {
                if let Some(rows) = shape.table.as_mut() {
                    rows.push(Vec::new());
                }
            }
            b"tc" if shape.table.is_some() => {
                self.cell = Some(Inline::default());
                self.span = xml::attr(element, b"gridSpan")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1usize)
                    .clamp(1, 64);
                if xml::attr(element, b"hMerge").is_some() {
                    // Covered by the cell to its left, which pushed it.
                    self.span = 0;
                }
            }
            b"p" => shape.paragraphs.push(Paragraph {
                level: 0,
                bullet: Bullet::Default,
                text: Inline::default(),
            }),
            b"pPr" => {
                if let Some(paragraph) = shape.paragraphs.last_mut() {
                    paragraph.level = xml::attr(element, b"lvl")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                }
            }
            b"buNone" | b"buChar" | b"buAutoNum" | b"buBlip" => {
                if let Some(paragraph) = shape.paragraphs.last_mut() {
                    paragraph.bullet = match name {
                        b"buNone" => Bullet::None,
                        b"buAutoNum" => Bullet::Number,
                        _ => Bullet::Mark,
                    };
                }
            }
            b"r" | b"fld" => {
                self.run = Style::default();
                self.link = None;
            }
            b"rPr" => {
                self.run.strong = xml::attr(element, b"b").is_some_and(|v| v == "1" || v == "true");
                self.run.emphasis =
                    xml::attr(element, b"i").is_some_and(|v| v == "1" || v == "true");
                self.run.strike = xml::attr(element, b"strike").is_some_and(|v| v != "noStrike");
            }
            b"hlinkClick" => {
                self.link = xml::relation(element, b"id")
                    .and_then(|id| self.rels.get(&id))
                    .filter(|(_, external)| *external)
                    .map(|(target, _)| target.clone());
            }
            b"t" => self.in_text = true,
            b"br" => self.text("\n"),
            _ => {}
        }
    }

    fn close(&mut self, name: &[u8]) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        match name {
            b"sp" | b"pic" | b"graphicFrame" | b"cxnSp" => {
                self.nesting = self.nesting.saturating_sub(1);
                if self.nesting == 0
                    && let Some(shape) = self.shape.take()
                {
                    self.shapes.push(shape);
                }
            }
            b"t" => self.in_text = false,
            b"tc" => {
                let span = self.span;
                if let (Some(cell), Some(shape)) = (self.cell.take(), self.shape.as_mut()) {
                    // A table cell's paragraphs went into the shape's list:
                    // take them back as the cell's text.
                    let mut text = cell;
                    for paragraph in shape.paragraphs.drain(..) {
                        let line = paragraph.text.trimmed();
                        if line.is_blank() {
                            continue;
                        }
                        if !text.text.is_empty() {
                            text.push("\n", &Style::default());
                        }
                        text.append(line);
                    }
                    if span > 0
                        && let Some(row) = shape.table.as_mut().and_then(|rows| rows.last_mut())
                    {
                        row.push(text);
                        for _ in 1..span {
                            row.push(Inline::default());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn text(&mut self, text: &str) {
        let Some(paragraph) = self
            .shape
            .as_mut()
            .and_then(|shape| shape.paragraphs.last_mut())
        else {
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
}
