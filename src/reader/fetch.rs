//! Fetches pages and pictures for the reader on a thread of its own, with
//! the link preview's guards, and keeps the last few pages read.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::backend::link_preview::{
    GuardedResolver, literal_host_allowed, proxy_url_for_preview, read_body,
};

use super::{Article, Block, Page, Reason, Span, State, Style, Summary};

/// What a browser on no particular computer says it is: the reader is
/// better served as one, and it names nothing about Zeus or this machine.
const AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0";
const ACCEPT: &str = "text/html,application/xhtml+xml,text/plain;q=0.9,image/*;q=0.8,*/*;q=0.5";
const PAGE_TIME: Duration = Duration::from_secs(12);
const PICTURE_TIME: Duration = Duration::from_secs(20);
const CONNECT_TIME: Duration = Duration::from_secs(6);
const MAX_PAGE: usize = 3 * 1024 * 1024;
const MAX_PICTURE: usize = 12 * 1024 * 1024;
const MAX_REDIRECTS: usize = 8;
/// Pages kept after reading, for Back and for opening a link again.
const KEPT_PAGES: usize = 16;
/// Pictures fetched at once.
const PICTURES_AT_ONCE: usize = 4;
/// The widest a picture is kept, in pixels: wider than the reader's column
/// at twice its scale.
const PICTURE_WIDTH: u32 = 1600;
const MAX_SOURCE_SIDE: u32 = 12_000;
const MAX_DECODE_BYTES: u64 = 160 * 1024 * 1024;

/// A picture asked for by the reader.
pub enum Picture {
    Loading,
    Ready(egui::ColorImage),
    Failed,
}

enum Slot {
    Loading,
    Ready(egui::ColorImage),
    Failed,
}

#[derive(Default)]
struct Shared {
    pages: HashMap<String, State>,
    order: VecDeque<String>,
    pictures: HashMap<String, Slot>,
}

enum Job {
    Page(String),
    Picture(String),
}

struct Service {
    jobs: tokio::sync::mpsc::UnboundedSender<(Job, egui::Context)>,
    shared: Arc<Mutex<Shared>>,
}

fn service() -> Option<&'static Service> {
    static SERVICE: OnceLock<Option<Service>> = OnceLock::new();
    SERVICE.get_or_init(start).as_ref()
}

fn start() -> Option<Service> {
    let (jobs, mut queue) = tokio::sync::mpsc::unbounded_channel::<(Job, egui::Context)>();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let worker = shared.clone();
    std::thread::Builder::new()
        .name("zeus-reader".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    log::warn!("the link reader could not start: {error}");
                    return;
                }
            };
            runtime.block_on(async move {
                let pictures = Arc::new(tokio::sync::Semaphore::new(PICTURES_AT_ONCE));
                while let Some((job, ctx)) = queue.recv().await {
                    let shared = worker.clone();
                    match job {
                        Job::Page(url) => {
                            tokio::spawn(async move {
                                let page = Arc::new(read_page(&url).await);
                                lock(&shared).pages.insert(url, State::Ready(page));
                                ctx.request_repaint();
                            });
                        }
                        Job::Picture(url) => {
                            let pictures = pictures.clone();
                            tokio::spawn(async move {
                                let _turn = pictures.acquire_owned().await;
                                let slot = match read_picture(&url).await {
                                    Some(image) => Slot::Ready(image),
                                    None => Slot::Failed,
                                };
                                let mut shared = lock(&shared);
                                // The reader closed meanwhile: keep nothing.
                                if shared.pictures.contains_key(&url) {
                                    shared.pictures.insert(url, slot);
                                }
                                drop(shared);
                                ctx.request_repaint();
                            });
                        }
                    }
                }
            });
        })
        .ok()?;
    Some(Service { jobs, shared })
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// The page at `url`: read already, or loading, in which case it is asked
/// for now and the window repaints when it arrives.
pub fn page(ctx: &egui::Context, url: &str) -> State {
    let Some(service) = service() else {
        return State::Ready(Arc::new(Page::Unreadable {
            reason: Reason::Unreachable,
            summary: Summary::default(),
        }));
    };
    let mut shared = lock(&service.shared);
    if let Some(state) = shared.pages.get(url) {
        let state = state.clone();
        // Most recently read last.
        if let Some(at) = shared.order.iter().position(|u| u == url) {
            let key = shared.order.remove(at).unwrap_or_default();
            shared.order.push_back(key);
        }
        return state;
    }
    shared.pages.insert(url.to_owned(), State::Loading);
    shared.order.push_back(url.to_owned());
    while shared.order.len() > KEPT_PAGES {
        if let Some(old) = shared.order.pop_front() {
            shared.pages.remove(&old);
        }
    }
    drop(shared);
    let _ = service.jobs.send((Job::Page(url.to_owned()), ctx.clone()));
    State::Loading
}

