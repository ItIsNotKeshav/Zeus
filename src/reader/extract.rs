//! Finds an article in a parsed page and turns it into plain blocks of
//! styled text and pictures, the way reading views do: every element that
//! holds sentences scores its ancestors, the best-scoring one (with the
//! siblings that read like it) is the article, and menus, sharing bars,
//! comments and other furniture are dropped on the way.

use super::html::{Document, Kind, NodeId};
use super::{Article, Block, Marker, Span, Style};

/// Below this much text the page is not taken for an article.
const MIN_ARTICLE_CHARS: usize = 220;
/// The most blocks and characters one article may hold.
const MAX_BLOCKS: usize = 6_000;
const MAX_CHARS: usize = 800_000;

/// What a page says about itself in its head and markup.
#[derive(Debug, Default, Clone)]
pub struct Meta {
    pub title: Option<String>,
    pub site: Option<String>,
    pub byline: Option<String>,
    pub published: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
}

/// Reads [`Meta`] from the page's `meta` elements, title and markup.
pub fn meta(doc: &Document, base: &reqwest::Url) -> Meta {
    let mut metas: Vec<(String, &str)> = Vec::new();
    for id in 0..doc.nodes.len() {
        if doc.tag(id) != Some("meta") {
            continue;
        }
        let key = doc
            .attr(id, "property")
            .or_else(|| doc.attr(id, "name"))
            .or_else(|| doc.attr(id, "itemprop"));
        if let (Some(key), Some(content)) = (key, doc.attr(id, "content")) {
            metas.push((key.trim().to_ascii_lowercase(), content));
        }
    }
    let first = |keys: &[&str]| {
        keys.iter().find_map(|wanted| {
            metas
                .iter()
                .filter(|(key, _)| key == wanted)
                .find_map(|(_, value)| clean(value))
        })
    };
    let title =
        first(&["og:title", "twitter:title"]).or_else(|| doc.title.as_deref().and_then(clean));
    let byline = first(&["author", "article:author", "parsely-author", "dc.creator"])
        .filter(|author| !author.starts_with("http"))
        .or_else(|| byline_in_markup(doc));
    let published = first(&[
        "article:published_time",
        "datepublished",
        "pubdate",
        "date",
        "dc.date",
        "parsely-pub-date",
    ])
    .or_else(|| {
        (0..doc.nodes.len())
            .find(|&id| doc.tag(id) == Some("time") && doc.attr(id, "datetime").is_some())
            .and_then(|id| doc.attr(id, "datetime").map(str::to_owned))
    })
    .and_then(|date| format_date(&date));
    Meta {
        title,
        site: first(&["og:site_name", "application-name"]),
        byline,
        published,
        description: first(&["og:description", "twitter:description", "description"]),
        image: first(&["og:image", "og:image:url", "twitter:image"])
            .and_then(|image| resolve(&image, base)),
    }
}

/// A byline the page marks up but does not name in its head.
fn byline_in_markup(doc: &Document) -> Option<String> {
    (0..doc.nodes.len()).find_map(|id| {
        doc.tag(id)?;
        let rel = doc.attr(id, "rel").unwrap_or("");
        let itemprop = doc.attr(id, "itemprop").unwrap_or("");
        let class = doc.attr(id, "class").unwrap_or("").to_ascii_lowercase();
        let marked = rel == "author"
            || itemprop == "author"
            || class
                .split_whitespace()
                .any(|c| c == "byline" || c == "author");
        if !marked {
            return None;
        }
        let text = doc.text(id);
        let text = text
            .trim_start_matches("By ")
            .trim_start_matches("by ")
            .trim();
        (2..=80)
            .contains(&text.chars().count())
            .then(|| text.to_owned())
    })
}

/// `2026-12-11T09:00:00Z` and the like as `11 Dec 2026`.
pub fn format_date(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let mut parts = raw.get(..10)?.split('-');
    let year: u32 = parts.next()?.parse().ok()?;
    let month: usize = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let name = MONTHS.get(month.checked_sub(1)?)?;
    (1..=31)
        .contains(&day)
        .then(|| format!("{day} {name} {year}"))
}

fn clean(text: &str) -> Option<String> {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let capped: String = words.chars().take(400).collect();
    (!capped.is_empty()).then_some(capped)
}

/// `value` against the page's address, kept only if it is a web address.
pub fn resolve(value: &str, base: &reqwest::Url) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.starts_with("data:") || value.starts_with("javascript:") {
        return None;
    }
    let url = base.join(value).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.into())
}

