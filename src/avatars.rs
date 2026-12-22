//! The profile pictures the window draws.
//!
//! They used to share [`crate::image_cache`] with chat photos and stickers,
//! which made them flicker while scrolling: a run of photos pushed them out,
//! half a minute without input dropped all but the ones on screen, a changed
//! picture was forgotten before its new file was decoded, and each reload
//! waited behind whole photos on one decoder thread. The coloured initials
//! showed in the meantime, a row at a time.
//!
//! Here they are apart, with room of their own that photos cannot take:
//!
//! - A picture drawn for the first time is decoded on a thread of its own,
//!   and the frame waits a few milliseconds ([`PATIENCE`]) for it, so a row
//!   scrolls into view with its picture rather than gaining it a frame later.
//! - A picture that changed ([`refresh`]) keeps showing until the new one is
//!   decoded, then the two swap within a frame.
//! - One decoded at another size stands in while the size wanted is decoded.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant, SystemTime};

/// Pictures kept decoded. Anything the current frame drew is always kept, so
/// this only bounds what has scrolled away.
const RESIDENT: usize = 512;

/// The most texture memory they may take, in bytes. A chat list's take 16 to
/// 36 KB each, so this is hundreds of chats; the info panel's large portraits
/// are freed as it closes.
const BUDGET: usize = 16 * 1024 * 1024;

/// How long one frame waits, in all, for pictures it draws for the first
/// time. A preview is a few kilobytes and is read and decoded in well under a
/// millisecond; a large file, or a slow disk, shows a frame or more later.
const PATIENCE: Duration = Duration::from_millis(8);

/// How long a downloaded picture is used without asking whether it changed.
/// WhatsApp also says when one does.
pub(crate) const FRESH: Duration = Duration::from_secs(24 * 60 * 60);

/// What the picture cache on disk holds for a chat.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum OnDisk {
    Missing,
    /// Downloaded within [`FRESH`]; `None` when there was no picture.
    Fresh(Option<PathBuf>),
    /// To be asked for again, and shown until the answer comes.
    Stale(PathBuf),
}

/// Looks up the picture file at `path` in the cache.
pub(crate) fn on_disk(path: PathBuf) -> OnDisk {
    let Ok(metadata) = path.metadata() else {
        return OnDisk::Missing;
    };
    let fresh = metadata
        .modified()
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age < FRESH);
    match (fresh, metadata.len() > 0) {
        (true, true) => OnDisk::Fresh(Some(path)),
        (true, false) => OnDisk::Fresh(None),
        (false, true) => OnDisk::Stale(path),
        (false, false) => OnDisk::Missing,
    }
}

/// Makes the picture file at `path` one to ask for again, without taking it
/// from the window that still shows it.
pub(crate) fn expire(path: &Path) {
    let aged = std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(SystemTime::now() - 2 * FRESH));
    if aged.is_err() {
        let _ = std::fs::remove_file(path);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// To be read from its file when it is next drawn.
    Wanted,
    /// With the decoder thread.
    Decoding,
    Done,
}

/// One file decoded at one size.
struct Picture {
    side: u32,
    state: State,
    /// Counts the times the file changed, so a decode that began before the
    /// last change is not taken for the new picture.
    version: u64,
    /// Decoded, and to be uploaded when it is next drawn.
    decoded: Option<egui::ColorImage>,
    /// What is drawn: while a changed file is being read, its old picture.
    texture: Option<egui::TextureHandle>,
    /// The main window's frame it was last drawn on.
    frame: u64,
}

impl Picture {
    fn bytes(&self) -> usize {
        self.texture.as_ref().map_or(0, |texture| {
            let [width, height] = texture.size();
            width * height * 4
        })
    }
}

struct Job {
    path: PathBuf,
    side: u32,
    version: u64,
    ctx: egui::Context,
}

#[derive(Default)]
struct Store {
    pictures: HashMap<PathBuf, Vec<Picture>>,
    versions: u64,
    jobs: Option<mpsc::Sender<Job>>,
    /// The frame `waited` counts for.
    frame: u64,
    waited: Duration,
}

impl Store {
    fn find(&mut self, path: &Path, side: u32) -> Option<&mut Picture> {
        self.pictures
            .get_mut(path)?
            .iter_mut()
            .find(|picture| picture.side == side)
    }
}

