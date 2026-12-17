//! A small, forgiving HTML reader for the link reader: enough of the HTML
//! parsing rules to build a tree of a real page's elements and text, and
//! nothing that runs. Scripts, styles, frames, forms' controls, embedded
//! objects and drawings are skipped whole, so their contents never reach
//! the tree. Caps on nodes and depth keep a hostile page's cost bounded.

use crate::backend::link_preview::{attributes, decode};

/// The most nodes a page may make; the rest of it is dropped.
const MAX_NODES: usize = 250_000;
/// How deep elements may nest; deeper ones are flattened into the deepest.
const MAX_DEPTH: usize = 256;

/// The attributes the reader looks at. Every other one is dropped as the
/// page is read, which keeps the tree small.
const KEPT: &[&str] = &[
    "id",
    "class",
    "href",
    "src",
    "srcset",
    "data-src",
    "data-srcset",
    "data-lazy-src",
    "data-original",
    "alt",
    "title",
    "role",
    "itemprop",
    "property",
    "name",
    "content",
    "rel",
    "datetime",
    "width",
    "height",
    "hidden",
    "aria-hidden",
    "style",
    "charset",
    "http-equiv",
    "type",
    "lang",
    "start",
];

/// Elements whose whole contents the reader never needs, and which may hold
/// text that is not the page's (code, styles, drawings, controls).
const SKIPPED: &[&str] = &[
    "script",
    "style",
    "noscript",
    "template",
    "svg",
    "math",
    "iframe",
    "object",
    "embed",
    "canvas",
    "select",
    "textarea",
    "button",
    "audio",
    "video",
    "map",
    "dialog",
    "head-script",
];

/// Elements that hold raw text up to their end tag: what is inside is not
/// markup.
const RAW: &[&str] = &[
    "script", "style", "textarea", "title", "xmp", "noscript", "iframe", "noembed", "template",
];

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// Starting one of these closes an open paragraph.
const CLOSES_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "details",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
];

pub type NodeId = usize;

#[derive(Debug)]
pub enum Kind {
    Element {
        tag: Box<str>,
        attrs: Vec<(Box<str>, Box<str>)>,
    },
    Text(String),
}

#[derive(Debug)]
pub struct Node {
    pub kind: Kind,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
}

/// A parsed page: node 0 is the root, holding everything else.
#[derive(Debug)]
pub struct Document {
    pub nodes: Vec<Node>,
    /// The `<title>`'s text, read as raw text.
    pub title: Option<String>,
}

impl Document {
    pub const ROOT: NodeId = 0;

    pub fn tag(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id].kind {
            Kind::Element { tag, .. } => Some(tag),
            Kind::Text(_) => None,
        }
    }

    pub fn attr(&self, id: NodeId, name: &str) -> Option<&str> {
        match &self.nodes[id].kind {
            Kind::Element { attrs, .. } => attrs
                .iter()
                .find(|(key, _)| &**key == name)
                .map(|(_, value)| &**value),
            Kind::Text(_) => None,
        }
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id].children
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    /// Every element under `id`, `id` included, in document order.
    pub fn descendants(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            out.push(node);
            stack.extend(self.nodes[node].children.iter().rev().copied());
        }
        out
    }

    /// The first element named `tag`, in document order.
    pub fn find(&self, tag: &str) -> Option<NodeId> {
        (0..self.nodes.len()).find(|&id| self.tag(id) == Some(tag))
    }

    /// All the text under `id`, with runs of white space as one space.
    pub fn text(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.text_into(id, &mut out);
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn text_into(&self, id: NodeId, out: &mut String) {
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            match &self.nodes[node].kind {
                Kind::Text(text) => {
                    out.push_str(text);
                    out.push(' ');
                }
                Kind::Element { .. } => {
                    stack.extend(self.nodes[node].children.iter().rev().copied());
                }
            }
        }
    }

    /// How many characters of text are under `id`, white space collapsed
    /// roughly (runs count once).
    pub fn text_len(&self, id: NodeId) -> usize {
        let mut len = 0;
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            match &self.nodes[node].kind {
                Kind::Text(text) => {
                    let mut space = true;
                    for c in text.chars() {
                        if c.is_whitespace() {
                            if !space {
                                len += 1;
                            }
                            space = true;
                        } else {
                            len += 1;
                            space = false;
                        }
                    }
                }
                Kind::Element { .. } => stack.extend(self.nodes[node].children.iter().copied()),
            }
        }
        len
    }
}

