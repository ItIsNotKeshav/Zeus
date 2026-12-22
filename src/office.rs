//! Word, Excel and PowerPoint files from a chat, read inside the app.
//!
//! A `.docx`, `.xlsx` or `.pptx` is a zip of XML parts. The zip and XML
//! readers Zeus already carries (for sticker archives and through its
//! dependencies) stream each part once into the Markdown reader's blocks, so
//! the three formats share its card, window, header, zoom and keys, and add no
//! renderer of their own beyond the spreadsheet grid:
//!
//! - Word: headings (by style or outline level), paragraphs with bold,
//!   italic, struck-through and linked runs, bulleted and numbered lists,
//!   tables, and pictures.
//! - PowerPoint: each slide's title as a heading, then its text, bullet
//!   points, tables and pictures in reading order (top to bottom).
//! - Excel: each visible sheet as a grid whose cells are drawn only while on
//!   screen, numbers and dates in the cell's format.
//!
//! "Basic" is deliberate: no page layout, fonts, colours, charts, shapes or
//! formulas are reproduced, which would take an office suite. Pictures are not
//! read at open: each is copied out of the zip the first time it scrolls
//! into view, and the app's picture loader decodes it off the interface
//! thread at the size it is drawn, and lets it go once it scrolls away.
//! Every part is
//! read through a size cap and every count is capped, so a crafted file
//! from a stranger cannot make the app read without end.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use zip::ZipArchive;

use crate::markdown::{Block, Document, Inline, Item, slug_of};

mod docx;
mod pptx;
mod xlsx;
mod xml;

pub use xlsx::{Sheet, column_name};

/// Larger files open in their default app.
pub const MAX_FILE_BYTES: u64 = 100 << 20;
/// The most one XML part is inflated to: a zip that claims little and
/// inflates without end stops here.
const MAX_PART_BYTES: u64 = 256 << 20;
/// The largest picture read from a document's zip to be shown.
const MAX_PICTURE_BYTES: u64 = 32 << 20;

/// Which of the three a file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Word,
    Excel,
    PowerPoint,
}

/// The kind of document named `name` and sent as `mime`, when Zeus reads it.
/// Only the zipped XML formats: the binary `.doc`, `.xls` and `.ppt` of
/// Office 97 to 2003 open in their default app.
pub fn kind_of(name: &str, mime: &str) -> Option<Kind> {
    let mime = mime.to_ascii_lowercase();
    let by_mime = match mime.as_str() {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        | "application/vnd.ms-word.document.macroenabled.12"
        | "application/vnd.openxmlformats-officedocument.wordprocessingml.template" => {
            Some(Kind::Word)
        }
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
        | "application/vnd.ms-excel.sheet.macroenabled.12"
        | "application/vnd.openxmlformats-officedocument.spreadsheetml.template" => {
            Some(Kind::Excel)
        }
        "application/vnd.openxmlformats-officedocument.presentationml.presentation"
        | "application/vnd.ms-powerpoint.presentation.macroenabled.12"
        | "application/vnd.openxmlformats-officedocument.presentationml.slideshow"
        | "application/vnd.openxmlformats-officedocument.presentationml.template" => {
            Some(Kind::PowerPoint)
        }
        _ => None,
    };
    by_mime.or_else(|| {
        let extension = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "docx" | "docm" | "dotx" | "dotm" => Some(Kind::Word),
            "xlsx" | "xlsm" | "xltx" | "xltm" => Some(Kind::Excel),
            "pptx" | "pptm" | "ppsx" | "ppsm" | "potx" | "potm" => Some(Kind::PowerPoint),
            _ => None,
        }
    })
}

/// A document read into the reader's blocks.
#[derive(Debug)]
pub struct Opened {
    pub document: Document,
    /// The text, for Copy: paragraphs apart by a blank line, a table's
    /// cells by tabs. Empty for a workbook, whose grid is not copied whole.
    pub text: String,
    /// Words in a Word file, slides in a presentation, sheets in a workbook.
    pub count: usize,
    pub package: Arc<Package>,
}