// Class and id words.
const UNLIKELY: &[&str] = &[
    "-ad-",
    "ad-break",
    "adbox",
    "advert",
    "banner",
    "breadcrumb",
    "combx",
    "comment",
    "community",
    "consent",
    "cookie",
    "cover-wrap",
    "disqus",
    "footer",
    "gdpr",
    "legends",
    "menu",
    "modal",
    "newsletter",
    "outbrain",
    "pager",
    "pagination",
    "popup",
    "promo",
    "related",
    "remark",
    "replies",
    "rss",
    "share",
    "sharing",
    "shoutbox",
    "sidebar",
    "signup",
    "skyscraper",
    "social",
    "sponsor",
    "subscribe",
    "supplemental",
    "taboola",
    "toolbar",
    "masthead",
    "nav",
    "skip-link",
    "paywall",
    "recommend",
];
const MAYBE: &[&str] = &[
    "and", "article", "body", "column", "content", "main", "shadow", "story", "entry", "post",
    "text", "blog",
];
const POSITIVE: &[&str] = &[
    "article", "body", "content", "entry", "hentry", "h-entry", "main", "page", "post", "text",
    "blog", "story", "prose",
];
const NEGATIVE: &[&str] = &[
    "-ad-",
    "hidden",
    "banner",
    "combx",
    "comment",
    "com-",
    "contact",
    "foot",
    "footer",
    "footnote",
    "gdpr",
    "masthead",
    "media",
    "meta",
    "outbrain",
    "promo",
    "related",
    "scroll",
    "share",
    "shoutbox",
    "sidebar",
    "skyscraper",
    "sponsor",
    "shopping",
    "tags",
    "tool",
    "widget",
    "newsletter",
    "subscribe",
];
const DROPPED_TAGS: &[&str] = &[
    "nav", "aside", "footer", "form", "input", "label", "fieldset", "option", "head", "link",
    "meta", "base", "menu",
];
const DROPPED_ROLES: &[&str] = &[
    "navigation",
    "complementary",
    "contentinfo",
    "banner",
    "dialog",
    "alertdialog",
    "alert",
    "menu",
    "menubar",
    "search",
];

/// Everything the scoring and the block writer need about a page.
struct Reader<'a> {
    doc: &'a Document,
    /// Elements dropped from the page, and with them their contents.
    dropped: Vec<bool>,
    score: Vec<f32>,
    scored: Vec<bool>,
    text_len: Vec<usize>,
    link_len: Vec<usize>,
}

impl<'a> Reader<'a> {
    fn new(doc: &'a Document) -> Self {
        let n = doc.nodes.len();
        let mut reader = Self {
            doc,
            dropped: vec![false; n],
            score: vec![0.0; n],
            scored: vec![false; n],
            text_len: vec![0; n],
            link_len: vec![0; n],
        };
        reader.measure();
        reader
    }

    fn class_id(&self, id: NodeId) -> String {
        let class = self.doc.attr(id, "class").unwrap_or("");
        let ident = self.doc.attr(id, "id").unwrap_or("");
        format!("{class} {ident}").to_ascii_lowercase()
    }

    /// Text and link text below each element, counted once from the leaves.
    fn measure(&mut self) {
        // Children always come after their parent, so going backwards sees
        // every child before its parent.
        for id in (0..self.doc.nodes.len()).rev() {
            match &self.doc.nodes[id].kind {
                Kind::Text(text) => {
                    self.text_len[id] = text.split_whitespace().map(|w| w.len() + 1).sum();
                }
                Kind::Element { tag, .. } => {
                    let mut text = 0;
                    let mut link = 0;
                    for &child in self.doc.children(id) {
                        if self.dropped[child] {
                            continue;
                        }
                        text += self.text_len[child];
                        link += self.link_len[child];
                    }
                    if &**tag == "a" {
                        link = text;
                    }
                    self.text_len[id] = text;
                    self.link_len[id] = link;
                }
            }
        }
    }

    fn link_density(&self, id: NodeId) -> f32 {
        let text = self.text_len[id];
        if text == 0 {
            return 0.0;
        }
        self.link_len[id] as f32 / text as f32
    }

    /// Drops what never belongs to an article: navigation, asides, forms,
    /// hidden elements and anything named like site furniture. With `strict`
    /// off, only what is plainly hidden or not content goes.
    fn prune(&mut self, strict: bool) {
        self.dropped.iter_mut().for_each(|d| *d = false);
        for id in 0..self.doc.nodes.len() {
            if self.dropped[id] {
                continue;
            }
            let Some(tag) = self.doc.tag(id) else {
                continue;
            };
            let drop = self.hidden(id)
                || DROPPED_TAGS.contains(&tag)
                || self
                    .doc
                    .attr(id, "role")
                    .is_some_and(|role| DROPPED_ROLES.contains(&role))
                || (strict && self.unlikely(id, tag));
            if drop {
                for node in self.doc.descendants(id) {
                    self.dropped[node] = true;
                }
            }
        }
        self.measure();
    }