#[derive(Default)]
struct Shared {
    store: Mutex<Store>,
    decoded: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|p| p.into_inner())
    }
}

fn shared(ctx: &egui::Context) -> Arc<Shared> {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Arc<Shared>>(egui::Id::new("profile-pictures"))
            .clone()
    })
}

/// The picture at `path` as drawn `size` points across, or `None` while there
/// is nothing to show of it.
pub fn texture(ctx: &egui::Context, path: &Path, size: f32) -> Option<egui::load::SizedTexture> {
    let side = crate::image_cache::avatar_step(size * ctx.pixels_per_point());
    let frame = crate::image_cache::frame_nr(ctx);
    let shared = shared(ctx);
    let mut store = shared.lock();
    if store.frame != frame {
        store.frame = frame;
        store.waited = Duration::ZERO;
    }
    if store.find(path, side).is_none() {
        store.versions += 1;
        let version = store.versions;
        store
            .pictures
            .entry(path.to_path_buf())
            .or_default()
            .push(Picture {
                side,
                state: State::Wanted,
                version,
                decoded: None,
                texture: None,
                frame,
            });
    }
    let picture = store.find(path, side)?;
    picture.frame = frame;
    if picture.state == State::Wanted {
        picture.state = State::Decoding;
        let job = Job {
            path: path.to_path_buf(),
            side,
            version: picture.version,
            ctx: ctx.clone(),
        };
        if !send(&shared, &mut store, job) {
            store.find(path, side)?.state = State::Done;
        }
        store = wait(&shared, store, path, side);
    }
    let picture = store.find(path, side)?;
    // The old texture is freed once this frame, which may already have drawn
    // it, has been painted.
    if let Some(image) = picture.decoded.take() {
        picture.texture =
            Some(ctx.load_texture("profile-picture", image, egui::TextureOptions::LINEAR));
    }
    if let Some(texture) = &picture.texture {
        return Some(egui::load::SizedTexture::from_handle(texture));
    }
    // The nearest size there is, the larger of two as near.
    let other = store
        .pictures
        .get_mut(path)?
        .iter_mut()
        .filter(|picture| picture.texture.is_some())
        .min_by_key(|picture| (picture.side.abs_diff(side), u32::MAX - picture.side))?;
    other.frame = frame;
    other
        .texture
        .as_ref()
        .map(egui::load::SizedTexture::from_handle)
}

/// Waits for the decoder to finish a picture, for what is left of the frame's
/// [`PATIENCE`].
fn wait<'a>(
    shared: &'a Shared,
    mut store: MutexGuard<'a, Store>,
    path: &Path,
    side: u32,
) -> MutexGuard<'a, Store> {
    let left = PATIENCE.saturating_sub(store.waited);
    if left.is_zero() {
        return store;
    }
    let started = Instant::now();
    (store, _) = shared
        .decoded
        .wait_timeout_while(store, left, |store| {
            store
                .find(path, side)
                .is_some_and(|picture| picture.state == State::Decoding)
        })
        .unwrap_or_else(|p| p.into_inner());
    store.waited += started.elapsed();
    store
}

/// Hands a picture to the decoder thread, starting it if need be. Not decoded
/// here: a crafted picture that makes a decoder panic ends the app on the
/// interface thread (see `contain_panics`), and a slow disk would hold it.
fn send(shared: &Arc<Shared>, store: &mut Store, job: Job) -> bool {
    if store.jobs.is_none() {
        let (sender, receiver) = mpsc::channel::<Job>();
        let weak = Arc::downgrade(shared);
        let started = std::thread::Builder::new()
            .name("profile-pictures".into())
            .spawn(move || {
                while let Ok(job) = receiver.recv() {
                    let Some(shared) = weak.upgrade() else {
                        return;
                    };
                    decode(&shared, &job);
                }
            });
        if let Err(error) = started {
            log::warn!("cannot start the profile picture decoder: {error}");
            return false;
        }
        store.jobs = Some(sender);
    }
    store
        .jobs
        .as_ref()
        .is_some_and(|jobs| jobs.send(job).is_ok())
}