/// Reads `path` as `kind`.
pub fn open(path: &Path, kind: Kind) -> std::io::Result<Opened> {
    if std::fs::metadata(path)?.len() > MAX_FILE_BYTES {
        return Err(invalid("Office file exceeds in-app reader size limit"));
    }
    let mut zip = ZipArchive::new(File::open(path)?).map_err(zip_error)?;
    let package = Arc::new(Package::new(path.to_path_buf()));
    let (document, text, count) = match kind {
        Kind::Word => docx::read(&mut zip)?,
        Kind::PowerPoint => pptx::read(&mut zip)?,
        Kind::Excel => xlsx::read(&mut zip)?,
    };
    Ok(Opened {
        document,
        text,
        count,
        package,
    })
}

/// What the reader shows when the file turns out not to be readable after
/// all, once it has opened.
pub fn unreadable() -> Document {
    let mut out = Out::default();
    out.add(Block::Paragraph(note(
        "This file could not be read here. Open it in its app to see it.",
    )));
    out.finish()
}

fn invalid(message: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message.to_owned())
}

fn zip_error(error: zip::result::ZipError) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string())
}

type Zip = ZipArchive<File>;

/// A part of the zip, inflated as it is read, through the size cap.
fn part<'a>(zip: &'a mut Zip, name: &str) -> Option<impl BufRead + 'a> {
    let file = zip.by_name(name).ok()?;
    Some(BufReader::with_capacity(
        64 << 10,
        file.take(MAX_PART_BYTES),
    ))
}

/// A part's relationships: each id's target, resolved against the part's
/// folder, and whether it lies outside the package (a web link).
fn relationships(zip: &mut Zip, part_name: &str) -> HashMap<String, (String, bool)> {
    let (folder, file) = match part_name.rfind('/') {
        Some(at) => (&part_name[..at], &part_name[at + 1..]),
        None => ("", part_name),
    };
    let rels = if folder.is_empty() {
        format!("_rels/{file}.rels")
    } else {
        format!("{folder}/_rels/{file}.rels")
    };
    let mut out = HashMap::new();
    let Some(source) = part(zip, &rels) else {
        return out;
    };
    let mut reader = xml::reader(source);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(
                quick_xml::events::Event::Empty(element) | quick_xml::events::Event::Start(element),
            ) if element.local_name().as_ref() == b"Relationship" => {
                let (Some(id), Some(target)) =
                    (xml::attr(&element, b"Id"), xml::attr(&element, b"Target"))
                else {
                    continue;
                };
                let external = xml::attr(&element, b"TargetMode")
                    .is_some_and(|mode| mode.eq_ignore_ascii_case("external"));
                let target = if external {
                    target
                } else {
                    resolve(folder, &target)
                };
                out.insert(id, (target, external));
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// `target` taken from `folder`, as a path inside the zip: `../media/a.png`
/// from `ppt/slides` is `ppt/media/a.png`, and `/word/a.xml` is absolute.
fn resolve(folder: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        folder.split('/').filter(|part| !part.is_empty()).collect()
    };
    for piece in target.split('/') {
        match piece {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            piece => parts.push(piece),
        }
    }
    parts.join("/")
}

/// A picture's zip path as the reader's blocks name it.
pub const PICTURE_PREFIX: &str = "zip:";

/// The file a document came from, for its pictures. Each is copied out of
/// the zip on a thread of the document's own the first time it comes near
/// the screen, into a folder of the document's own that goes when the reader
/// closes, so the app's picture loader decodes it off the interface thread at
/// the size it is drawn and lets it go once it scrolls away, as it does a
/// photo in a chat. Nothing about a picture is done on the interface thread
/// but asking for it, so scrolling onto one never holds a frame up.
pub struct Package {
    path: PathBuf,
    folder: OnceLock<Option<tempfile::TempDir>>,
    pictures: Arc<Mutex<HashMap<String, Picture>>>,
    /// The thread copying pictures out, started by the first one asked for
    /// and ended when the document closes.
    queue: Mutex<Option<std::sync::mpsc::Sender<(String, PathBuf)>>>,
    ctx: OnceLock<egui::Context>,
}

/// A picture of the document, as far as it has been copied out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picture {
    /// Being copied out; its room is kept.
    Pending,
    Ready(PathBuf),
    /// Missing, too large, or in a format the app does not draw (EMF, WMF,
    /// TIFF).
    Missing,
}

impl std::fmt::Debug for Package {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Package").field("path", &self.path).finish()
    }
}