    fn hidden(&self, id: NodeId) -> bool {
        self.doc.attr(id, "hidden").is_some()
            || self.doc.attr(id, "aria-hidden") == Some("true")
            || self.doc.attr(id, "style").is_some_and(|style| {
                let style = style.to_ascii_lowercase().replace(' ', "");
                style.contains("display:none") || style.contains("visibility:hidden")
            })
    }

    fn unlikely(&self, id: NodeId, tag: &str) -> bool {
        if matches!(tag, "html" | "body" | "article" | "main" | "a" | "#root") {
            return false;
        }
        if tag == "header" {
            // A site's header; an article's own header holds its title, which
            // the reader shows itself.
            return true;
        }
        let words = self.class_id(id);
        if words.trim().is_empty() {
            return false;
        }
        UNLIKELY.iter().any(|w| words.contains(w)) && !MAYBE.iter().any(|w| words.contains(w))
    }

    fn class_weight(&self, id: NodeId) -> f32 {
        let mut weight = 0.0;
        for value in [self.doc.attr(id, "class"), self.doc.attr(id, "id")]
            .into_iter()
            .flatten()
        {
            let value = value.to_ascii_lowercase();
            if NEGATIVE.iter().any(|w| value.contains(w)) {
                weight -= 25.0;
            }
            if POSITIVE.iter().any(|w| value.contains(w)) {
                weight += 25.0;
            }
        }
        weight
    }

    fn initial_score(&self, id: NodeId) -> f32 {
        let base = match self.doc.tag(id).unwrap_or("") {
            "div" | "article" | "section" | "main" => 5.0,
            "pre" | "td" | "blockquote" => 3.0,
            "address" | "ol" | "ul" | "dl" | "dd" | "dt" | "li" | "form" => -3.0,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "th" => -5.0,
            _ => 0.0,
        };
        base + self.class_weight(id)
    }

    /// Whether an element holds sentences directly: a paragraph, or a `div`
    /// that holds text and no block of its own.
    fn holds_sentences(&self, id: NodeId) -> bool {
        match self.doc.tag(id) {
            Some("p" | "pre" | "td" | "blockquote" | "li") => true,
            Some("div" | "section") => {
                let has_text = self.doc.children(id).iter().any(|&child| {
                    matches!(&self.doc.nodes[child].kind, Kind::Text(t) if t.trim().len() > 20)
                });
                has_text
                    && !self.doc.children(id).iter().any(|&child| {
                        matches!(
                            self.doc.tag(child),
                            Some(
                                "p" | "div"
                                    | "section"
                                    | "table"
                                    | "ul"
                                    | "ol"
                                    | "pre"
                                    | "blockquote"
                                    | "figure"
                                    | "article"
                            )
                        )
                    })
            }
            _ => false,
        }
    }

    /// The element most likely to be the article, by readability's scores.
    fn best_candidate(&mut self) -> Option<NodeId> {
        let n = self.doc.nodes.len();
        let mut candidates = Vec::new();
        for id in 0..n {
            if self.dropped[id] || !self.holds_sentences(id) {
                continue;
            }
            let len = self.text_len[id];
            if len < 25 {
                continue;
            }
            let text = self.doc.text(id);
            let commas = text.matches([',', '，', '、', '،']).count();
            let points = 1.0 + commas as f32 + (len as f32 / 100.0).min(3.0);
            let mut ancestor = self.doc.parent(id);
            let mut level = 0;
            while let Some(node) = ancestor {
                if level >= 5 || self.doc.tag(node).is_none_or(|t| t == "#root") {
                    break;
                }
                if !self.scored[node] {
                    self.scored[node] = true;
                    self.score[node] = self.initial_score(node);
                    candidates.push(node);
                }
                let divider = match level {
                    0 => 1.0,
                    1 => 2.0,
                    _ => level as f32 * 3.0,
                };
                self.score[node] += points / divider;
                ancestor = self.doc.parent(node);
                level += 1;
            }
        }
        let mut best: Option<(NodeId, f32)> = None;
        for &id in &candidates {
            let score = self.score[id] * (1.0 - self.link_density(id));
            self.score[id] = score;
            if best.is_none_or(|(_, top)| score > top) {
                best = Some((id, score));
            }
        }
        let (mut top, _) = best?;
        // A candidate that is the lone child of its parent stands for it.
        while let Some(parent) = self.doc.parent(top) {
            let tag = self.doc.tag(parent).unwrap_or("");
            if matches!(tag, "body" | "html" | "#root") {
                break;
            }
            let siblings = self
                .doc
                .children(parent)
                .iter()
                .filter(|&&c| !self.dropped[c] && self.text_len[c] > 0)
                .count();
            if siblings != 1 {
                break;
            }
            top = parent;
        }
        Some(top)
    }