/// The decoder thread's part: one picture, unless it was let go or changed
/// again before its turn.
fn decode(shared: &Shared, job: &Job) {
    let wanted = |store: &mut Store| {
        store
            .find(&job.path, job.side)
            .is_some_and(|picture| picture.version == job.version)
    };
    if !wanted(&mut shared.lock()) {
        return;
    }
    let (path, side) = (job.path.as_path(), job.side);
    let decoded = std::panic::catch_unwind(|| crate::image_cache::decode_covering(path, side))
        .unwrap_or_else(|_| Err("the picture could not be decoded".to_owned()));
    let mut store = shared.lock();
    if !wanted(&mut store) {
        return;
    }
    if let Some(picture) = store.find(&job.path, job.side) {
        picture.state = State::Done;
        match decoded {
            Ok(image) => picture.decoded = Some(image),
            // One already showing stays.
            Err(error) => log::debug!("could not decode a profile picture: {error}"),
        }
    }
    drop(store);
    shared.decoded.notify_all();
    job.ctx.request_repaint_of(egui::ViewportId::ROOT);
}

/// Has the picture at `path` read again when it is next drawn, because its
/// file changed. What it showed stays until then.
pub fn refresh(ctx: &egui::Context, path: &Path) {
    let shared = shared(ctx);
    let mut store = shared.lock();
    store.versions += 1;
    let version = store.versions;
    for picture in store.pictures.get_mut(path).into_iter().flatten() {
        picture.state = State::Wanted;
        picture.version = version;
        picture.decoded = None;
    }
}

/// Frees the picture at `path` in every size.
pub fn forget(ctx: &egui::Context, path: &Path) {
    let shared = shared(ctx);
    let gone = shared.lock().pictures.remove(path);
    drop(gone);
}

/// Frees every picture: a minimized window shows none, and a graphics device
/// that went away took their textures with it.
pub fn release(ctx: &egui::Context) {
    let shared = shared(ctx);
    let gone = std::mem::take(&mut shared.lock().pictures);
    drop(gone);
}

/// How many pictures are held.
pub fn len(ctx: &egui::Context) -> usize {
    shared(ctx).lock().pictures.values().map(Vec::len).sum()
}