/// Reads `html` into a [`Document`]. Never fails: whatever cannot be read as
/// markup is kept as text or dropped.
pub fn parse(html: &str) -> Document {
    let mut builder = Builder {
        nodes: vec![Node {
            kind: Kind::Element {
                tag: "#root".into(),
                attrs: Vec::new(),
            },
            parent: None,
            children: Vec::new(),
        }],
        open: vec![Document::ROOT],
        skipping: 0,
        skip_tag: String::new(),
        title: None,
    };
    let bytes = html.as_bytes();
    let lower = html.to_ascii_lowercase();
    let mut i = 0;
    let mut text_start = 0;
    while i < bytes.len() {
        if builder.nodes.len() >= MAX_NODES {
            break;
        }
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        // Text before this tag.
        if text_start < i {
            builder.text(&html[text_start..i]);
        }
        let rest = &lower[i..];
        if rest.starts_with("<!--") {
            i = lower[i + 4..]
                .find("-->")
                .map_or(bytes.len(), |n| i + 4 + n + 3);
            text_start = i;
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            i = lower[i..].find('>').map_or(bytes.len(), |n| i + n + 1);
            text_start = i;
            continue;
        }
        if let Some(after) = rest.strip_prefix("</") {
            let name: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':')
                .collect();
            i = lower[i..].find('>').map_or(bytes.len(), |n| i + n + 1);
            text_start = i;
            if !name.is_empty() {
                builder.close(&name);
            }
            continue;
        }
        let name: String = rest[1..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':')
            .collect();
        if name.is_empty() || !name.as_bytes()[0].is_ascii_alphabetic() {
            // A lone `<` is text.
            i += 1;
            continue;
        }
        let attrs_from = i + 1 + name.len();
        let (attrs, used) = attributes(&html[attrs_from..]);
        let tag_end = attrs_from + used;
        let self_closing = html[..tag_end.min(html.len())]
            .trim_end_matches('>')
            .ends_with('/');
        i = tag_end;
        text_start = i;
        if RAW.contains(&name.as_str()) {
            // Up to the matching end tag, as raw text.
            let close = format!("</{name}");
            let end = lower[i..].find(&close).map_or(bytes.len(), |n| i + n);
            if name == "title" && builder.title.is_none() && builder.skipping == 0 {
                builder.title = Some(decode(&html[i..end]));
            }
            i = lower[end..].find('>').map_or(bytes.len(), |n| end + n + 1);
            text_start = i;
            continue;
        }
        builder.open(&name, attrs, self_closing);
    }
    if text_start < bytes.len() && builder.nodes.len() < MAX_NODES {
        builder.text(&html[text_start..]);
    }
    Document {
        nodes: builder.nodes,
        title: builder.title,
    }
}

struct Builder {
    nodes: Vec<Node>,
    open: Vec<NodeId>,
    /// How deep inside a skipped element the reader is; nothing is kept
    /// while above zero.
    skipping: usize,
    skip_tag: String,
    title: Option<String>,
}

impl Builder {
    fn current(&self) -> NodeId {
        *self.open.last().unwrap_or(&Document::ROOT)
    }

    fn current_tag(&self) -> &str {
        match &self.nodes[self.current()].kind {
            Kind::Element { tag, .. } => tag,
            Kind::Text(_) => "",
        }
    }

    fn push(&mut self, kind: Kind) -> NodeId {
        let parent = self.current();
        let id = self.nodes.len();
        self.nodes.push(Node {
            kind,
            parent: Some(parent),
            children: Vec::new(),
        });
        self.nodes[parent].children.push(id);
        id
    }

    fn text(&mut self, raw: &str) {
        if self.skipping > 0 || raw.is_empty() {
            return;
        }
        let text = decode(raw);
        // Merge with a text node just before, as entities may split one.
        let parent = self.current();
        if let Some(&last) = self.nodes[parent].children.last()
            && let Kind::Text(previous) = &mut self.nodes[last].kind
        {
            previous.push_str(&text);
            return;
        }
        self.push(Kind::Text(text));
    }