    /// The parts of the article: the candidate, or its parent's children
    /// that read like it when the article is split across siblings.
    fn article_parts(&self, top: NodeId) -> Vec<NodeId> {
        let Some(parent) = self.doc.parent(top) else {
            return vec![top];
        };
        if matches!(self.doc.tag(parent), Some("#root" | "html")) {
            return vec![top];
        }
        let threshold = (self.score[top] * 0.2).max(10.0);
        let top_class = self.doc.attr(top, "class").unwrap_or("");
        let mut parts = Vec::new();
        for &sibling in self.doc.children(parent) {
            if self.dropped[sibling] || self.doc.tag(sibling).is_none() {
                continue;
            }
            if sibling == top {
                parts.push(sibling);
                continue;
            }
            let mut bonus = 0.0;
            if !top_class.is_empty() && self.doc.attr(sibling, "class") == Some(top_class) {
                bonus = self.score[top] * 0.2;
            }
            let keep = (self.scored[sibling] && self.score[sibling] + bonus >= threshold)
                || (self.doc.tag(sibling) == Some("p") && {
                    let len = self.text_len[sibling];
                    let density = self.link_density(sibling);
                    (len > 80 && density < 0.25)
                        || (len > 0 && density == 0.0 && self.doc.text(sibling).contains(". "))
                });
            if keep {
                parts.push(sibling);
            }
        }
        parts
    }

    /// Whether a `div`, `section`, list or table inside the article looks
    /// like furniture: mostly links, pictures with no words, or controls.
    fn fishy(&self, id: NodeId) -> bool {
        let tag = self.doc.tag(id).unwrap_or("");
        if !matches!(tag, "div" | "section" | "ul" | "ol" | "table" | "header") {
            return false;
        }
        let weight = self.class_weight(id);
        if weight < 0.0 {
            return true;
        }
        let text = self.doc.text(id);
        if text.matches(',').count() >= 10 {
            return false;
        }
        let (mut p, mut img, mut li, mut embeds) = (0usize, 0usize, 0usize, 0usize);
        for node in self.doc.descendants(id) {
            match self.doc.tag(node) {
                Some("p") => p += 1,
                Some("img") => img += 1,
                Some("li") => li += 1,
                Some("iframe" | "object" | "embed") => embeds += 1,
                _ => {}
            }
        }
        let len = self.text_len[id];
        let density = self.link_density(id);
        let list = matches!(tag, "ul" | "ol");
        (img > 1 && (p as f32) / (img as f32) < 0.5 && len < 100)
            || (!list && li > p + 10)
            || (len < 25 && (img == 0 || img > 2))
            || (weight < 25.0 && density > 0.2 && len < 400 && !list)
            || (list && density > 0.6)
            || (weight >= 25.0 && density > 0.5)
            || (embeds > 1 && len < 75)
    }
}

/// Reads the article out of `doc`, or `None` when the page has too little
/// text to be one.
pub fn article(doc: &Document, base: &reqwest::Url, meta: &Meta) -> Option<Article> {
    let mut reader = Reader::new(doc);
    reader.prune(true);
    // A page that says where its article is.
    let marked = (0..doc.nodes.len()).find(|&id| {
        !reader.dropped[id]
            && (doc.attr(id, "itemprop") == Some("articleBody") || doc.tag(id) == Some("article"))
            && reader.text_len[id] >= 600
    });
    let parts = match marked.filter(|&id| doc.tag(id) != Some("article") || only_article(doc, id)) {
        Some(id) => {
            // Score anyway, so siblings and fishy checks have numbers.
            reader.best_candidate();
            vec![id]
        }
        None => match reader.best_candidate() {
            Some(top) => reader.article_parts(top),
            None => Vec::new(),
        },
    };
    let mut writer = Writer::new(&reader, base);
    for &part in &parts {
        writer.walk(part, true);
    }
    writer.flush();
    let mut article = writer.finish(meta);
    if article.text_chars < MIN_ARTICLE_CHARS {
        // Try again with only plainly hidden things dropped, from the body.
        reader.prune(false);
        let body = doc.find("body").unwrap_or(Document::ROOT);
        let mut writer = Writer::new(&reader, base);
        writer.loose = true;
        writer.walk(body, true);
        writer.flush();
        let whole = writer.finish(meta);
        if whole.text_chars < MIN_ARTICLE_CHARS {
            return None;
        }
        article = whole;
    }
    Some(article)
}