/// The picture at `url`. A ready one is handed over once, for the caller to
/// keep as a texture.
pub fn picture(ctx: &egui::Context, url: &str) -> Picture {
    let Some(service) = service() else {
        return Picture::Failed;
    };
    let mut shared = lock(&service.shared);
    match shared.pictures.remove(url) {
        Some(Slot::Ready(image)) => Picture::Ready(image),
        Some(Slot::Failed) => {
            shared.pictures.insert(url.to_owned(), Slot::Failed);
            Picture::Failed
        }
        Some(Slot::Loading) => {
            shared.pictures.insert(url.to_owned(), Slot::Loading);
            Picture::Loading
        }
        None => {
            shared.pictures.insert(url.to_owned(), Slot::Loading);
            drop(shared);
            let _ = service
                .jobs
                .send((Job::Picture(url.to_owned()), ctx.clone()));
            Picture::Loading
        }
    }
}

/// Drops every picture not yet handed over, as the reader closes.
pub fn forget_pictures() {
    if let Some(service) = service() {
        lock(&service.shared).pictures.clear();
    }
}

/// Puts `state` in the reader's pages, for demos and tests, without
/// fetching anything.
#[cfg(any(test, feature = "demo"))]
pub fn seed(url: &str, state: State) {
    if let Some(service) = service() {
        let mut shared = lock(&service.shared);
        shared.pages.insert(url.to_owned(), state);
        shared.order.push_back(url.to_owned());
    }
}

/// Puts a decoded picture in the reader's pictures, for demos and tests.
#[cfg(any(test, feature = "demo"))]
pub fn seed_picture(url: &str, image: egui::ColorImage) {
    if let Some(service) = service() {
        lock(&service.shared)
            .pictures
            .insert(url.to_owned(), Slot::Ready(image));
    }
}

fn client() -> Option<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .user_agent(AGENT)
        .referer(false)
        .connect_timeout(CONNECT_TIME)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() > MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if !literal_host_allowed(attempt.url()) {
                attempt.error("the address is not public")
            } else {
                attempt.follow()
            }
        }))
        .no_proxy();
    let proxy = crate::proxy::from_settings().or_else(|| crate::proxy::from_env("example.com"));
    if let Some(proxy) = proxy {
        // The proxy resolves names itself, so nothing is looked up here.
        builder = builder.proxy(reqwest::Proxy::all(proxy_url_for_preview(proxy.url())).ok()?);
    } else {
        builder = builder.dns_resolver(Arc::new(GuardedResolver));
    }
    builder.build().ok()
}

fn reason_of(error: &reqwest::Error) -> Reason {
    if error.is_timeout() {
        return Reason::TimedOut;
    }
    let chain = format!("{error:?}");
    if chain.contains("not public") {
        Reason::NotPublic
    } else {
        Reason::Unreachable
    }
}

fn unreadable(reason: Reason) -> Page {
    Page::Unreadable {
        reason,
        summary: Summary::default(),
    }
}

/// Fetches and reads the page at `url`. Nothing about the link is logged.
async fn read_page(url: &str) -> Page {
    match tokio::time::timeout(PAGE_TIME, read_page_inner(url)).await {
        Ok(page) => page,
        Err(_) => unreadable(Reason::TimedOut),
    }
}

