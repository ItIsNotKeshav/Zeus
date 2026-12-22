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
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::backend::Waker;

/// H.264 in an 8-bit profile (Baseline 42, Main 4D, Extended 58, High 64),
/// the only kind the player decodes: OpenH264 cannot decode High 10, which
/// yt-dlp also names `avc1`. The `?` lets a format of unknown codec through,
/// as Instagram's often are; [`playable`] looks at the file itself.
const H264: &str = "[vcodec~=?'^avc1\\.(42|4[dD]|58|64)|^h264']";

/// The sharpest picture asked for by default, as sites name it: the pixels
/// along the shorter side, so a portrait reel of 1080x1920 is 1080p.
pub const FULL_HD: u32 = 1080;
/// The sharpest picture asked for with the experimental 2K setting on.
pub const TWO_K: u32 = 1440;

/// The formats to ask for, best first; [`arguments`] sorts each by the
/// sharpest up to the size wanted, never by a filter on the height, which
/// turned away every portrait video. Sites serve their sharper versions as a
/// picture track and a sound track apart, which `yt-dlp` joins with `ffmpeg`
/// (`merge`), and a picture under 300 MB keeps the whole within
/// [`MAX_BYTES`]. Without `ffmpeg`, or when there are none, one file with
/// both tracks (often only 360p on YouTube), and last any MP4, whose codec a
/// site may name wrongly. YouTube offers 2K only as VP9 or AV1, which the
/// player cannot decode, so 2K mostly ends at 1080p.
fn formats(merge: bool) -> String {
    let single = format!("b{H264}[ext=mp4]/b[ext=mp4]");
    if merge {
        format!("bv{H264}[filesize_approx<?300M]+ba[acodec^=mp4a]/{single}")
    } else {
        single
    }
}

/// The cache file's name, without its extension: 2K copies apart from the
/// 1080p ones, so turning 2K on fetches a video again.
fn stem(video: &Video, tallest: u32) -> String {
    if tallest > FULL_HD {
        format!("{}-{tallest}p", video.key())
    } else {
        video.key()
    }
}

/// Largest file `yt-dlp` may fetch, per track.
const MAX_SIZE: &str = "400M";
/// Most bytes one fetch may write, every track together.
const MAX_BYTES: u64 = 400 << 20;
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