fn only_article(doc: &Document, id: NodeId) -> bool {
    (0..doc.nodes.len())
        .filter(|&other| doc.tag(other) == Some("article"))
        .take(2)
        .count()
        == 1
        || doc.attr(id, "itemprop") == Some("articleBody")
}

/// Turns the article's elements into [`Block`]s.
struct Writer<'r, 'd> {
    reader: &'r Reader<'d>,
    base: &'r reqwest::Url,
    blocks: Vec<Block>,
    links: Vec<String>,
    line: Vec<Span>,
    style: Style,
    link: Option<u32>,
    quote: usize,
    list: Vec<Option<u32>>,
    item: Option<Marker>,
    chars: usize,
    /// Walking a whole body: fishy elements are still dropped, headers too.
    loose: bool,
}

impl<'r, 'd> Writer<'r, 'd> {
    fn new(reader: &'r Reader<'d>, base: &'r reqwest::Url) -> Self {
        Self {
            reader,
            base,
            blocks: Vec::new(),
            links: Vec::new(),
            line: Vec::new(),
            style: Style::default(),
            link: None,
            quote: 0,
            list: Vec::new(),
            item: None,
            chars: 0,
            loose: false,
        }
    }

    fn full(&self) -> bool {
        self.blocks.len() >= MAX_BLOCKS || self.chars >= MAX_CHARS
    }

    fn push_text(&mut self, text: &str) {
        if text.is_empty() || self.full() {
            return;
        }
        // Collapse white space; a space between runs is kept once.
        let mut out = String::with_capacity(text.len());
        let mut space = text.starts_with(char::is_whitespace);
        let ends_space = text.ends_with(char::is_whitespace);
        for word in text.split_whitespace() {
            if space && !out.is_empty() {
                out.push(' ');
            } else if space && out.is_empty() {
                out.push(' ');
            }
            out.push_str(word);
            space = true;
        }
        if ends_space && !out.ends_with(' ') && !out.trim().is_empty() {
            out.push(' ');
        }
        if out.trim().is_empty() {
            if !out.is_empty()
                && let Some(last) = self.line.last_mut()
                && !last.text.ends_with([' ', '\n'])
            {
                last.text.push(' ');
            }
            return;
        }
        // No leading space at the start of a line, or after one.
        if self.line.is_empty()
            || self
                .line
                .last()
                .is_some_and(|s| s.text.ends_with([' ', '\n']))
        {
            out = out.trim_start().to_owned();
        }
        self.chars += out.len();
        if let Some(last) = self.line.last_mut()
            && last.style == self.style
            && last.link == self.link
        {
            last.text.push_str(&out);
            return;
        }
        self.line.push(Span {
            text: out,
            style: self.style,
            link: self.link,
        });
    }

    fn line_break(&mut self) {
        if let Some(last) = self.line.last_mut() {
            let trimmed = last.text.trim_end().len();
            last.text.truncate(trimmed);
            last.text.push('\n');
        }
    }

    /// Ends the line being written as a paragraph, quote or list item.
    fn flush(&mut self) {
        let mut spans = std::mem::take(&mut self.line);
        // Trim the ends.
        while spans.first().is_some_and(|s| s.text.trim().is_empty()) {
            spans.remove(0);
        }
        while spans.last().is_some_and(|s| s.text.trim().is_empty()) {
            spans.pop();
        }
        if let Some(first) = spans.first_mut() {
            first.text = first.text.trim_start().to_owned();
        }
        if let Some(last) = spans.last_mut() {
            last.text = last.text.trim_end().to_owned();
        }
        if spans.is_empty() || self.full() {
            return;
        }
        let block = if let Some(marker) = self.item.take() {
            Block::Item {
                marker,
                depth: self.list.len().saturating_sub(1).min(6) as u8,
                spans,
            }
        } else if self.quote > 0 {
            Block::Quote(spans)
        } else {
            Block::Paragraph(spans)
        };
        self.blocks.push(block);
    }

    fn push_block(&mut self, block: Block) {
        self.flush();
        if !self.full() {
            self.blocks.push(block);
        }
    }