async fn read_page_inner(url: &str) -> Page {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return unreadable(Reason::NotWeb);
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return unreadable(Reason::NotWeb);
    }
    if !literal_host_allowed(&parsed) {
        return unreadable(Reason::NotPublic);
    }
    let Some(client) = client() else {
        return unreadable(Reason::Unreachable);
    };
    let response = match client
        .get(parsed)
        .header(reqwest::header::ACCEPT, ACCEPT)
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => return unreadable(reason_of(&error)),
    };
    let status = response.status();
    if !status.is_success() {
        return unreadable(Reason::Status(status.as_u16()));
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_owned();
    let base = response.url().clone();
    let kind = Kind::of(&mime, base.path());
    match kind {
        Kind::Picture => return Page::Picture(base.into()),
        Kind::File(label) => return unreadable(Reason::File(label)),
        Kind::Html | Kind::Text => {}
    }
    let Some((bytes, truncated)) = read_body(response, MAX_PAGE).await else {
        return unreadable(Reason::Unreachable);
    };
    if truncated && kind == Kind::Text {
        return unreadable(Reason::TooLarge);
    }
    // Reading a page is CPU work no timeout can interrupt: off the runtime.
    tokio::task::spawn_blocking(move || {
        let text = decode_text(&bytes, &content_type);
        if kind == Kind::Text {
            plain_text(&text, &base)
        } else {
            read_html(&text, &base)
        }
    })
    .await
    .unwrap_or_else(|_| unreadable(Reason::NoArticle))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Html,
    Text,
    Picture,
    File(String),
}

impl Kind {
    fn of(mime: &str, path: &str) -> Kind {
        let path = path.to_ascii_lowercase();
        match mime {
            "text/html" | "application/xhtml+xml" => Kind::Html,
            // A server that names no type: going by the address.
            "" | "application/octet-stream" if path.ends_with(".pdf") => {
                Kind::File("PDF document".into())
            }
            "" => Kind::Html,
            "text/plain" | "text/markdown" | "text/x-markdown" => Kind::Text,
            "image/svg+xml" => Kind::File("Drawing".into()),
            "application/pdf" => Kind::File("PDF document".into()),
            _ if mime.starts_with("image/") => Kind::Picture,
            _ if mime.starts_with("video/") => Kind::File("Video".into()),
            _ if mime.starts_with("audio/") => Kind::File("Audio".into()),
            _ => Kind::File("File".into()),
        }
    }
}