/// Recognises a YouTube video, Short or live link, or an Instagram reel
/// link. Anything else, Instagram photo posts included, is `None` and opens
/// as any link.
pub fn recognize(link: &str) -> Option<Video> {
    let url = reqwest::Url::parse(link.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let segments: Vec<&str> = url
        .path_segments()?
        .filter(|segment| !segment.is_empty())
        .collect();
    match (host, segments.as_slice()) {
        ("youtu.be", [id]) => youtube(id),
        ("youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtube-nocookie.com", path) => {
            match path {
                ["watch"] => url
                    .query_pairs()
                    .filter(|(name, _)| name == "v")
                    .find_map(|(_, value)| youtube(&value)),
                ["shorts" | "live" | "embed" | "v", id] => youtube(id),
                _ => None,
            }
        }
        ("instagram.com" | "m.instagram.com", path) => {
            let (kind, code) = match path {
                [kind @ ("reel" | "reels" | "tv"), code] => (*kind, *code),
                // A profile's own reel link: instagram.com/<name>/reel/<code>.
                [name, kind @ ("reel" | "reels" | "tv"), code] if !RESERVED.contains(name) => {
                    (*kind, *code)
                }
                _ => return None,
            };
            if !id_like(code, 5, 64) {
                return None;
            }
            let kind = if kind == "tv" { "tv" } else { "reel" };
            Some(Video {
                site: Site::Instagram,
                id: code.to_owned(),
                url: format!("https://www.instagram.com/{kind}/{code}/"),
            })
        }
        _ => None,
    }
}

/// Instagram paths that are not a profile's name.
const RESERVED: &[&str] = &[
    "about",
    "accounts",
    "developer",
    "direct",
    "explore",
    "legal",
    "p",
    "reel",
    "reels",
    "stories",
    "tv",
];

fn youtube(id: &str) -> Option<Video> {
    id_like(id, 11, 11).then(|| Video {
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

/// The cached file for `video`, if one was fetched before. Finding it marks
/// it as just used, so the cache lets go of the videos played longest ago.
pub fn cached(dir: &Path, video: &Video, tallest: u32) -> Option<PathBuf> {
    let path = dir.join(format!("{}.mp4", stem(video, tallest)));
    if !path.is_file() {
        return None;
    }
    if let Ok(file) = std::fs::File::options().write(true).open(&path) {
        let _ = file.set_modified(std::time::SystemTime::now());
    }
    Some(path)
}

/// Why a video could not be fetched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No `yt-dlp` was found.
    Missing,
    /// The site wants a sign-in, or took `yt-dlp` for a robot.
    SignIn,
    /// `yt-dlp` needs updating, or the JavaScript runtime (deno) YouTube
    /// makes it need.
    Outdated,
    /// `yt-dlp` ran and failed, ran out of time or room, or made a file the
    /// player cannot decode.
    Failed,
}

/// How to fetch: through which proxy (empty for none), and how tall a
/// picture to ask for at most.
#[derive(Clone, Debug)]
pub struct Request {
    pub proxy: String,
    pub tallest: u32,
}

/// The running `yt-dlp`, shared between the fetch's thread, which waits for
/// it, and [`Fetch`], which stops it when let go of.
type Running = Arc<Mutex<Option<Child>>>;

/// One fetch running on its own thread.
pub struct Fetch {
    pub video: Video,
    /// The link as clicked, which opens in the browser if the video cannot
    /// play here.
    pub link: String,
    /// The chat whose link it was: leaving it stops the fetch.
    pub chat: String,
    cancel: Arc<AtomicBool>,
    child: Running,
    done: Receiver<Result<PathBuf, Failure>>,
}

impl Fetch {
    /// Starts fetching `video` into `dir` with `yt-dlp` as `request` says,
    /// and wakes the window when it ends. `playing`, the
    /// file the viewer has open, is never removed to make room.
    pub fn start(
        video: Video,
        link: String,
        chat: String,
        dir: PathBuf,
        request: Request,
        playing: Option<PathBuf>,
        waker: Waker,
    ) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let child: Running = Arc::default();
        let (sender, done) = channel();
        let flag = cancel.clone();
        let running = child.clone();
        let job = video.clone();
        let spawned = std::thread::Builder::new()
            .name("web-video".into())
            .spawn(move || {
                let result = fetch_with(
                    &candidates(),
                    &job,
                    &dir,
                    &request,
                    playing.as_deref(),
                    &flag,
                    &running,
                );
                if !flag.load(Ordering::Relaxed) {
                    let _ = sender.send(result);
                    waker.wake();
                }
            });
        // With no thread the sender is gone, which `poll` reports as a
        // failure, so the link opens in the browser.
        if let Err(error) = spawned {
            log::warn!("could not start the web video thread: {error}");
        }
        Self {
            video,
            link,
            chat,
            cancel,
            child,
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
    /// A fetch let go of, by a new link, by leaving its chat or by closing
    /// Zeus, stops `yt-dlp` and whatever it started at once; its thread then
    /// removes the partial files.
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(mut child) = lock(&self.child).take() {
            stop(&mut child);
        }
    }
}

fn lock(running: &Running) -> std::sync::MutexGuard<'_, Option<Child>> {
    running
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Stops `yt-dlp` and, where the system allows, the `ffmpeg` it started to
/// join the tracks: on Linux and macOS they share a process group of their
/// own. Windows stops `yt-dlp` alone.
fn stop(child: &mut Child) {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if let Ok(group) = libc::pid_t::try_from(child.id()) {
        // SAFETY: `kill` takes no pointers; a negative id names the group
        // `yt-dlp` leads, made for it in `fetch_with`.
        unsafe {
            libc::kill(-group, libc::SIGKILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Places `yt-dlp` may be when it is not on the `PATH` a desktop app gets,
/// which on macOS leaves out Homebrew's folders.
fn candidates() -> Vec<PathBuf> {
    let mut list = vec![PathBuf::from("yt-dlp")];
    for folder in extra_folders() {
        list.push(folder.join("yt-dlp"));
    }
    list
}

/// Folders a desktop app's `PATH` may leave out, where `yt-dlp` and the
/// `ffmpeg` it merges with are often installed.
fn extra_folders() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if cfg!(target_os = "macos") {
        folders.push("/opt/homebrew/bin".into());
        folders.push("/usr/local/bin".into());
    }
    if cfg!(unix)
        && let Some(home) = std::env::var_os("HOME")
    {
        folders.push(Path::new(&home).join(".local/bin"));
    }
    folders
}

/// The `PATH` `yt-dlp` runs with: the folder it was found in and the usual
/// install folders first, so it finds `ffmpeg` beside it.
fn search_path(program: &Path) -> Option<std::ffi::OsString> {
    let mut folders: Vec<PathBuf> = program
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .into_iter()
        .chain(extra_folders())
        .collect();
    if let Some(path) = std::env::var_os("PATH") {
        folders.extend(std::env::split_paths(&path));
    }
    std::env::join_paths(folders).ok()
}

/// The arguments `yt-dlp` runs with to fetch `url` into `output`.
pub fn arguments(
    url: &str,
    output: &Path,
    proxy: &str,
    merge: bool,
    tallest: u32,
) -> Vec<std::ffi::OsString> {
    let mut arguments: Vec<std::ffi::OsString> = [
        "--no-playlist",
        "--no-progress",
        "--quiet",
        "--no-mtime",
        // A stream still live would record until the size or time ran out.
        "--match-filter",
        "!is_live & !is_upcoming",
        "--force-overwrites",
        "--no-continue",
        "--format",
        &formats(merge),
        "--format-sort",
        // `res` is the shorter side: the sharpest up to it, and only when
        // there is none the least sharp above it.
        &format!("res:{tallest},vcodec:h264"),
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

/// Why `yt-dlp` failed, from what it said, which may name the video and so
/// is never logged or shown itself.
fn reason(said: &str) -> Failure {
    let said = said.to_lowercase();
    let any = |signs: &[&str]| signs.iter().any(|sign| said.contains(sign));
    if any(&[
        "sign in to confirm",
        "login required",
        "log in",
        "empty media response",
        "--cookies",
        "rate-limit",
    ]) {
        Failure::SignIn
    } else if any(&[
        "javascript runtime",
        "challenge solving failed",
        "signature extraction failed",
        "http error 403",
    ]) {
        Failure::Outdated
    } else {
        Failure::Failed
    }
}

/// Whether `ffmpeg` runs on `path`, the `PATH` `yt-dlp` gets, so it can
/// join a picture track and a sound track.
fn has_ffmpeg(path: Option<&std::ffi::OsStr>) -> bool {
    let mut command = Command::new("ffmpeg");
    command
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.status().is_ok_and(|status| status.success())
}

/// Fetches with the first of `programs` that starts.
fn fetch_with(
    programs: &[PathBuf],
    video: &Video,
    dir: &Path,
    request: &Request,
    playing: Option<&Path>,
    cancel: &AtomicBool,
    running: &Running,
) -> Result<PathBuf, Failure> {
    std::fs::create_dir_all(dir).map_err(|error| {
        log::warn!("could not make the web video folder: {error}");
        Failure::Failed
    })?;
    let key = stem(video, request.tallest);
    // Each fetch writes under a name of its own, so one stopping never
    // removes another's files, even for the same video.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let prefix = format!(
        "{key}.download-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let partial = dir.join(format!("{prefix}.mp4"));
    // What yt-dlp says, for `reason`; removed with the partial files.
    let said = dir.join(format!("{prefix}.txt"));
    let finished = dir.join(format!("{key}.mp4"));
    let mut started = false;
    for program in programs {
        let path = search_path(program);
        let mut command = Command::new(program);
        command
            .args(arguments(
                &video.url,
                &partial,
                &request.proxy,
                has_ffmpeg(path.as_deref()),
                request.tallest,
            ))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&said).map_or_else(|_| Stdio::null(), Stdio::from));
        if let Some(path) = path {
            command.env("PATH", path);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // A group of its own, so stopping it stops `ffmpeg` too.
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window flashes up over Zeus.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut slot = lock(running);
        if cancel.load(Ordering::Relaxed) {
            return Err(Failure::Failed);
        }
        match command.spawn() {
            Ok(spawned) => {
                *slot = Some(spawned);
                started = true;
                break;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                log::warn!("could not start yt-dlp: {error}");
                return Err(Failure::Failed);
            }
        }
    }
    if !started {
        return Err(Failure::Missing);
    }
    let outcome = wait(dir, &prefix, cancel, running);
    let result = match outcome {
        // The address and yt-dlp's words may name the video, so neither is
        // logged.
        Some(true) if playable(&partial) => std::fs::rename(&partial, &finished)
            .map(|()| finished)
            .map_err(|error| {
                log::warn!("could not keep a fetched web video: {error}");
                Failure::Failed
            }),
        Some(succeeded) => {
            let said = std::fs::read(&said).unwrap_or_default();
            let failure = reason(&String::from_utf8_lossy(&said));
            log::warn!(
                "yt-dlp made no playable video (exit ok: {succeeded}, file: {}, reason: {failure:?})",
                partial.is_file()
            );
            Err(failure)
        }
        None => Err(Failure::Failed),
    };
    clean_partials(dir, &prefix);
    trim(dir, KEEP, playing);
    result
}

/// Waits for `yt-dlp` and says whether it succeeded, or `None` when it was
/// cancelled, ran out of time, or wrote more than [`MAX_BYTES`] (yt-dlp's own
/// limit counts each track apart and cannot see a stream of unknown size).
fn wait(dir: &Path, prefix: &str, cancel: &AtomicBool, running: &Running) -> Option<bool> {
    let deadline = Instant::now() + DEADLINE;
    let mut polls = 0u32;
    loop {
        let mut slot = lock(running);
        // Taken by `Fetch::drop`, which stopped it.
        let child = slot.as_mut()?;
        let over = {
            polls += 1;
            polls.is_multiple_of(10) && written(dir, prefix) > MAX_BYTES
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                slot.take();
                return Some(status.success());
            }
            Ok(None) if cancel.load(Ordering::Relaxed) || over || Instant::now() >= deadline => {
                if over {
                    log::warn!("a web video grew past its limit");
                } else if !cancel.load(Ordering::Relaxed) {
                    log::warn!("yt-dlp ran out of time");
                }
                if let Some(mut child) = slot.take() {
                    stop(&mut child);
                }
                return None;
            }
            Ok(None) => {}
            Err(error) => {
                log::warn!("could not wait for yt-dlp: {error}");
                if let Some(mut child) = slot.take() {
                    stop(&mut child);
                }
                return None;
            }
        }
        drop(slot);
        std::thread::sleep(POLL);
    }
}

/// Bytes the fetch named `prefix` has written so far, every track together.
fn written(dir: &Path, prefix: &str) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(prefix))
        .filter_map(|entry| entry.metadata().ok())
        .map(|metadata| metadata.len())
        .sum()
}

/// Whether the player can decode `path`: an MP4 whose picture is H.264 in
/// an 8-bit profile (Baseline, Main, Extended or High). yt-dlp may name a
/// format `avc1` that is High 10, or hand over a file that is no MP4.
pub fn playable(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(size) = file.metadata().map(|metadata| metadata.len()) else {
        return false;
    };
    if size == 0 {
        return false;
    }
    let Ok(mp4) = crate::mp4_guard::read_header(std::io::BufReader::new(file), size) else {
        return false;
    };
    mp4.tracks()
        .values()
        .find(|track| track.track_type().ok() == Some(mp4::TrackType::Video))
        .and_then(|track| track.trak.mdia.minf.stbl.stsd.avc1.as_ref())
        .is_some_and(|avc1| matches!(avc1.avcc.avc_profile_indication, 66 | 77 | 88 | 100))
}

/// Removes what one fetch left behind: its partial file and the separate
/// tracks `yt-dlp` merges.
fn clean_partials(dir: &Path, prefix: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(prefix) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Keeps the `keep` most recently used videos in `dir` and removes the rest,
/// never `playing`, the one the viewer has open.
pub fn trim(dir: &Path, keep: usize, playing: Option<&Path>) {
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
        if Some(path.as_path()) != playing {
            let _ = std::fs::remove_file(path);
        }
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
            "https://youtube.com/watch?v=bad&v=dQw4w9WgXcQ",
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
            "https://www.instagram.com/someone/reel/C1a2B3c4D5e/",
        ] {
            assert_eq!(
                site_and_id(link),
                Some((Site::Instagram, "C1a2B3c4D5e".into())),
                "{link}"
            );
        }
        assert_eq!(
            recognize("https://instagram.com/reels/C1a2B3c4D5e")
                .unwrap()
                .url,
            "https://www.instagram.com/reel/C1a2B3c4D5e/"
        );
        assert_eq!(
            recognize("https://instagram.com/tv/C1a2B3c4D5e")
                .unwrap()
                .url,
            "https://www.instagram.com/tv/C1a2B3c4D5e/"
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
            // A photo post fails in yt-dlp, so it is left to the browser.
            "https://www.instagram.com/p/C1a2B3c4D5e/",
            "https://www.instagram.com/accounts/reel/login123/",
            "https://youtu.be/dQw4w9WgXcQ/extra",
            "https://www.youtube.com/shorts/dQw4w9WgXcQ/extra",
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
            true,
            FULL_HD,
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
        let filter = arguments
            .iter()
            .position(|a| a == "--match-filter")
            .unwrap();
        assert_eq!(arguments[filter + 1], "!is_live & !is_upcoming");
        let without = super::arguments("https://x", Path::new("/o"), "", false, FULL_HD);
        assert!(!without.iter().any(|a| a == "--proxy"));
    }

    #[test]
    fn tracks_are_joined_only_with_ffmpeg() {
        let merged = formats(true);
        assert!(merged.starts_with("bv[") && merged.contains("+ba[acodec^=mp4a]/"));
        assert!(merged.contains("[filesize_approx<?300M]"));
        let single = formats(false);
        assert!(!single.contains('+'), "nothing to join without ffmpeg");
        assert!(merged.ends_with(&single));
        // A portrait 1080p video is 1920 tall, so no height is ruled out.
        assert!(!merged.contains("height"));
    }

    #[test]
    fn the_size_wanted_sorts_formats_and_2k_is_kept_apart() {
        for (tallest, sort) in [(FULL_HD, "res:1080,"), (TWO_K, "res:1440,")] {
            let arguments = super::arguments("https://x", Path::new("/o"), "", true, tallest);
            let at = arguments.iter().position(|a| a == "--format-sort").unwrap();
            assert!(arguments[at + 1].to_string_lossy().starts_with(sort));
        }
        let video = recognize("https://youtu.be/dQw4w9WgXcQ").unwrap();
        assert_eq!(stem(&video, FULL_HD), "yt-dQw4w9WgXcQ");
        assert_eq!(stem(&video, TWO_K), "yt-dQw4w9WgXcQ-1440p");
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("yt-dQw4w9WgXcQ.mp4"), b"video").unwrap();
        assert!(cached(dir.path(), &video, FULL_HD).is_some());
        assert_eq!(cached(dir.path(), &video, TWO_K), None, "2K fetches anew");
    }

    #[test]
    fn what_yt_dlp_says_names_the_reason() {
        for (said, failure) in [
            (
                "ERROR: [youtube] x: Sign in to confirm you're not a bot",
                Failure::SignIn,
            ),
            (
                "ERROR: [Instagram] x: Instagram sent an empty media response",
                Failure::SignIn,
            ),
            (
                "WARNING: No supported JavaScript runtime could be found",
                Failure::Outdated,
            ),
            (
                "ERROR: unable to download video data: HTTP Error 403: Forbidden",
                Failure::Outdated,
            ),
            ("ERROR: [youtube] x: Video unavailable", Failure::Failed),
            ("", Failure::Failed),
        ] {
            assert_eq!(reason(said), failure, "{said}");
        }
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
        let playing = dir.path().join("yt-0.mp4");
        trim(dir.path(), 2, Some(&playing));
        let mut left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            ["yt-0.mp4", "yt-4.mp4", "yt-5.mp4", "yt-9.download.mp4"],
            "the newest two and the one playing stay"
        );
        clean_partials(dir.path(), "yt-9");
        assert!(!dir.path().join("yt-9.download.mp4").exists());
    }

    /// Runs `fetch_with` as a fetch nobody stops.
    fn run(programs: &[PathBuf], video: &Video, dir: &Path) -> Result<PathBuf, Failure> {
        fetch_with(
            programs,
            video,
            dir,
            &Request {
                proxy: String::new(),
                tallest: FULL_HD,
            },
            None,
            &AtomicBool::new(false),
            &Running::default(),
        )
    }

    #[test]
    fn no_yt_dlp_is_missing_and_a_failed_one_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let video = recognize("https://youtu.be/dQw4w9WgXcQ").unwrap();
        let nowhere = dir.path().join("no-such-yt-dlp");
        assert_eq!(
            run(std::slice::from_ref(&nowhere), &video, dir.path()),
            Err(Failure::Missing)
        );
        if cfg!(unix) {
            // `false` exits with a failure whatever it is given.
            assert_eq!(
                run(&[nowhere, "false".into()], &video, dir.path()),
                Err(Failure::Failed)
            );
            assert_eq!(cached(dir.path(), &video, FULL_HD), None);
        }
    }

    /// A stand-in `yt-dlp` that copies `source` to the file it is asked for.
    #[cfg(unix)]
    fn fake_yt_dlp(dir: &Path, source: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let fake = dir.join("fake-yt-dlp");
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\nwhile [ \"$1\" != --output ]; do shift; done\ncp '{}' \"$2\"\n",
                source.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        fake
    }

    #[cfg(unix)]
    #[test]
    fn a_finished_fetch_is_kept_under_the_videos_key() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.mp4");
        std::fs::write(&source, crate::demo::stock::VIDEO).unwrap();
        let fake = fake_yt_dlp(dir.path(), &source);
        let cache = dir.path().join("web-video");
        let video = recognize("https://www.instagram.com/reel/C1a2B3c4D5e/").unwrap();
        let path = run(&[fake], &video, &cache).unwrap();
        assert_eq!(path, cache.join("ig-C1a2B3c4D5e.mp4"));
        assert_eq!(std::fs::read(&path).unwrap(), crate::demo::stock::VIDEO);
        assert_eq!(cached(&cache, &video, FULL_HD), Some(path));
        let left = std::fs::read_dir(&cache).unwrap().count();
        assert_eq!(left, 1, "no partial file is left");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_the_player_cannot_decode_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.mp4");
        // Not an MP4 at all, as a site's error page would be.
        std::fs::write(&source, b"<html>sign in</html>").unwrap();
        let fake = fake_yt_dlp(dir.path(), &source);
        let cache = dir.path().join("web-video");
        let video = recognize("https://youtu.be/dQw4w9WgXcQ").unwrap();
        assert_eq!(run(&[fake], &video, &cache), Err(Failure::Failed));
        assert_eq!(cached(&cache, &video, FULL_HD), None);
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 0);
        assert!(!playable(&source));
        std::fs::write(&source, crate::demo::stock::VIDEO).unwrap();
        assert!(playable(&source));
    }

    #[cfg(unix)]
    #[test]
    fn letting_go_of_a_fetch_stops_yt_dlp_and_what_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("still-running");
        // Starts a child of its own, as yt-dlp starts ffmpeg, and both wait.
        let fake = dir.path().join("slow-yt-dlp");
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\n(sleep 2; touch '{}') &\nsleep 30\n",
                marker.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let video = recognize("https://youtu.be/dQw4w9WgXcQ").unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let running = Running::default();
        let (flag, slot, cache) = (
            cancel.clone(),
            running.clone(),
            dir.path().join("web-video"),
        );
        let thread = std::thread::spawn(move || {
            let request = Request {
                proxy: String::new(),
                tallest: FULL_HD,
            };
            fetch_with(&[fake], &video, &cache, &request, None, &flag, &slot)
        });
        let started = Instant::now();
        while lock(&running).is_none() {
            assert!(started.elapsed() < Duration::from_secs(5), "never started");
            std::thread::sleep(Duration::from_millis(10));
        }
        // What `Fetch::drop` does.
        cancel.store(true, Ordering::Relaxed);
        if let Some(mut child) = lock(&running).take() {
            stop(&mut child);
        }
        assert_eq!(thread.join().unwrap(), Err(Failure::Failed));
        std::thread::sleep(Duration::from_secs(3));
        assert!(!marker.exists(), "the grandchild was stopped too");
    }

    #[test]
    fn a_cached_video_is_found_by_its_key() {
        let dir = tempfile::tempdir().unwrap();
        let video = recognize("https://youtu.be/dQw4w9WgXcQ").unwrap();
        assert_eq!(cached(dir.path(), &video, FULL_HD), None);
        std::fs::write(dir.path().join("yt-dQw4w9WgXcQ.mp4"), b"video").unwrap();
        assert_eq!(
            cached(dir.path(), &video, FULL_HD),
            Some(dir.path().join("yt-dQw4w9WgXcQ.mp4"))
        );
    }
}