    fn image_of(&self, id: NodeId) -> Option<String> {
        let doc = self.reader.doc;
        for key in ["data-src", "data-lazy-src", "data-original", "src"] {
            if let Some(value) = doc.attr(id, key)
                && let Some(url) = resolve(value, self.base)
            {
                return Some(url);
            }
        }
        for key in ["data-srcset", "srcset"] {
            if let Some(set) = doc.attr(id, key)
                && let Some(url) = pick_from_srcset(set).and_then(|u| resolve(u, self.base))
            {
                return Some(url);
            }
        }
        None
    }

    fn walk(&mut self, id: NodeId, top: bool) {
        if self.full() {
            return;
        }
        let reader = self.reader;
        let doc = reader.doc;
        if reader.dropped[id] {
            return;
        }
        let tag = match &doc.nodes[id].kind {
            Kind::Text(text) => {
                let text = text.clone();
                self.push_text(&text);
                return;
            }
            Kind::Element { tag, .. } => &**tag,
        };
        if !top && reader.fishy(id) {
            return;
        }
        if self.loose && matches!(tag, "header") {
            return;
        }
        let children = doc.children(id);
        match tag {
            "br" => self.line_break(),
            "hr" => self.push_block(Block::Rule),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                let level = tag.as_bytes()[1] - b'0';
                let saved = std::mem::take(&mut self.line);
                for &child in children {
                    self.walk(child, false);
                }
                let spans = std::mem::replace(&mut self.line, saved);
                let text: String = spans.iter().map(|s| s.text.as_str()).collect();
                if !text.trim().is_empty() {
                    self.push_block(Block::Heading {
                        level,
                        text: text.split_whitespace().collect::<Vec<_>>().join(" "),
                    });
                }
            }
            "img" => {
                let small = ["width", "height"].iter().any(|key| {
                    doc.attr(id, key)
                        .and_then(|v| v.trim_end_matches("px").parse::<u32>().ok())
                        .is_some_and(|v| v < 48)
                });
                if !small && let Some(src) = self.image_of(id) {
                    let alt = doc.attr(id, "alt").unwrap_or("").trim().to_owned();
                    self.push_block(Block::Image {
                        src,
                        caption: None,
                        alt,
                    });
                }
            }
            "picture" => {
                // The `img` inside names the fallback; a source may be better.
                let img = children
                    .iter()
                    .copied()
                    .find(|&c| doc.tag(c) == Some("img"));
                let source = children
                    .iter()
                    .copied()
                    .filter(|&c| doc.tag(c) == Some("source"))
                    .find(|&c| {
                        doc.attr(c, "type")
                            .is_none_or(|t| !t.contains("avif") && !t.contains("svg"))
                    });
                let src = source
                    .and_then(|s| self.image_of(s))
                    .or_else(|| img.and_then(|i| self.image_of(i)));
                if let Some(src) = src {
                    let alt = img
                        .and_then(|i| doc.attr(i, "alt"))
                        .unwrap_or("")
                        .trim()
                        .to_owned();
                    self.push_block(Block::Image {
                        src,
                        caption: None,
                        alt,
                    });
                }
            }
            "figcaption" => {
                self.flush();
                let caption = doc.text(id);
                if caption.is_empty() {
                    return;
                }
                match self.blocks.last_mut() {
                    Some(Block::Image { caption: slot, .. }) if slot.is_none() => {
                        *slot = Some(caption);
                    }
                    _ => self.push_block(Block::Caption(caption)),
                }
            }
            "pre" => {
                self.flush();
                let mut text = String::new();
                raw_text(doc, id, &mut text);
                let text = text.trim_matches('\n').to_owned();
                if !text.trim().is_empty() {
                    self.chars += text.len();
                    self.push_block(Block::Code(text));
                }
            }
            "ul" | "ol" => {
                self.flush();
                let start = doc
                    .attr(id, "start")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(1);
                self.list.push((tag == "ol").then_some(start));
                for &child in children {
                    self.walk(child, false);
                }
                self.flush();
                self.list.pop();
            }
            "li" => {
                self.flush();
                let marker = match self.list.last_mut() {
                    Some(Some(n)) => {
                        let marker = Marker::Number(*n);
                        *n += 1;
                        marker
                    }
                    _ => Marker::Bullet,
                };
                self.item = Some(marker);
                for &child in children {
                    // A list inside an item ends the item's own text first.
                    if matches!(doc.tag(child), Some("ul" | "ol" | "p" | "div")) {
                        let had = self.item;
                        self.flush();
                        if self.item.is_none() && had.is_some() && !self.line.is_empty() {
                            self.item = had;
                        }
                    }
                    self.walk(child, false);
                }
                self.flush();
                self.item = None;
            }
            "blockquote" => {
                self.flush();
                self.quote += 1;
                for &child in children {
                    self.walk(child, false);
                }
                self.flush();
                self.quote -= 1;
            }
            "table" => {
                self.flush();
                for row in doc.descendants(id) {
                    if doc.tag(row) != Some("tr") || reader.dropped[row] {
                        continue;
                    }
                    let cells: Vec<String> = doc
                        .children(row)
                        .iter()
                        .filter(|&&c| matches!(doc.tag(c), Some("td" | "th")))
                        .map(|&c| doc.text(c))
                        .filter(|t| !t.is_empty())
                        .collect();
                    if cells.is_empty() {
                        continue;
                    }
                    let header = doc.children(row).iter().all(|&c| doc.tag(c) != Some("td"));
                    let text = cells.join("  ·  ");
                    self.chars += text.len();
                    self.push_block(Block::Paragraph(vec![Span {
                        text,
                        style: Style {
                            bold: header,
                            ..Style::default()
                        },
                        link: None,
                    }]));
                }
            }
            "a" => {
                let saved = self.link;
                if let Some(href) = doc.attr(id, "href").and_then(|h| resolve(h, self.base)) {
                    self.links.push(href);
                    self.link = Some((self.links.len() - 1) as u32);
                }
                for &child in children {
                    self.walk(child, false);
                }
                self.link = saved;
            }
            "strong" | "b" => self.styled(children, |s| s.bold = true),
            "em" | "i" | "cite" | "dfn" => self.styled(children, |s| s.italic = true),
            "code" | "kbd" | "samp" | "tt" | "var" => self.styled(children, |s| s.code = true),
            "p" | "div" | "section" | "article" | "main" | "figure" | "header" | "address"
            | "dl" | "dt" | "dd" | "details" | "summary" | "center" | "body" | "html" | "#root"
            | "tr" | "tbody" => {
                self.flush();
                for &child in children {
                    self.walk(child, false);
                }
                self.flush();
            }
            _ => {
                for &child in children {
                    self.walk(child, false);
                }
            }
        }
    }

    fn styled(&mut self, children: &[NodeId], set: impl Fn(&mut Style)) {
        let saved = self.style;
        set(&mut self.style);
        for &child in children {
            self.walk(child, false);
        }
        self.style = saved;
    }

    fn finish(mut self, meta: &Meta) -> Article {
        self.flush();
        let title = meta.title.clone().unwrap_or_default();
        let norm = |s: &str| {
            s.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect::<String>()
        };
        let wanted = norm(&title);
        // The page's own title heading, and a lead picture the header shows.
        if let Some(at) = self.blocks.iter().take(6).position(|block| {
            matches!(block, Block::Heading { text, .. }
                if !wanted.is_empty() && (norm(text) == wanted
                    || (norm(text).len() > 12 && wanted.contains(&norm(text)))))
        }) {
            self.blocks.remove(at);
        }
        // The same picture twice in a row (a `picture` and its `noscript`).
        self.blocks.dedup_by(|b, a| {
            matches!((a, b), (Block::Image { src: x, .. }, Block::Image { src: y, .. }) if x == y)
        });
        let lead_image = meta.image.clone().filter(|image| {
            !self
                .blocks
                .iter()
                .take(8)
                .any(|b| matches!(b, Block::Image { src, .. } if same_picture(src, image)))
        });
        let mut words = 0;
        let mut text_chars = 0;
        for block in &self.blocks {
            let text: usize = match block {
                Block::Paragraph(spans) | Block::Quote(spans) | Block::Item { spans, .. } => spans
                    .iter()
                    .map(|s| {
                        words += s.text.split_whitespace().count();
                        s.text.len()
                    })
                    .sum(),
                Block::Heading { text, .. } | Block::Code(text) | Block::Caption(text) => {
                    words += text.split_whitespace().count();
                    text.len()
                }
                _ => 0,
            };
            text_chars += text;
        }
        Article {
            title,
            site: meta.site.clone().unwrap_or_default(),
            byline: meta.byline.clone(),
            published: meta.published.clone(),
            lead_image,
            blocks: self.blocks,
            links: self.links,
            words,
            text_chars,
        }
    }
}