impl Package {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            folder: OnceLock::new(),
            pictures: Arc::new(Mutex::new(HashMap::new())),
            queue: Mutex::new(None),
            ctx: OnceLock::new(),
        }
    }

    /// The picture at `src` (a block's `zip:` name): a file once it is
    /// copied out, which the first ask starts on the document's own thread.
    pub fn picture(&self, ctx: &egui::Context, src: &str) -> Picture {
        let Some(name) = src.strip_prefix(PICTURE_PREFIX) else {
            return Picture::Missing;
        };
        let Some(extension) = drawable(name) else {
            return Picture::Missing;
        };
        let _ = self.ctx.set(ctx.clone());
        let Ok(mut pictures) = self.pictures.lock() else {
            return Picture::Missing;
        };
        if let Some(known) = pictures.get(name) {
            return known.clone();
        }
        let Some(folder) = self
            .folder
            .get_or_init(|| {
                tempfile::Builder::new()
                    .prefix("zeus-office-")
                    .tempdir()
                    .ok()
            })
            .as_ref()
        else {
            pictures.insert(name.to_owned(), Picture::Missing);
            return Picture::Missing;
        };
        let file = folder
            .path()
            .join(format!("{}.{extension}", pictures.len()));
        let sent = self.queue.lock().ok().is_some_and(|mut queue| {
            let sender = queue.get_or_insert_with(|| self.start(ctx));
            sender.send((name.to_owned(), file)).is_ok()
        });
        let state = if sent {
            Picture::Pending
        } else {
            Picture::Missing
        };
        pictures.insert(name.to_owned(), state.clone());
        state
    }

    /// The thread that copies pictures out of the zip, one at a time with
    /// the zip kept open, until the document closes.
    fn start(&self, ctx: &egui::Context) -> std::sync::mpsc::Sender<(String, PathBuf)> {
        let (sender, receiver) = std::sync::mpsc::channel::<(String, PathBuf)>();
        let path = self.path.clone();
        let pictures = Arc::clone(&self.pictures);
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("office-pictures".into())
            .spawn(move || {
                let mut zip = File::open(&path)
                    .ok()
                    .and_then(|file| ZipArchive::new(file).ok());
                while let Ok((name, file)) = receiver.recv() {
                    let copied = zip
                        .as_mut()
                        .is_some_and(|zip| copy_picture(zip, &name, &file));
                    if let Ok(mut pictures) = pictures.lock() {
                        pictures.insert(
                            name,
                            if copied {
                                Picture::Ready(file)
                            } else {
                                Picture::Missing
                            },
                        );
                    }
                    ctx.request_repaint();
                }
            });
        if spawned.is_err() {
            // No thread: every picture stays missing rather than pending.
            return std::sync::mpsc::channel().0;
        }
        sender
    }
}

impl Drop for Package {
    /// Ends the copying thread and lets the picture loader drop what it
    /// decoded for this document; the folder and its copies go with it.
    fn drop(&mut self) {
        if let Ok(queue) = self.queue.get_mut() {
            queue.take();
        }
        let Some(ctx) = self.ctx.get() else {
            return;
        };
        if let Ok(pictures) = self.pictures.lock() {
            for picture in pictures.values() {
                if let Picture::Ready(path) = picture {
                    crate::image_cache::forget(ctx, &crate::util::image_uri(path));
                }
            }
        }
    }
}

/// A drawing's extent (`cx` and `cy`, in English Metric Units) as its width
/// and height in points; `None` when it is missing or makes no sense.
fn extent(element: &quick_xml::events::BytesStart<'_>) -> Option<[f32; 2]> {
    const EMU_PER_POINT: f64 = 12_700.0;
    let side = |key: &[u8]| {
        xml::attr(element, key)
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|value| (1..=50_000 * 12_700).contains(value))
            .map(|value| (value as f64 / EMU_PER_POINT) as f32)
    };
    Some([side(b"cx")?, side(b"cy")?])
}

/// The extension a picture is drawn under, when the app draws it. Not SVG:
/// its renderer reads whatever file or network share an `<image>` in it
/// names. Office keeps a PNG beside each SVG, and names that one first.
fn drawable(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    ["png", "jpg", "jpeg", "gif", "webp"]
        .into_iter()
        .find(|extension| {
            lower
                .rsplit_once('.')
                .is_some_and(|(_, found)| found == *extension)
        })
}

