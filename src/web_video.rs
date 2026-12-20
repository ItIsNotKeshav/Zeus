//! Plays a YouTube or Instagram video link inside Zeus, in the media viewer,
//! instead of handing it to the browser.
//!
//! Zeus has no browser engine, so it cannot show the sites' own players.
//! Instead, with Settings > General > Experimental > "Play YouTube and
//! Instagram videos in Zeus" on, a clicked link asks the person's own
//! `yt-dlp`, if one is installed, for an MP4 with H.264 video and AAC sound,
//! the kind the in-app video player already decodes (`crate::video`). The
//! file lands in the cache (`web-video/`), the viewer plays it, and only the
//! newest few are kept. Zeus never bundles or downloads `yt-dlp` itself.
//!
//! Nothing here reads a chat: the link the person clicked goes to the site it
//! names, as it would in the browser, and nowhere else. When `yt-dlp` is
//! missing, fails (Instagram often asks for a sign-in), or finds no format
//! the player can decode, the link opens in the browser as before.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use crate::backend::Waker;

/// Formats the player decodes, best first: one file with H.264 and AAC, or
/// the two tracks merged into one MP4 (which needs `ffmpeg`). Capped at 720p,
/// the size the viewer shows on most screens, to keep downloads short.
const FORMAT: &str = "b[vcodec^=avc1][acodec^=mp4a][ext=mp4][height<=720]\
/bv*[vcodec^=avc1][height<=720]+ba[acodec^=mp4a]\
/b[vcodec^=avc1][acodec^=mp4a][ext=mp4]";
/// Largest file `yt-dlp` may fetch.
const MAX_SIZE: &str = "400M";
/// How long one fetch may take before it is given up.
const DEADLINE: Duration = Duration::from_secs(5 * 60);
/// How many fetched videos the cache keeps.
const KEEP: usize = 4;
/// How often the fetch thread looks at `yt-dlp` and the cancel flag.
const POLL: Duration = Duration::from_millis(100);

/// The site a link belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    YouTube,
    Instagram,
}

/// A recognised video link: the video's site and id, and the address
/// `yt-dlp` is given, without playlists or tracking parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Video {
    pub site: Site,
    pub id: String,
    pub url: String,
}

impl Video {
    /// The cache file's name, and the key the video player knows it by.
    pub fn key(&self) -> String {
        let prefix = match self.site {
            Site::YouTube => "yt",
            Site::Instagram => "ig",
        };
        format!("{prefix}-{}", self.id)
    }

    /// The name the video plays under in the viewer, unique per video so it
    /// never meets a message id.
    pub fn message(&self) -> String {
        format!("{PREFIX}{}", self.key())
    }
}

/// What every [`Video::message`] starts with.
const PREFIX: &str = "web-video:";

/// Whether the viewer's item is a web video rather than a chat's message.
pub fn is_web_video(message: &str) -> bool {
    message.starts_with(PREFIX)
}

/// The site a viewer item's video came from, for its title: `None` for a
/// chat's own message.
pub fn site_name(message: &str) -> Option<&'static str> {
    match message.strip_prefix(PREFIX)?.split_once('-')?.0 {
        "yt" => Some("YouTube"),
        "ig" => Some("Instagram"),
        _ => None,
    }
}