/// Frees the pictures drawn longest ago, until no more than [`RESIDENT`] are
/// kept and their textures fit in [`BUDGET`]. What this frame drew stays, and
/// so does the rest when the window is left alone: it is a few megabytes, and
/// the reader comes back to the same chats.
pub fn sweep(ctx: &egui::Context) {
    let frame = crate::image_cache::frame_nr(ctx);
    let shared = shared(ctx);
    let mut store = shared.lock();
    let mut count = 0;
    let mut total = 0;
    for picture in store.pictures.values().flatten() {
        count += 1;
        total += picture.bytes();
    }
    if count <= RESIDENT && total <= BUDGET {
        return;
    }
    let mut idle: Vec<(u64, PathBuf, u32, usize)> = store
        .pictures
        .iter()
        .flat_map(|(path, sizes)| sizes.iter().map(move |picture| (path, picture)))
        .filter(|(_, picture)| picture.frame < frame)
        .map(|(path, picture)| (picture.frame, path.clone(), picture.side, picture.bytes()))
        .collect();
    idle.sort_unstable();
    for (_, path, side, bytes) in idle {
        if count <= RESIDENT && total <= BUDGET {
            break;
        }
        count -= 1;
        total -= bytes;
        if let Some(sizes) = store.pictures.get_mut(&path) {
            sizes.retain(|picture| picture.side != side);
            if sizes.is_empty() {
                store.pictures.remove(&path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 3] = [200, 30, 30];
    const BLUE: [u8; 3] = [30, 30, 200];

    fn save(path: &Path, colour: [u8; 3], side: u32) {
        image::RgbImage::from_pixel(side, side, image::Rgb(colour))
            .save(path)
            .expect("saved");
    }

    /// Runs one frame of the app, sweeps as it does, and returns what
    /// `texture` gave for each path.
    fn frame(ctx: &egui::Context, time: f64, paths: &[PathBuf]) -> Vec<Option<egui::TextureId>> {
        let mut drawn = Vec::new();
        let raw = egui::RawInput {
            time: Some(time),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            drawn = paths
                .iter()
                .map(|path| texture(ui.ctx(), path, 48.0).map(|texture| texture.id))
                .collect();
            crate::image_cache::sweep(ui.ctx());
            sweep(ui.ctx());
        });
        output.textures_delta.clear();
        drawn
    }

    /// Draws `path` until it shows a picture. The first frame nearly always
    /// does; a loaded test machine may need another.
    fn shown(ctx: &egui::Context, path: &Path) -> egui::TextureId {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(id) = frame(ctx, 0.0, &[path.to_path_buf()])[0] {
                return id;
            }
            assert!(Instant::now() < deadline, "never decoded");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A long list scrolled past, a chat full of photos, and a minute away
    /// from the keyboard leave the pictures ready for the very next frame.
    #[test]
    fn a_picture_scrolled_back_to_shows_at_once() {
        let dir = tempfile::tempdir().expect("temp");
        let ctx = egui::Context::default();
        let paths: Vec<PathBuf> = (0..40)
            .map(|index| {
                let path = dir.path().join(format!("{index}.jpg"));
                save(&path, RED, 96);
                path
            })
            .collect();
        let before: Vec<_> = paths.iter().map(|path| shown(&ctx, path)).collect();
        // More photos than the photo cache holds.
        for index in 0..400 {
            crate::image_cache::include(&ctx, &format!("bytes://photo-{index}"), b"photo");
        }
        frame(&ctx, 1.0, &[]);
        frame(&ctx, 120.0, &[]);
        // Nothing may be read again: the files are gone.
        for path in &paths {
            std::fs::remove_file(path).expect("removed");
        }
        let after = frame(&ctx, 121.0, &paths);
        assert_eq!(after, before.into_iter().map(Some).collect::<Vec<_>>());
    }

    #[test]
    fn a_changed_picture_shows_the_old_one_until_the_new_is_ready() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("ada.jpg");
        save(&path, RED, 96);
        let ctx = egui::Context::default();
        let old = shown(&ctx, &path);
        save(&path, BLUE, 96);
        refresh(&ctx, &path);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            // Every frame shows one or the other, never neither.
            let now = frame(&ctx, 0.0, std::slice::from_ref(&path))[0].expect("a picture");
            if now != old {
                break;
            }
            assert!(Instant::now() < deadline, "the new one never came");
        }
        // A change that cannot be read keeps what shows.
        let new = shown(&ctx, &path);
        std::fs::write(&path, b"half a pic").expect("written");
        refresh(&ctx, &path);
        for _ in 0..20 {
            assert_eq!(shown(&ctx, &path), new);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn another_size_stands_in_while_one_is_decoded() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("ada.jpg");
        save(&path, RED, 96);
        let ctx = egui::Context::default();
        let small = shown(&ctx, &path);
        // The larger size cannot be had.
        std::fs::remove_file(&path).expect("removed");
        let mut large = None;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            large = texture(ui.ctx(), &path, 200.0).map(|texture| texture.id);
        });
        output.textures_delta.clear();
        assert_eq!(large, Some(small));
    }

    #[test]
    fn the_ones_drawn_longest_ago_go_first_past_the_limit() {
        let ctx = egui::Context::default();
        let paths: Vec<PathBuf> = (0..RESIDENT + 10)
            .map(|index| PathBuf::from(format!("/nowhere/{index}.jpg")))
            .collect();
        frame(&ctx, 0.0, &paths[..20]);
        frame(&ctx, 0.0, &paths[20..]);
        assert_eq!(len(&ctx), RESIDENT);
        let shared = shared(&ctx);
        let store = shared.lock();
        assert!(
            paths[20..]
                .iter()
                .all(|path| store.pictures.contains_key(path))
        );
    }

    #[test]
    fn a_released_picture_is_read_again() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("ada.jpg");
        save(&path, RED, 96);
        let ctx = egui::Context::default();
        shown(&ctx, &path);
        release(&ctx);
        assert_eq!(len(&ctx), 0);
        shown(&ctx, &path);
        forget(&ctx, &path);
        assert_eq!(len(&ctx), 0);
    }

    #[test]
    fn an_expired_picture_stays_on_disk_to_show_meanwhile() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("ada.jpg");
        assert_eq!(on_disk(path.clone()), OnDisk::Missing);
        std::fs::write(&path, b"picture").expect("written");
        assert_eq!(on_disk(path.clone()), OnDisk::Fresh(Some(path.clone())));
        expire(&path);
        assert_eq!(on_disk(path.clone()), OnDisk::Stale(path.clone()));
        std::fs::write(&path, b"").expect("written");
        assert_eq!(on_disk(path), OnDisk::Fresh(None));
    }
}
