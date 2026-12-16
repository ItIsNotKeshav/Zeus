//! The link reader: a link from a chat opens inside Zeus as just its
//! article (title, byline, pictures and text), like a reading view, with a
//! way out to the browser for everything else.
//!
//! Nothing here runs a page. A page is fetched as text with the link
//! preview's guards (web addresses only, no address on this computer's own
//! network, capped size, time and redirects, no cookies, no referrer), read
//! by a small HTML reader that keeps no scripts, styles, frames or controls
//! ([`html`]), and turned into plain blocks of styled text ([`extract`]).
//! Pictures come later, one by one as they scroll near, through the same
//! guards. All of it happens on a thread of its own, never the window's.

pub mod extract;
mod fetch;
pub mod html;

use std::collections::HashMap;
use std::sync::Arc;

pub use fetch::{Picture, forget_pictures, page, picture};
#[cfg(any(test, feature = "demo"))]
pub use fetch::{seed, seed_picture};

/// How a run of text is set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
}

/// A run of text, and the link it belongs to, by its place in
/// [`Article::links`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: Style,
    pub link: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Bullet,
    Number(u32),
}

/// One block of an article, top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph(Vec<Span>),
    Quote(Vec<Span>),
    Item {
        marker: Marker,
        depth: u8,
        spans: Vec<Span>,
    },
    Code(String),
    Image {
        src: String,
        caption: Option<String>,
        alt: String,
    },
    Caption(String),
    Rule,
}

/// A page read as an article.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Article {
    pub title: String,
    pub site: String,
    pub byline: Option<String>,
    pub published: Option<String>,
    /// The page's own picture, when the text does not show it already.
    pub lead_image: Option<String>,
    pub blocks: Vec<Block>,
    pub links: Vec<String>,
    pub words: usize,
    pub text_chars: usize,
}

impl Article {
    /// Minutes to read at an unhurried pace, at least one.
    pub fn minutes(&self) -> usize {
        self.words.div_ceil(230).max(1)
    }
}

/// Why a page shows no article.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The page draws itself with scripts, or has too little text.
    NoArticle,
    /// A file the reader does not show, such as a PDF or a video: its kind.
    File(String),
    /// The address is on this computer or its own network.
    NotPublic,
    /// Not a web address.
    NotWeb,
    TimedOut,
    /// The site answered with this error code.
    Status(u16),
    /// The page is larger than the reader takes.
    TooLarge,
    /// The site could not be reached.
    Unreachable,
}

/// What the reader has for a page it could not read as an article: what
/// the page says about itself, if anything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub title: Option<String>,
    pub site: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
}

/// A fetched link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Article(Article),
    /// A picture on its own.
    Picture(String),
    Unreadable {
        reason: Reason,
        summary: Summary,
    },
}

/// Where a link stands in the reader.
#[derive(Clone, Debug)]
pub enum State {
    Loading,
    Ready(Arc<Page>),
}

/// The reader as it is open: the pages visited, the newest last, and the
/// pictures shown so far.
pub struct ReaderView {
    pub stack: Vec<String>,
    /// When the shown page last changed, for its fade in.
    pub changed: f64,
    pub textures: HashMap<String, Texture>,
}

pub enum Texture {
    Ready(egui::TextureHandle),
    Failed,
}

impl ReaderView {
    pub fn new(url: String, now: f64) -> Self {
        Self {
            stack: vec![url],
            changed: now,
            textures: HashMap::new(),
        }
    }

    pub fn current(&self) -> &str {
        self.stack.last().map_or("", String::as_str)
    }
}

/// The host of `url` without `www.`, for headers.
pub fn host(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .map(|host| host.strip_prefix("www.").unwrap_or(&host).to_owned())
        .unwrap_or_default()
}

/// Whether the reader opens `url` at all: a web address.
pub fn readable(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}