/// Recognises a YouTube video, Short or live link, or an Instagram reel or
/// post link. Anything else is `None` and opens as any link.
pub fn recognize(link: &str) -> Option<Video> {
    let url = reqwest::Url::parse(link.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let mut segments = url.path_segments()?.filter(|segment| !segment.is_empty());
    match host {
        "youtu.be" => youtube(segments.next()?),
        "youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtube-nocookie.com" => {
            match segments.next()? {
                "watch" => {
                    let id = url
                        .query_pairs()
                        .find(|(name, _)| name == "v")
                        .map(|(_, value)| value.into_owned())?;
                    youtube(&id)
                }
                "shorts" | "live" | "embed" | "v" => youtube(segments.next()?),
                _ => None,
            }
        }
        "instagram.com" | "m.instagram.com" => {
            let first = segments.next()?;
            // A profile's own reel link: instagram.com/<name>/reel/<code>.
            let (kind, code) = match first {
                "reel" | "reels" | "p" | "tv" => (first, segments.next()?),
                _ => (segments.next()?, segments.next()?),
            };
            if !matches!(kind, "reel" | "reels" | "p" | "tv") || !id_like(code, 5, 64) {
                return None;
            }
            Some(Video {
                site: Site::Instagram,
                id: code.to_owned(),
                url: format!("https://www.instagram.com/reel/{code}/"),
            })
        }
        _ => None,
    }
}

fn youtube(id: &str) -> Option<Video> {
    (id.len() == 11 && id_like(id, 11, 11)).then(|| Video {
        site: Site::YouTube,
        id: id.to_owned(),
        url: format!("https://www.youtube.com/watch?v={id}"),
    })
}

/// Letters, digits, `-` and `_` only, so an id is safe as a file name.
fn id_like(id: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// The folder fetched videos are kept in.
pub fn cache_dir(cache: &Path) -> PathBuf {
    cache.join("web-video")
}

/// The cached file for `video`, if one was fetched before.
pub fn cached(dir: &Path, video: &Video) -> Option<PathBuf> {
    let path = dir.join(format!("{}.mp4", video.key()));
    path.is_file().then_some(path)
}

/// Why a video could not be fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No `yt-dlp` was found.
    Missing,
    /// `yt-dlp` ran and failed, ran out of time, or made no playable file.
    Failed,
}

/// One fetch running on its own thread.
pub struct Fetch {
    pub video: Video,
    /// The link as clicked, which opens in the browser if the video cannot
    /// play here.
    pub link: String,
    /// The chat whose link it was: the video opens only while it is open.
    pub chat: String,
    cancel: Arc<AtomicBool>,
    done: Receiver<Result<PathBuf, Failure>>,
}

impl Fetch {
    /// Starts fetching `video` into `dir` with `yt-dlp`, through `proxy`
    /// when one is set, and wakes the window when it ends.
    pub fn start(
        video: Video,
        link: String,
        chat: String,
        dir: PathBuf,
        proxy: String,
        waker: Waker,
    ) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let (sender, done) = channel();
        let flag = cancel.clone();
        let job = video.clone();
        std::thread::Builder::new()
            .name("web-video".into())
            .spawn(move || {
                let result = fetch(&job, &dir, &proxy, &flag);
                if !flag.load(Ordering::Relaxed) {
                    let _ = sender.send(result);
                    waker.wake();
                }
            })
            .expect("the web video thread starts");
        Self {
            video,
            link,
            chat,
            cancel,
            done,
        }
    }

    /// The result, once the fetch has ended.
    pub fn poll(&self) -> Option<Result<PathBuf, Failure>> {
        match self.done.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(Failure::Failed)),
        }
    }
}

impl Drop for Fetch {
    /// A fetch let go of stops `yt-dlp` and leaves no partial file.
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Places `yt-dlp` may be when it is not on the `PATH` a desktop app gets,
/// which on macOS leaves out Homebrew's folders.
fn candidates() -> Vec<PathBuf> {
    let mut list = vec![PathBuf::from("yt-dlp")];
    if cfg!(target_os = "macos") {
        list.push("/opt/homebrew/bin/yt-dlp".into());
        list.push("/usr/local/bin/yt-dlp".into());
    }
    if cfg!(unix)
        && let Some(home) = std::env::var_os("HOME")
    {
        list.push(Path::new(&home).join(".local/bin/yt-dlp"));
    }
    list
}

/// The arguments `yt-dlp` runs with to fetch `url` into `output`.
pub fn arguments(url: &str, output: &Path, proxy: &str) -> Vec<std::ffi::OsString> {
    let mut arguments: Vec<std::ffi::OsString> = [
        "--no-playlist",
        "--no-progress",
        "--quiet",
        "--no-warnings",
        "--no-mtime",
        "--format",
        FORMAT,
        "--merge-output-format",
        "mp4",
        "--max-filesize",
        MAX_SIZE,
    ]
    .into_iter()
    .map(Into::into)
    .collect();
    if !proxy.trim().is_empty() {
        arguments.push("--proxy".into());
        arguments.push(proxy.trim().into());
    }
    arguments.push("--output".into());
    arguments.push(output.as_os_str().to_owned());
    // The address can never be read as an option.
    arguments.push("--".into());
    arguments.push(url.into());
    arguments
}

fn fetch(video: &Video, dir: &Path, proxy: &str, cancel: &AtomicBool) -> Result<PathBuf, Failure> {
    fetch_with(&candidates(), video, dir, proxy, cancel)
}

/// Fetches with the first of `programs` that starts.
fn fetch_with(
    programs: &[PathBuf],
    video: &Video,
    dir: &Path,
    proxy: &str,
    cancel: &AtomicBool,
) -> Result<PathBuf, Failure> {
    std::fs::create_dir_all(dir).map_err(|error| {
        log::warn!("could not make the web video folder: {error}");
        Failure::Failed
    })?;
    let key = video.key();
    let partial = dir.join(format!("{key}.download.mp4"));
    let finished = dir.join(format!("{key}.mp4"));
    let mut child = None;
    for program in programs {
        let mut command = Command::new(program);
        command
            .args(arguments(&video.url, &partial, proxy))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window flashes up over Zeus.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        match command.spawn() {
            Ok(spawned) => {
                child = Some(spawned);
                break;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                log::warn!("could not start yt-dlp: {error}");
                return Err(Failure::Failed);
            }
        }
    }
    let child = child.ok_or(Failure::Missing)?;
    let outcome = wait(child, cancel);
    let result = match outcome {
        // The address and yt-dlp's words may name the video, so neither is
        // logged.
        Some(true) if partial.is_file() => std::fs::rename(&partial, &finished)
            .map(|()| finished)
            .map_err(|error| {
                log::warn!("could not keep a fetched web video: {error}");
                Failure::Failed
            }),
        Some(_) => {
            log::warn!("yt-dlp made no playable video");
            Err(Failure::Failed)
        }
        None => Err(Failure::Failed),
    };
    clean_partials(dir, &key);
    trim(dir, KEEP);
    result
}

/// Waits for `yt-dlp` and says whether it succeeded, or `None` when it was
/// cancelled or ran out of time and was stopped.
fn wait(mut child: Child, cancel: &AtomicBool) -> Option<bool> {
    let deadline = Instant::now() + DEADLINE;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status.success()),
            Ok(None) if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline => {
                if !cancel.load(Ordering::Relaxed) {
                    log::warn!("yt-dlp ran out of time");
                }
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(error) => {
                log::warn!("could not wait for yt-dlp: {error}");
                return None;
            }
        }
    }
}