    fn open(&mut self, name: &str, attrs: Vec<(String, String)>, self_closing: bool) {
        if self.skipping > 0 {
            if name == self.skip_tag && !VOID.contains(&name) && !self_closing {
                self.skipping += 1;
            }
            return;
        }
        if SKIPPED.contains(&name) {
            if !VOID.contains(&name) && !self_closing {
                self.skipping = 1;
                self.skip_tag = name.to_owned();
            }
            return;
        }
        // Implied ends.
        if CLOSES_P.contains(&name) && self.current_tag() == "p" {
            self.open.pop();
        }
        match name {
            "li" => self.close_within("li", &["ul", "ol"]),
            "dt" | "dd" => {
                self.close_within("dt", &["dl"]);
                self.close_within("dd", &["dl"]);
            }
            "tr" => self.close_within("tr", &["table", "tbody", "thead", "tfoot"]),
            "td" | "th" => {
                self.close_within("td", &["tr", "table"]);
                self.close_within("th", &["tr", "table"]);
            }
            "option" => self.close_within("option", &["select"]),
            _ => {}
        }
        let attrs = attrs
            .into_iter()
            .filter(|(key, _)| KEPT.contains(&key.as_str()))
            .map(|(key, value)| (key.into_boxed_str(), value.into_boxed_str()))
            .collect();
        let id = self.push(Kind::Element {
            tag: name.into(),
            attrs,
        });
        if !VOID.contains(&name) && !self_closing && self.open.len() < MAX_DEPTH {
            self.open.push(id);
        }
    }

    /// Closes the nearest open `tag`, unless one of `scope` is met first.
    fn close_within(&mut self, tag: &str, scope: &[&str]) {
        let found = self.open.iter().rposition(|&id| {
            let name = match &self.nodes[id].kind {
                Kind::Element { tag, .. } => &**tag,
                Kind::Text(_) => "",
            };
            name == tag || scope.contains(&name)
        });
        if let Some(at) = found
            && self.nodes[self.open[at]].kind_tag() == Some(tag)
        {
            self.open.truncate(at);
        }
    }

    fn close(&mut self, name: &str) {
        if self.skipping > 0 {
            if name == self.skip_tag {
                self.skipping -= 1;
            }
            return;
        }
        // Only look a little way up: a stray end tag must not close the page.
        let lowest = self.open.len().saturating_sub(64).max(1);
        if let Some(at) = (lowest..self.open.len())
            .rev()
            .find(|&at| self.nodes[self.open[at]].kind_tag() == Some(name))
        {
            self.open.truncate(at);
        }
    }
}

impl Node {
    fn kind_tag(&self) -> Option<&str> {
        match &self.kind {
            Kind::Element { tag, .. } => Some(tag),
            Kind::Text(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_and_styles_never_reach_the_tree() {
        let doc = parse(
            "<html><head><title>T &amp; U</title><style>p{}</style></head>\
             <body><p>One<script>alert('<p>x</p>')</script> two</p><svg><text>no</text></svg></body></html>",
        );
        assert_eq!(doc.title.as_deref(), Some("T & U"));
        let body = doc.find("body").unwrap();
        assert_eq!(doc.text(body), "One two");
    }

    #[test]
    fn unclosed_paragraphs_and_items_end_where_html_says() {
        let doc = parse("<p>a<p>b<ul><li>c<li>d</ul>");
        let ps: Vec<_> = (0..doc.nodes.len())
            .filter(|&id| doc.tag(id) == Some("p"))
            .collect();
        assert_eq!(ps.len(), 2);
        assert_eq!(doc.text(ps[1]), "b");
        let ul = doc.find("ul").unwrap();
        assert_eq!(doc.children(ul).len(), 2);
    }

    #[test]
    fn attributes_outside_the_kept_list_are_dropped() {
        let doc = parse(r#"<a href="/x" onclick="evil()" class="c">l</a>"#);
        let a = doc.find("a").unwrap();
        assert_eq!(doc.attr(a, "href"), Some("/x"));
        assert_eq!(doc.attr(a, "onclick"), None);
    }
}