fn copy_picture(zip: &mut Zip, name: &str, to: &Path) -> bool {
    let mut copy = || -> std::io::Result<()> {
        let file = zip.by_name(name).map_err(zip_error)?;
        if file.size() > MAX_PICTURE_BYTES {
            return Err(invalid("Picture too large"));
        }
        let mut out = File::create(to)?;
        std::io::copy(&mut file.take(MAX_PICTURE_BYTES), &mut out)?;
        Ok(())
    };
    copy().is_ok()
}

/// The most blocks one document becomes; the rest is cut with a note.
const MAX_BLOCKS: usize = 200_000;

/// Blocks as a reader collects them: list items into nested lists, headings
/// and bookmarks into anchors.
#[derive(Default)]
struct Out {
    blocks: Vec<Block>,
    anchors: Vec<(String, usize)>,
    /// The list being built and whether it is numbered.
    list: Option<Vec<Item>>,
    ordered: bool,
    /// Bookmarks that lead to the next block.
    marks: Vec<String>,
    slugs: std::collections::HashSet<String>,
    cut: bool,
}

/// List levels deeper than this sit at this level.
const MAX_LEVEL: u8 = 8;

impl Out {
    fn full(&self) -> bool {
        self.blocks.len() >= MAX_BLOCKS
    }

    fn add(&mut self, block: Block) {
        if self.full() {
            self.cut = true;
            return;
        }
        let index = self.blocks.len();
        for name in self.marks.drain(..) {
            self.anchors.push((name, index));
        }
        self.blocks.push(block);
    }

    fn push(&mut self, block: Block) {
        self.flush_list();
        self.add(block);
    }

    fn flush_list(&mut self) {
        if let Some(items) = self.list.take() {
            let start = self.ordered.then_some(1);
            self.add(Block::List { start, items });
        }
    }

    fn mark(&mut self, name: String) {
        if !name.is_empty() && !name.starts_with('_') {
            self.marks.push(name);
        }
    }

    fn paragraph(&mut self, text: Inline) {
        if !text.is_blank() {
            self.push(Block::Paragraph(text));
        }
    }

    fn heading(&mut self, level: u8, text: Inline) {
        if text.is_blank() {
            return;
        }
        let base = slug_of(&text.text);
        let mut anchor = base.clone();
        let mut n = 1;
        while !self.slugs.insert(anchor.clone()) {
            anchor = format!("{base}-{n}");
            n += 1;
        }
        self.flush_list();
        if !self.full() {
            self.anchors.push((anchor.clone(), self.blocks.len()));
        }
        self.add(Block::Heading {
            level: level.clamp(1, 6),
            text,
            anchor,
        });
    }

    /// A list item at `level` (0 is the outermost).
    fn item(&mut self, level: u8, ordered: bool, blocks: Vec<Block>) {
        if self.list.is_none() {
            self.ordered = ordered;
        }
        let items = self.list.get_or_insert_with(Vec::new);
        insert(items, level.min(MAX_LEVEL), ordered, blocks);
    }

    fn finish(mut self) -> Document {
        self.flush_list();
        if self.cut {
            self.blocks.push(Block::Paragraph(note(
                "The rest of this file is not shown here. Open it in its app to see all of it.",
            )));
        }
        Document {
            blocks: self.blocks,
            anchors: self.anchors,
        }
    }
}

fn insert(items: &mut Vec<Item>, level: u8, ordered: bool, blocks: Vec<Block>) {
    if level == 0 || items.is_empty() {
        items.push(Item { task: None, blocks });
        return;
    }
    let last = items.last_mut().expect("not empty");
    if !matches!(last.blocks.last(), Some(Block::List { .. })) {
        last.blocks.push(Block::List {
            start: ordered.then_some(1),
            items: Vec::new(),
        });
    }
    if let Some(Block::List { items, .. }) = last.blocks.last_mut() {
        insert(items, level - 1, ordered, blocks);
    }
}

fn note(text: &str) -> Inline {
    let mut inline = Inline::default();
    inline.push(
        text,
        &crate::markdown::Style {
            emphasis: true,
            ..Default::default()
        },
    );
    inline
}