/// Removes what a stopped or failed fetch of `key` left behind: the partial
/// file and the separate tracks `yt-dlp` merges.
fn clean_partials(dir: &Path, key: &str) {
    let prefix = format!("{key}.download");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Keeps the `keep` most recently fetched videos in `dir` and removes the rest.
pub fn trim(dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut videos: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.ends_with(".mp4") && !name.contains(".download")
        })
        .filter_map(|entry| {
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, entry.path()))
        })
        .collect();
    videos.sort_by_key(|video| std::cmp::Reverse(video.0));
    for (_, path) in videos.into_iter().skip(keep) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site_and_id(link: &str) -> Option<(Site, String)> {
        recognize(link).map(|video| (video.site, video.id))
    }

    #[test]
    fn youtube_links_of_every_shape_are_recognised() {
        let id = "dQw4w9WgXcQ";
        for link in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtube.com/watch?feature=share&v=dQw4w9WgXcQ&list=PL123",
            "http://m.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ?si=tracking",
            "https://www.youtube.com/shorts/dQw4w9WgXcQ",
            "https://www.youtube.com/live/dQw4w9WgXcQ",
            "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
        ] {
            assert_eq!(
                site_and_id(link),
                Some((Site::YouTube, id.into())),
                "{link}"
            );
        }
        let video = recognize("https://youtu.be/dQw4w9WgXcQ?si=tracking&t=42").unwrap();
        assert_eq!(video.url, "https://www.youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(video.key(), "yt-dQw4w9WgXcQ");
        assert!(is_web_video(&video.message()));
        assert_eq!(site_name(&video.message()), Some("YouTube"));
        assert_eq!(site_name("3EB0C0FFEE"), None);
    }

    #[test]
    fn instagram_reels_and_posts_are_recognised() {
        for link in [
            "https://www.instagram.com/reel/C1a2B3c4D5e/",
            "https://instagram.com/reels/C1a2B3c4D5e?igsh=abc",
            "https://www.instagram.com/p/C1a2B3c4D5e/",
            "https://www.instagram.com/someone/reel/C1a2B3c4D5e/",
        ] {
            assert_eq!(
                site_and_id(link),
                Some((Site::Instagram, "C1a2B3c4D5e".into())),
                "{link}"
            );
        }
        assert_eq!(
            recognize("https://instagram.com/p/C1a2B3c4D5e")
                .unwrap()
                .url,
            "https://www.instagram.com/reel/C1a2B3c4D5e/"
        );
    }

    #[test]
    fn other_links_open_as_before() {
        for link in [
            "https://www.youtube.com/",
            "https://www.youtube.com/@channel",
            "https://www.youtube.com/playlist?list=PL123",
            "https://www.youtube.com/watch?v=short",
            "https://www.youtube.com/watch?v=../../etc/pa",
            "https://youtu.be/",
            "https://www.instagram.com/someone/",
            "https://www.instagram.com/stories/someone/123/",
            "https://example.com/watch?v=dQw4w9WgXcQ",
            "https://notyoutube.com/watch?v=dQw4w9WgXcQ",
            "ftp://youtube.com/watch?v=dQw4w9WgXcQ",
            "not a link",
        ] {
            assert_eq!(recognize(link), None, "{link}");
        }
    }

    #[test]
    fn the_address_comes_last_and_never_as_an_option() {
        let arguments = arguments(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            Path::new("/cache/yt.download.mp4"),
            " socks5://127.0.0.1:1080 ",
        );
        let arguments: Vec<_> = arguments
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();
        let n = arguments.len();
        assert_eq!(arguments[n - 2], "--");
        assert_eq!(
            arguments[n - 1],
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        );
        let proxy = arguments.iter().position(|a| a == "--proxy").unwrap();
        assert_eq!(arguments[proxy + 1], "socks5://127.0.0.1:1080");
        assert!(arguments.iter().any(|a| a == "--no-playlist"));
        let without = super::arguments("https://x", Path::new("/o"), "");
        assert!(!without.iter().any(|a| a == "--proxy"));
    }

    #[test]
    fn the_cache_keeps_only_the_newest_videos() {
        let dir = tempfile::tempdir().unwrap();
        let start = std::time::SystemTime::now() - Duration::from_secs(100);
        for index in 0..6u64 {
            let path = dir.path().join(format!("yt-{index}.mp4"));
            std::fs::write(&path, b"video").unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(start + Duration::from_secs(index * 10))
                .unwrap();
        }
        std::fs::write(dir.path().join("yt-9.download.mp4"), b"part").unwrap();
        trim(dir.path(), 2);
        let mut left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["yt-4.mp4", "yt-5.mp4", "yt-9.download.mp4"]);
        clean_partials(dir.path(), "yt-9");
        assert!(!dir.path().join("yt-9.download.mp4").exists());
    }

    #[test]
    fn no_yt_dlp_is_missing_and_a_failed_one_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let video = recognize("https://youtu.be/dQw4w9WgXcQ").unwrap();
        let cancel = AtomicBool::new(false);
        let nowhere = dir.path().join("no-such-yt-dlp");
        assert_eq!(
            fetch_with(
                std::slice::from_ref(&nowhere),
                &video,
                dir.path(),
                "",
                &cancel
            ),
            Err(Failure::Missing)
        );
        if cfg!(unix) {
            // `false` exits with a failure whatever it is given.
            assert_eq!(
                fetch_with(&[nowhere, "false".into()], &video, dir.path(), "", &cancel),
                Err(Failure::Failed)
            );
            assert_eq!(cached(dir.path(), &video), None);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_finished_fetch_is_kept_under_the_videos_key() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("fake-yt-dlp");
        std::fs::write(
            &fake,
            "#!/bin/sh\nwhile [ \"$1\" != --output ]; do shift; done\nprintf video > \"$2\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cache = dir.path().join("web-video");
        let video = recognize("https://www.instagram.com/reel/C1a2B3c4D5e/").unwrap();
        let path = fetch_with(&[fake], &video, &cache, "", &AtomicBool::new(false)).unwrap();
        assert_eq!(path, cache.join("ig-C1a2B3c4D5e.mp4"));
        assert_eq!(std::fs::read(&path).unwrap(), b"video");
        assert_eq!(cached(&cache, &video), Some(path));
        assert!(!cache.join("ig-C1a2B3c4D5e.download.mp4").exists());
    }

    #[test]
    fn a_cached_video_is_found_by_its_key() {
        let dir = tempfile::tempdir().unwrap();
        let video = recognize("https://youtu.be/dQw4w9WgXcQ").unwrap();
        assert_eq!(cached(dir.path(), &video), None);
        std::fs::write(dir.path().join("yt-dQw4w9WgXcQ.mp4"), b"video").unwrap();
        assert_eq!(
            cached(dir.path(), &video),
            Some(dir.path().join("yt-dQw4w9WgXcQ.mp4"))
        );
    }
}