/// The page's text in the character set it names, in its headers or its
/// first bytes, else UTF-8.
fn decode_text(bytes: &[u8], content_type: &str) -> String {
    let named = content_type
        .split(';')
        .find_map(|part| part.trim().strip_prefix("charset="))
        .map(|label| label.trim_matches(['"', '\'']).to_owned())
        .or_else(|| {
            let head =
                String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
            let at = head.find("charset=")? + "charset=".len();
            let label: String = head[at..]
                .trim_start_matches(['"', '\''])
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            (!label.is_empty()).then_some(label)
        });
    match named.as_deref().map(str::to_ascii_lowercase).as_deref() {
        // Western pages from before UTF-8 won; no table is kept for the
        // rare rest, which read as UTF-8 with stand-ins for what is not.
        Some(
            "windows-1252" | "iso-8859-1" | "latin1" | "iso-8859-15" | "cp1252" | "us-ascii"
            | "ascii",
        ) => bytes.iter().map(|&byte| windows_1252(byte)).collect(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// One byte of Windows-1252, the superset of Latin-1 pages labelled either
/// way are written in.
fn windows_1252(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '\u{20ac}', '\u{81}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8d}', '\u{17d}',
        '\u{8f}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}',
        '\u{2014}', '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '\u{9d}', '\u{17e}',
        '\u{178}',
    ];
    match byte {
        0x80..=0x9f => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

fn read_html(text: &str, base: &reqwest::Url) -> Page {
    let doc = super::html::parse(text);
    let meta = super::extract::meta(&doc, base);
    match super::extract::article(&doc, base, &meta) {
        Some(mut article) => {
            if article.site.is_empty() {
                article.site = super::host(base.as_str());
            }
            if article.title.is_empty() {
                article.title = article.site.clone();
            }
            Page::Article(article)
        }
        None => Page::Unreadable {
            reason: Reason::NoArticle,
            summary: Summary {
                title: meta.title,
                site: meta.site.or_else(|| Some(super::host(base.as_str()))),
                description: meta.description,
                image: meta.image,
            },
        },
    }
}

fn plain_text(text: &str, base: &reqwest::Url) -> Page {
    let blocks: Vec<Block> = text
        .split("\n\n")
        .map(str::trim)
        .filter(|para| !para.is_empty())
        .take(6000)
        .map(|para| {
            Block::Paragraph(vec![Span {
                text: para.to_owned(),
                style: Style::default(),
                link: None,
            }])
        })
        .collect();
    let name = base
        .path_segments()
        .and_then(|mut segments| segments.next_back().map(str::to_owned))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| super::host(base.as_str()));
    Page::Article(Article {
        title: name,
        site: super::host(base.as_str()),
        words: text.split_whitespace().count(),
        text_chars: text.len(),
        blocks,
        ..Article::default()
    })
}

async fn read_picture(url: &str) -> Option<egui::ColorImage> {
    let parsed = reqwest::Url::parse(url).ok()?;
    if !literal_host_allowed(&parsed) {
        return None;
    }
    let client = client()?;
    let bytes = tokio::time::timeout(PICTURE_TIME, async {
        let response = client
            .get(parsed)
            .header(
                reqwest::header::ACCEPT,
                "image/webp,image/png,image/jpeg,image/gif,image/*;q=0.8",
            )
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let image = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_none_or(|value| {
                let value = value.to_ascii_lowercase();
                value.starts_with("image/") && !value.starts_with("image/svg")
                    || value.starts_with("application/octet-stream")
            });
        if !image {
            return None;
        }
        let (bytes, truncated) = read_body(response, MAX_PICTURE).await?;
        (!truncated).then_some(bytes)
    })
    .await
    .ok()??;
    tokio::task::spawn_blocking(move || decode_picture(&bytes))
        .await
        .ok()?
}

/// Decodes a picture, no larger than [`PICTURE_WIDTH`] wide. The header's
/// size is checked against the limits before any pixel is read.
fn decode_picture(bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_SIDE);
    limits.max_image_height = Some(MAX_SOURCE_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    if image.width() < 8 || image.height() < 8 {
        return None;
    }
    // `thumbnail` keeps the shape and never enlarges; the link preview
    // already uses it, so it adds no code.
    let image = if image.width() > PICTURE_WIDTH {
        image.thumbnail(PICTURE_WIDTH, MAX_SOURCE_SIDE)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_told_apart_by_their_type() {
        assert_eq!(Kind::of("text/html", "/a"), Kind::Html);
        assert_eq!(Kind::of("image/jpeg", "/a.jpg"), Kind::Picture);
        assert_eq!(
            Kind::of("image/svg+xml", "/a.svg"),
            Kind::File("Drawing".into())
        );
        assert_eq!(
            Kind::of("application/pdf", "/a"),
            Kind::File("PDF document".into())
        );
        assert_eq!(
            Kind::of("", "/paper.PDF"),
            Kind::File("PDF document".into())
        );
        assert_eq!(Kind::of("video/mp4", "/a"), Kind::File("Video".into()));
    }

    #[test]
    fn pages_are_read_in_the_character_set_they_name() {
        let latin = b"<meta charset=\"iso-8859-1\"><p>caf\xe9</p>";
        assert!(decode_text(latin, "text/html").contains("café"));
        assert!(decode_text("<p>café</p>".as_bytes(), "text/html; charset=utf-8").contains("café"));
    }

    #[tokio::test]
    async fn local_addresses_are_never_fetched() {
        for url in [
            "http://127.0.0.1/",
            "http://localhost:8080/",
            "http://192.168.1.1/admin",
            "http://[::1]/",
            "file:///etc/passwd",
        ] {
            let page = read_page(url).await;
            assert!(
                matches!(
                    page,
                    Page::Unreadable {
                        reason: Reason::NotPublic | Reason::NotWeb,
                        ..
                    }
                ),
                "{url}: {page:?}"
            );
        }
    }
}