/// Whether two picture addresses are one picture at different sizes: the
/// same path with or without a query.
fn same_picture(a: &str, b: &str) -> bool {
    let path = |s: &str| s.split(['?', '#']).next().unwrap_or(s).to_owned();
    a == b || path(a) == path(b)
}

/// The candidate of a `srcset` nearest 1200 pixels wide, or the last.
fn pick_from_srcset(set: &str) -> Option<&str> {
    let mut best: Option<(&str, i64)> = None;
    for entry in set.split(',') {
        let mut parts = entry.split_whitespace();
        let Some(url) = parts.next() else { continue };
        let width = parts
            .next()
            .and_then(|d| d.strip_suffix('w'))
            .and_then(|w| w.parse::<i64>().ok())
            .unwrap_or(800);
        let distance = (width - 1200).abs();
        if best.is_none_or(|(_, d)| distance < d) {
            best = Some((url, distance));
        }
    }
    best.map(|(url, _)| url)
}

fn raw_text(doc: &Document, id: NodeId, out: &mut String) {
    for &child in doc.children(id) {
        match &doc.nodes[child].kind {
            Kind::Text(text) => out.push_str(text),
            Kind::Element { tag, .. } => {
                if &**tag == "br" {
                    out.push('\n');
                } else {
                    raw_text(doc, child, out);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::html::parse;

    const PAGE: &str = r#"<!doctype html><html><head>
<title>Storm season | The Daily Bolt</title>
<meta property="og:title" content="Storm season arrives early">
<meta property="og:site_name" content="The Daily Bolt">
<meta name="author" content="Ada Lightning">
<meta property="article:published_time" content="2026-12-11T09:00:00Z">
<meta property="og:image" content="/img/storm.jpg">
</head><body>
<header class="site-header"><nav><a href="/">Home</a><a href="/news">News</a></nav></header>
<div class="sidebar"><a href="/a">Popular one</a><a href="/b">Popular two</a></div>
<main><article>
<h1>Storm season arrives early</h1>
<p>Forecasters said on Thursday that the storm season, which usually starts in spring, has arrived months early, with lightning seen over the bay.</p>
<p>Residents were told to keep <a href="/safety">safety kits</a> ready, to stay indoors when thunder is near, and to unplug electronics, especially <strong>old ones</strong>.</p>
<figure><img src="/img/bay.jpg" alt="The bay"><figcaption>Lightning over the bay.</figcaption></figure>
<ul><li>Stay inside</li><li>Charge phones</li></ul>
<div class="share-buttons"><a href="https://x.example/share">Share</a></div>
</article></main>
<footer>Copyright</footer>
<script>window.evil = 1;</script>
</body></html>"#;

    #[test]
    fn finds_the_article_and_drops_the_furniture() {
        let base = reqwest::Url::parse("https://bolt.example/news/storm").unwrap();
        let doc = parse(PAGE);
        let meta = meta(&doc, &base);
        assert_eq!(meta.title.as_deref(), Some("Storm season arrives early"));
        assert_eq!(meta.byline.as_deref(), Some("Ada Lightning"));
        assert_eq!(meta.published.as_deref(), Some("11 Dec 2026"));
        let article = article(&doc, &base, &meta).expect("an article");
        let text = format!("{:?}", article.blocks);
        assert!(text.contains("Forecasters said"), "{text}");
        assert!(!text.contains("Popular one"), "{text}");
        assert!(!text.contains("Share"), "{text}");
        assert!(!text.contains("Copyright"), "{text}");
        assert!(!text.contains("evil"), "{text}");
        // The title heading is the header's, not repeated in the body.
        assert!(
            !article
                .blocks
                .iter()
                .any(|b| matches!(b, Block::Heading { .. }))
        );
        assert!(article.blocks.iter().any(|b| matches!(b,
            Block::Image { src, caption: Some(c), .. }
                if src == "https://bolt.example/img/bay.jpg" && c == "Lightning over the bay.")));
        assert!(
            article
                .links
                .contains(&"https://bolt.example/safety".to_owned())
        );
        assert_eq!(
            article.lead_image.as_deref(),
            Some("https://bolt.example/img/storm.jpg")
        );
    }

    #[test]
    fn a_page_without_text_is_not_an_article() {
        let base = reqwest::Url::parse("https://app.example/").unwrap();
        let doc = parse(
            r#"<html><body><div id="root"></div><script src="/app.js"></script></body></html>"#,
        );
        let meta = meta(&doc, &base);
        assert!(article(&doc, &base, &meta).is_none());
    }

    #[test]
    fn only_web_addresses_are_kept() {
        let base = reqwest::Url::parse("https://a.example/x").unwrap();
        assert_eq!(resolve("javascript:alert(1)", &base), None);
        assert_eq!(resolve("data:image/png;base64,AAA", &base), None);
        assert_eq!(resolve("file:///etc/passwd", &base), None);
        assert_eq!(resolve("/y", &base).as_deref(), Some("https://a.example/y"));
    }
}