/// The blocks' text, for Copy: a paragraph a line with a blank line between,
/// list items marked, a table's cells apart by tabs.
fn plain(blocks: &[Block], depth: usize, out: &mut String) {
    for block in blocks {
        match block {
            Block::Heading { text, .. } | Block::Paragraph(text) => {
                out.push_str(&text.text);
                out.push_str("\n\n");
            }
            Block::List { items, .. } => {
                for item in items {
                    out.push_str(&"  ".repeat(depth));
                    out.push_str("- ");
                    let mut inner = String::new();
                    plain(&item.blocks, depth + 1, &mut inner);
                    out.push_str(inner.trim_start());
                    while out.ends_with("\n\n") {
                        out.pop();
                    }
                }
                out.push('\n');
            }
            Block::Table { head, rows, .. } => {
                for row in std::iter::once(head).chain(rows) {
                    let cells: Vec<&str> = row.iter().map(|cell| cell.text.as_str()).collect();
                    out.push_str(&cells.join("\t"));
                    out.push('\n');
                }
                out.push('\n');
            }
            Block::Quote { blocks, .. } | Block::Indent(blocks) => plain(blocks, depth, out),
            _ => {}
        }
    }
}

/// The words in the blocks' text, as a word processor counts them.
fn words(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|block| match block {
            Block::Heading { text, .. } | Block::Paragraph(text) => {
                text.text.split_whitespace().count()
            }
            Block::List { items, .. } => items.iter().map(|item| words(&item.blocks)).sum(),
            Block::Table { head, rows, .. } => std::iter::once(head)
                .chain(rows)
                .flatten()
                .map(|cell| cell.text.split_whitespace().count())
                .sum(),
            Block::Quote { blocks, .. } | Block::Indent(blocks) => words(blocks),
            _ => 0,
        })
        .sum()
}

fn text_of(document: &Document) -> String {
    let mut text = String::new();
    plain(&document.blocks, 0, &mut text);
    let end = text.trim_end().len();
    text.truncate(end);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pictures_size_is_read_in_points_and_nonsense_is_left_out() {
        let element = |cx: &str, cy: &str| {
            let mut start = quick_xml::events::BytesStart::new("wp:extent");
            start.push_attribute(("cx", cx));
            start.push_attribute(("cy", cy));
            start
        };
        assert_eq!(extent(&element("914400", "457200")), Some([72.0, 36.0]));
        assert_eq!(extent(&element("0", "457200")), None);
        assert_eq!(extent(&element("-5", "457200")), None);
        assert_eq!(extent(&element("914400", "lots")), None);
        assert_eq!(extent(&element("914400", "99999999999")), None);
    }

    /// An SVG can name any file on this computer or a share on a network, and
    /// the renderer would open it.
    #[test]
    fn a_picture_that_can_name_other_files_is_not_drawn() {
        assert_eq!(drawable("word/media/image1.PNG"), Some("png"));
        assert_eq!(drawable("word/media/image1.svg"), None);
        assert_eq!(drawable("word/media/image1.SVG"), None);
    }

    #[test]
    fn office_files_are_known_by_name_or_type() {
        assert_eq!(kind_of("Report.DOCX", ""), Some(Kind::Word));
        assert_eq!(kind_of("budget.xlsx", ""), Some(Kind::Excel));
        assert_eq!(kind_of("deck.pptx", ""), Some(Kind::PowerPoint));
        assert_eq!(
            kind_of(
                "file",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
            ),
            Some(Kind::Excel)
        );
        assert_eq!(kind_of("old.doc", "application/msword"), None);
        assert_eq!(kind_of("notes.md", "text/markdown"), None);
    }

    /// A zip of `parts`, written to a temporary file.
    fn package(parts: &[(&str, &str)]) -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::new().expect("a temporary file");
        let mut zip = zip::ZipWriter::new(file.reopen().expect("the file"));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, text) in parts {
            zip.start_file(*name, options).expect("a part");
            std::io::Write::write_all(&mut zip, text.as_bytes()).expect("written");
        }
        zip.finish().expect("a zip");
        file
    }

    const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

    #[test]
    fn a_word_document_reads_into_blocks() {
        let document = format!(
            r#"<w:document {W}><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Plan &amp; budget</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Bold</w:t></w:r><w:r><w:t xml:space="preserve"> and </w:t></w:r><w:hyperlink r:id="rLink"><w:r><w:t>a link</w:t></w:r></w:hyperlink><w:del><w:r><w:delText>gone</w:delText></w:r></w:del></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>First</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Inner</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>Both</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:r><w:drawing><wp:docPr xmlns:wp="x" id="1" name="p" descr="A chart"/><a:blip xmlns:a="y" r:embed="rPic"/></w:drawing></w:r></w:p>
<w:sectPr><w:pgSz/></w:sectPr></w:body></w:document>"#
        );
        let styles = format!(
            r#"<w:styles {W}><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style></w:styles>"#
        );
        let numbering = format!(
            r#"<w:numbering {W}><w:abstractNum w:abstractNumId="7"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="7"/></w:num></w:numbering>"#
        );
        let rels = r#"<Relationships><Relationship Id="rLink" Target="https://example.com/" TargetMode="External"/><Relationship Id="rPic" Target="media/image1.png"/></Relationships>"#;
        let file = package(&[
            ("word/document.xml", &document),
            ("word/styles.xml", &styles),
            ("word/numbering.xml", &numbering),
            ("word/_rels/document.xml.rels", rels),
        ]);
        let opened = open(file.path(), Kind::Word).expect("read");
        let blocks = &opened.document.blocks;
        assert!(
            matches!(&blocks[0], Block::Heading { level: 1, text, anchor } if text.text == "Plan & budget" && anchor == "plan--budget")
        );
        let Block::Paragraph(text) = &blocks[1] else {
            panic!("a paragraph: {:?}", blocks[1]);
        };
        assert_eq!(text.text, "Bold and a link");
        assert!(text.runs[0].style.strong);
        assert_eq!(text.link_at(10), Some("https://example.com/"));
        let Block::List {
            start: Some(1),
            items,
        } = &blocks[2]
        else {
            panic!("a numbered list: {:?}", blocks[2]);
        };
        assert_eq!(items.len(), 1);
        assert!(
            matches!(&items[0].blocks[1], Block::List { start: None, items } if items.len() == 1)
        );
        let Block::Table { head, rows, .. } = &blocks[3] else {
            panic!("a table: {:?}", blocks[3]);
        };
        assert_eq!(head.len(), 2);
        assert_eq!(rows[0][0].text, "Both");
        assert!(
            matches!(&blocks[4], Block::Images(images) if images[0].src == "zip:word/media/image1.png" && images[0].alt == "A chart")
        );
        assert_eq!(opened.count, 12);
        assert!(opened.text.starts_with("Plan & budget\n\nBold and a link"));
    }

    #[test]
    fn a_presentation_reads_slide_by_slide() {
        let p = r#"xmlns:p="p" xmlns:a="a" xmlns:r="r""#;
        let presentation = format!(
            r#"<p:presentation {p}><p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId3"/></p:sldIdLst></p:presentation>"#
        );
        let rels = r#"<Relationships><Relationship Id="rId3" Target="slides/slide2.xml"/><Relationship Id="rId2" Target="slides/slide1.xml"/></Relationships>"#;
        let first = format!(
            r#"<p:sld {p}><p:cSld><p:spTree>
<p:sp><p:nvSpPr><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="2000"/></a:xfrm></p:spPr>
<p:txBody><a:p><a:r><a:rPr b="1"/><a:t>Point</a:t></a:r></a:p><a:p><a:pPr lvl="1"/><a:r><a:t>Detail</a:t></a:r></a:p></p:txBody></p:sp>
<p:sp><p:nvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>Hello</a:t></a:r></a:p></p:txBody></p:sp>
<p:sp><p:nvSpPr><p:nvPr><p:ph type="sldNum"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>1</a:t></a:r></a:p></p:txBody></p:sp>
</p:spTree></p:cSld></p:sld>"#
        );
        let second = format!(
            r#"<p:sld {p}><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>Plain words</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#
        );
        let file = package(&[
            ("ppt/presentation.xml", &presentation),
            ("ppt/_rels/presentation.xml.rels", rels),
            ("ppt/slides/slide1.xml", &first),
            ("ppt/slides/slide2.xml", &second),
        ]);
        let opened = open(file.path(), Kind::PowerPoint).expect("read");
        let blocks = &opened.document.blocks;
        assert_eq!(opened.count, 2);
        assert!(matches!(&blocks[0], Block::Heading { text, .. } if text.text == "1. Hello"));
        let Block::List { items, .. } = &blocks[1] else {
            panic!("bullet points: {:?}", blocks[1]);
        };
        assert!(
            matches!(&items[0].blocks[0], Block::Paragraph(text) if text.text == "Point" && text.runs[0].style.strong)
        );
        assert!(matches!(&items[0].blocks[1], Block::List { .. }));
        assert!(matches!(&blocks[2], Block::Rule));
        assert!(matches!(&blocks[3], Block::Heading { text, .. } if text.text == "Slide 2"));
        assert!(matches!(&blocks[4], Block::Paragraph(text) if text.text == "Plain words"));
        assert!(!opened.text.contains("\n1\n"));
    }

    #[test]
    fn a_workbook_reads_its_visible_sheets() {
        let x = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
        let workbook = format!(
            r#"<workbook {x}><sheets><sheet name="Sales" sheetId="1" r:id="rId1"/><sheet name="Secret" sheetId="2" state="hidden" r:id="rId2"/></sheets></workbook>"#
        );
        let rels = r#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Target="sharedStrings.xml"/><Relationship Id="rId4" Target="styles.xml"/></Relationships>"#;
        let shared = format!(
            r#"<sst {x}><si><t>Name</t></si><si><r><t>Ri</t></r><r><t>ch</t></r><rPh><t>ignored</t></rPh></si></sst>"#
        );
        let styles = format!(
            r#"<styleSheet {x}><numFmts><numFmt numFmtId="164" formatCode="0.0%"/></numFmts><cellXfs><xf numFmtId="0"/><xf numFmtId="164"/><xf numFmtId="14"/></cellXfs></styleSheet>"#
        );
        let sheet = format!(
            r#"<worksheet {x}><sheetData>
<row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row>
<row r="3"><c r="A3" s="1"><v>0.256</v></c><c r="B3" t="inlineStr"><is><t>inline</t></is></c><c r="C3" s="2"><v>45366</v></c><c r="D3" t="b"><v>1</v></c></row>
<row r="4" hidden="1"><c r="A4"><v>9</v></c></row>
</sheetData></worksheet>"#
        );
        let file = package(&[
            ("xl/workbook.xml", &workbook),
            ("xl/_rels/workbook.xml.rels", rels),
            ("xl/sharedStrings.xml", &shared),
            ("xl/styles.xml", &styles),
            ("xl/worksheets/sheet1.xml", &sheet),
            ("xl/worksheets/sheet2.xml", &sheet),
        ]);
        let opened = open(file.path(), Kind::Excel).expect("read");
        assert_eq!(opened.count, 1);
        let blocks = &opened.document.blocks;
        assert!(matches!(&blocks[0], Block::Heading { text, .. } if text.text == "Sales"));
        let Block::Sheet(sheet) = &blocks[1] else {
            panic!("a sheet: {:?}", blocks[1]);
        };
        assert_eq!(sheet.rows(), 2);
        assert_eq!(sheet.number(1), 3);
        assert_eq!(sheet.columns.len(), 4);
        let shown = |row: usize| -> Vec<(u16, String, bool)> {
            sheet
                .row(row)
                .iter()
                .map(|cell| {
                    let (text, number) = sheet.display(*cell);
                    (cell.column, text.into_owned(), number)
                })
                .collect()
        };
        assert_eq!(
            shown(0),
            vec![(0, "Name".to_owned(), false), (2, "Rich".to_owned(), false)]
        );
        assert_eq!(
            shown(1),
            vec![
                (0, "25.6%".to_owned(), true),
                (1, "inline".to_owned(), false),
                (2, "2024-03-15".to_owned(), true),
                (3, "TRUE".to_owned(), false),
            ]
        );
        assert_eq!(
            sheet.text(),
            "Name\t\tRich\n25.6%\tinline\t2024-03-15\tTRUE\n"
        );
    }

    #[test]
    fn a_file_that_is_not_a_package_is_refused() {
        let mut file = tempfile::NamedTempFile::new().expect("a temporary file");
        std::io::Write::write_all(&mut file, b"not a zip").expect("written");
        assert!(open(file.path(), Kind::Word).is_err());
        let empty = package(&[("other.xml", "<x/>")]);
        assert!(open(empty.path(), Kind::Word).is_err());
        assert!(open(empty.path(), Kind::Excel).is_err());
    }

    #[test]
    fn targets_resolve_inside_the_zip() {
        assert_eq!(
            resolve("ppt/slides", "../media/image1.png"),
            "ppt/media/image1.png"
        );
        assert_eq!(resolve("word", "media/a.jpeg"), "word/media/a.jpeg");
        assert_eq!(resolve("word", "/customXml/item.xml"), "customXml/item.xml");
        assert_eq!(resolve("", "word/document.xml"), "word/document.xml");
    }
}
