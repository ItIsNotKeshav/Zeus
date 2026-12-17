//! Sticker files on disk: saved stickers and sticker packs.
//!
//! Saved stickers are WebP files named by their content hash. Every pack is a
//! folder of WebP files under `packs/`. A pack put together in ZapFast is
//! marked local in its `pack.json` and names each file by its content hash, so
//! a sticker belongs to a local pack by what it is, not where it came from:
//! the same picture filed from Saved, Recent or another pack is one member,
//! and moving the profile keeps every pack intact. Deleting a local pack
//! removes its copies only.
//!
//! A sound sticker keeps its sound beside its picture: `<hash>.ogg` next to
//! `<hash>.webp`, an Opus track. Saving copies it along, removing deletes it,
//! and everything that reads stickers keeps reading the WebP.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::StickerPack;

/// The file that describes a pack's name, kind, and sticker order.
const MANIFEST: &str = "pack.json";

/// A pack's `pack.json`. Imported packs written before it existed have none.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
struct Manifest {
    name: String,
    /// Put together in ZapFast rather than imported.
    #[serde(default)]
    local: bool,
    /// Creation time in Unix seconds, which orders local packs.
    #[serde(default)]
    created: i64,
    /// File names in the order the stickers were added.
    #[serde(default)]
    stickers: Vec<String>,
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    serde_json::from_slice(&std::fs::read(dir.join(MANIFEST)).ok()?).ok()
}

fn write_manifest(dir: &Path, manifest: &Manifest) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(manifest).map_err(|error| error.to_string())?;
    std::fs::write(dir.join(MANIFEST), json).map_err(|error| error.to_string())
}

/// Lowercase hex SHA-256 of a sticker's bytes, its identity everywhere.
pub fn content_hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_webp(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "webp")
}

fn modified(path: &Path) -> std::time::SystemTime {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
}

/// Every pack under `root`, newest first. Local packs keep their creation
/// order even as stickers are added, and an empty local pack still lists so
/// it can receive its first sticker.
pub fn packs(root: &Path) -> Vec<StickerPack> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut packs: Vec<(i64, StickerPack)> = entries
        .flatten()
        .filter_map(|entry| {
            let dir = entry.path();
            if !dir.is_dir() {
                return None;
            }
            let manifest = read_manifest(&dir);
            let mut stickers: Vec<PathBuf> = std::fs::read_dir(&dir)
                .ok()?
                .flatten()
                .map(|file| file.path())
                .filter(|path| is_webp(path))
                .collect();
            stickers.sort();
            let local = manifest.as_ref().is_some_and(|manifest| manifest.local);
            if let Some(manifest) = &manifest {
                // Listed files first, in the order they were added.
                let rank = |path: &PathBuf| {
                    let name = path.file_name().map(|name| name.to_string_lossy());
                    manifest
                        .stickers
                        .iter()
                        .position(|listed| Some(listed.as_str()) == name.as_deref())
                        .unwrap_or(usize::MAX)
                };
                stickers.sort_by_key(rank);
            }
            if stickers.is_empty() && !local {
                return None;
            }
            let when = match &manifest {
                Some(manifest) if manifest.local => manifest.created,
                _ => modified(&dir)
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |age| age.as_secs() as i64),
            };
            let name = manifest
                .map(|manifest| manifest.name)
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| entry.file_name().to_string_lossy().into_owned());
            Some((
                when,
                StickerPack {
                    name,
                    dir,
                    stickers,
                    local,
                },
            ))
        })
        .collect();
    // Equal times keep a stable order by name.
    packs.sort_by(|(a_when, a), (b_when, b)| b_when.cmp(a_when).then(a.name.cmp(&b.name)));
    packs.into_iter().map(|(_, pack)| pack).collect()
}

/// Creates an empty local pack and returns its folder.
pub fn create_local_pack(root: &Path, name: &str, now: i64) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A pack needs a name".to_owned());
    }
    let dir = super::sticker_import::unique_pack_dir(root, name)?;
    write_manifest(
        &dir,
        &Manifest {
            name: name.to_owned(),
            local: true,
            created: now,
            stickers: Vec::new(),
        },
    )?;
    Ok(dir)
}

/// Files a sticker into a local pack under its content hash, or takes it out.
/// Imported packs stay as they were imported.
pub fn set_member(pack: &Path, sticker: &Path, member: bool) -> Result<(), String> {
    let mut manifest = read_manifest(pack)
        .filter(|manifest| manifest.local)
        .ok_or("Only packs made in Zeus can change")?;
    let bytes = std::fs::read(sticker).map_err(|error| error.to_string())?;
    let file = format!("{}.webp", content_hash(&bytes));
    let target = pack.join(&file);
    if member {
        // As in Saved, the sound goes first, so the pack never lists the
        // sticker without it.
        if let Some(sound) = sound_for(sticker) {
            let beside = sound_path_for(&target);
            if !beside.exists() {
                std::fs::copy(&sound, &beside).map_err(|error| error.to_string())?;
            }
        }
        if !target.exists() {
            std::fs::write(&target, &bytes).map_err(|error| error.to_string())?;
        }
        if !manifest.stickers.contains(&file) {
            manifest.stickers.push(file);
        }
    } else {
        if target.exists() {
            remove(&target)?;
        }
        manifest.stickers.retain(|listed| *listed != file);
    }
    write_manifest(pack, &manifest)
}

/// Where a sticker's sound is written: beside it, as `.ogg`.
pub fn sound_path_for(sticker: &Path) -> PathBuf {
    sticker.with_extension("ogg")
}

/// A sticker's sound, if it has one: the `.ogg` beside it, or the
/// `-sound.ogg` a received sound sticker's track downloads to.
pub fn sound_for(sticker: &Path) -> Option<PathBuf> {
    let beside = sound_path_for(sticker);
    if beside.is_file() {
        return Some(beside);
    }
    let downloaded = downloaded_sound_path(sticker)?;
    downloaded.is_file().then_some(downloaded)
}

/// Where a received sound sticker's track downloads to: `-sound.ogg` beside
/// the sticker.
pub fn downloaded_sound_path(sticker: &Path) -> Option<PathBuf> {
    let stem = sticker.file_stem()?.to_string_lossy();
    Some(sticker.with_file_name(format!("{stem}-sound.ogg")))
}

/// Removes a saved sticker and its sound.
pub fn remove(path: &Path) -> Result<(), String> {
    std::fs::remove_file(path).map_err(|error| error.to_string())?;
    let sound = sound_path_for(path);
    if sound.exists()
        && let Err(error) = std::fs::remove_file(&sound)
    {
        log::warn!("could not remove a sticker's sound: {error}");
    }
    Ok(())
}

/// Saved sticker files, newest first.
pub fn saved(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut saved: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_webp(path))
        .map(|path| (modified(&path), path))
        .collect();
    saved.sort_by_key(|(when, _)| std::cmp::Reverse(*when));
    saved.into_iter().map(|(_, path)| path).collect()
}

/// Saves a sticker under its content hash to deduplicate copies, and
/// returns that hash.
pub fn save(dir: &Path, path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let hash = content_hash(&bytes);
    let target = dir.join(format!("{hash}.webp"));
    // The sound goes first, so a listing never sees the sticker without it.
    if let Some(sound) = sound_for(path) {
        let beside = sound_path_for(&target);
        if !beside.exists() {
            std::fs::copy(&sound, &beside).map_err(|error| error.to_string())?;
        }
    }
    if !target.exists() {
        std::fs::write(&target, &bytes).map_err(|error| error.to_string())?;
    }
    Ok(hash)
}

/// The folder in the media cache holding one name per distinct sticker.
const SHARED: &str = "shared";

/// Whether `path` is a kind of file many messages carry the same copy of: a
/// sticker, or a sticker's sound.
fn shareable(path: &Path) -> bool {
    is_webp(path)
        || path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with("-sound.ogg"))
}

/// How many names the file at `path` has on disk.
#[cfg(unix)]
fn links(path: &Path) -> io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(std::fs::metadata(path)?.nlink())
}

/// How many names the file at `path` has on disk.
#[cfg(windows)]
fn links(path: &Path) -> io::Result<u64> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let file = std::fs::File::open(path)?;
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for the whole call, and `information` is a
    // valid place for the answer.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(u64::from(information.nNumberOfLinks))
}

/// What a cached file of `len` bytes takes on disk, its part of it when other
/// names share the same bytes.
pub fn disk_share(path: &Path, len: u64) -> u64 {
    if !shareable(path) {
        return len;
    }
    len / links(path).unwrap_or(1).max(1)
}

fn shared_path(media: &Path, path: &Path, bytes: &[u8]) -> PathBuf {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    media
        .join(SHARED)
        .join(format!("{}.{extension}", content_hash(bytes)))
}

/// Makes the file at `path`, in the media cache `media`, share its bytes on
/// disk with every other cached copy of the same sticker or sound. Each
/// message keeps a name of its own (a hard link), so deleting one never takes
/// the sticker from another. A file system without hard links keeps the copy.
/// Returns whether the copy at `path` gave way to bytes already held.
pub fn share_copy(media: &Path, path: &Path) -> io::Result<bool> {
    if path.parent() != Some(media) || !shareable(path) || links(path)? > 1 {
        return Ok(false);
    }
    let bytes = std::fs::read(path)?;
    let shared = shared_path(media, path, &bytes);
    match std::fs::read(&shared) {
        Ok(held) if held == bytes => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            // Named as a download still being written, which a later start
            // cleans up if this one is interrupted.
            let staged = media.join(format!(".{name}.part"));
            std::fs::hard_link(&shared, &staged)?;
            // Deleted meanwhile: it must not come back.
            let placed = if path.exists() {
                std::fs::rename(&staged, path)
            } else {
                Err(io::ErrorKind::NotFound.into())
            };
            if placed.is_err() {
                let _ = std::fs::remove_file(&staged);
            }
            placed.map(|()| true)
        }
        held => {
            // Nothing there, or a damaged file under this name.
            if held.is_ok() {
                std::fs::remove_file(&shared)?;
            }
            std::fs::create_dir_all(media.join(SHARED))?;
            std::fs::hard_link(path, &shared).map(|()| false)
        }
    }
}

/// [`share_copy`] for every sticker in the media cache, and drops the shared
/// names no message uses any more. Returns how many copies gave way and the
/// bytes that freed. Reads each file not shared yet, so never on the worker.
pub fn share_copies(media: &Path) -> (usize, u64) {
    let files = |dir: &Path| {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                shareable(path)
                    && !path
                        .file_name()
                        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
            })
            .collect::<Vec<_>>()
    };
    let (mut copies, mut freed) = (0, 0);
    for path in files(media) {
        let len = std::fs::metadata(&path).map_or(0, |metadata| metadata.len());
        if share_copy(media, &path).unwrap_or(false) {
            copies += 1;
            freed += len;
        }
    }
    let shared = std::fs::read_dir(media.join(SHARED));
    for path in shared
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
    {
        if links(&path).is_ok_and(|links| links == 1) {
            let _ = std::fs::remove_file(path);
        }
    }
    (copies, freed)
}

/// Before the cached file at `path` is deleted: drops its shared name too
/// when no other message uses it, so deleting the last one deletes the bytes.
pub fn release_share(media: &Path, path: &Path) {
    if shareable(path)
        && links(path).is_ok_and(|links| links == 2)
        && let Ok(bytes) = std::fs::read(path)
    {
        let _ = std::fs::remove_file(shared_path(media, path, &bytes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each message keeps a file of its own name, all on one set of bytes,
    /// and deleting messages never takes the sticker from the others.
    #[test]
    fn copies_of_one_sticker_share_their_bytes_until_the_last_goes() {
        let root = tempfile::tempdir().expect("temp");
        let media = root.path().join("media");
        let one = sticker(&media, "chat-1.webp", b"sun");
        let two = sticker(&media, "chat-2.webp", b"sun");
        let three = sticker(&media, "other-3.webp", b"sun");
        let moon = sticker(&media, "chat-4.webp", b"moon");
        let photo = sticker(&media, "chat-5.jpg", b"sun");

        assert_eq!(share_copies(&media), (2, 6), "two copies gave way");
        assert_eq!(share_copies(&media), (0, 0), "and only once");
        for path in [&one, &two, &three, &photo] {
            assert_eq!(std::fs::read(path).expect("reads"), b"sun");
        }
        assert_eq!(links(&one).expect("links"), 4, "three and the shared name");
        assert_eq!(links(&photo).expect("links"), 1, "only stickers share");

        let shared = || {
            std::fs::read_dir(media.join(SHARED))
                .expect("lists")
                .count()
        };
        assert_eq!(shared(), 2);
        for path in [&one, &two] {
            release_share(&media, path);
            std::fs::remove_file(path).expect("removes");
        }
        assert_eq!(std::fs::read(&three).expect("still there"), b"sun");
        assert_eq!(shared(), 2);
        release_share(&media, &three);
        std::fs::remove_file(&three).expect("removes");
        assert_eq!(shared(), 1, "the last one took the bytes with it");

        // One deleted without saying so is cleaned up at the next start.
        std::fs::remove_file(&moon).expect("removes");
        share_copies(&media);
        assert_eq!(shared(), 0);
    }

    fn sticker(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        std::fs::create_dir_all(dir).expect("dirs");
        let path = dir.join(name);
        std::fs::write(&path, bytes).expect("writes");
        path
    }

    #[test]
    fn a_sticker_joins_a_local_pack_by_its_content() {
        let root = tempfile::tempdir().expect("temp");
        let packs_root = root.path().join("packs");
        let pack = create_local_pack(&packs_root, "  Bom dia  ", 10).expect("creates");
        let listed = packs(&packs_root);
        assert_eq!(listed.len(), 1, "an empty local pack still lists");
        assert_eq!(listed[0].name, "Bom dia");
        assert!(listed[0].local);
        assert!(listed[0].stickers.is_empty());

        // The same picture from two places is one member.
        let cached = sticker(&root.path().join("cache"), "msg-1.webp", b"sun");
        let copy = sticker(&root.path().join("other"), "000.webp", b"sun");
        set_member(&pack, &cached, true).expect("adds");
        set_member(&pack, &copy, true).expect("adds again");
        let moon = sticker(&root.path().join("cache"), "msg-2.webp", b"moon");
        set_member(&pack, &moon, true).expect("adds");
        let stickers = &packs(&packs_root)[0].stickers;
        assert_eq!(
            stickers
                .iter()
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            vec![
                format!("{}.webp", content_hash(b"sun")),
                format!("{}.webp", content_hash(b"moon")),
            ],
            "members keep the order they were added in"
        );

        // Removing through a different copy of the picture still removes it,
        // and the source files stay where they were.
        set_member(&pack, &copy, false).expect("removes");
        assert_eq!(packs(&packs_root)[0].stickers.len(), 1);
        assert!(cached.exists() && copy.exists());
    }

    #[test]
    fn a_sound_sticker_keeps_its_sound_in_a_local_pack() {
        let root = tempfile::tempdir().expect("temp");
        let packs_root = root.path().join("packs");
        let pack = create_local_pack(&packs_root, "Loud", 10).expect("creates");
        // A received sound sticker, its track downloaded beside it.
        let cached = sticker(&root.path().join("cache"), "chat-msg.webp", b"horn");
        std::fs::write(root.path().join("cache/chat-msg-sound.ogg"), b"OggS honk").expect("writes");
        set_member(&pack, &cached, true).expect("adds");
        let member = packs(&packs_root)[0].stickers[0].clone();
        assert_eq!(member, pack.join(format!("{}.webp", content_hash(b"horn"))));
        assert_eq!(
            std::fs::read(sound_for(&member).expect("the sound came along")).expect("reads"),
            b"OggS honk"
        );
        assert_eq!(
            packs(&packs_root)[0].stickers.len(),
            1,
            "the sound is no sticker"
        );
        // Taking it out takes its sound too, and leaves the original alone.
        set_member(&pack, &cached, false).expect("removes");
        assert!(!sound_path_for(&member).exists());
        assert!(root.path().join("cache/chat-msg-sound.ogg").exists());
    }

    #[test]
    fn imported_packs_do_not_change_and_empty_ones_are_hidden() {
        let root = tempfile::tempdir().expect("temp");
        let packs_root = root.path().join("packs");
        let imported = packs_root.join("Frogs");
        sticker(&imported, "000.webp", b"frog");
        std::fs::create_dir_all(packs_root.join("Empty")).expect("dirs");
        let loose = sticker(root.path(), "x.webp", b"x");
        assert!(set_member(&imported, &loose, true).is_err());
        let listed = packs(&packs_root);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "Frogs");
        assert!(!listed[0].local);
    }

    #[test]
    fn local_packs_keep_their_creation_order() {
        let root = tempfile::tempdir().expect("temp");
        let packs_root = root.path().join("packs");
        let first = create_local_pack(&packs_root, "Futebol", 10).expect("creates");
        create_local_pack(&packs_root, "Trabalho", 20).expect("creates");
        // Filing into the older pack must not move it ahead.
        let loose = sticker(&root.path().join("loose"), "a.webp", b"a");
        set_member(&first, &loose, true).expect("adds");
        let names: Vec<String> = packs(&packs_root)
            .into_iter()
            .map(|pack| pack.name)
            .collect();
        assert_eq!(names, vec!["Trabalho", "Futebol"]);
        // The same name makes a second pack, not a merge.
        create_local_pack(&packs_root, "Futebol", 30).expect("creates");
        assert_eq!(packs(&packs_root).len(), 3);
        assert!(create_local_pack(&packs_root, "   ", 40).is_err());
    }

    #[test]
    fn a_sound_stickers_sound_is_saved_found_and_removed_with_it() {
        let root = tempfile::tempdir().expect("temp");
        let made = sticker(&root.path().join("made"), "abc.webp", b"picture");
        std::fs::write(sound_path_for(&made), b"OggS sound").expect("writes");
        let silent = sticker(&root.path().join("made"), "quiet.webp", b"quiet");
        assert_eq!(sound_for(&made), Some(root.path().join("made/abc.ogg")));
        assert_eq!(sound_for(&silent), None);

        let saved_dir = root.path().join("saved");
        let hash = save(&saved_dir, &made).expect("saves");
        save(&saved_dir, &silent).expect("saves");
        let kept = saved_dir.join(format!("{hash}.webp"));
        assert_eq!(
            std::fs::read(sound_for(&kept).expect("the sound came along")).expect("reads"),
            b"OggS sound"
        );
        // A listing shows the stickers, not their sounds.
        assert_eq!(saved(&saved_dir).len(), 2);

        remove(&kept).expect("removes");
        assert!(!kept.exists());
        assert!(!sound_path_for(&kept).exists(), "its sound goes too");
        assert_eq!(saved(&saved_dir).len(), 1);
    }

    #[test]
    fn a_received_sound_stickers_downloaded_track_counts_as_its_sound() {
        let root = tempfile::tempdir().expect("temp");
        let cached = sticker(root.path(), "chat-msg.webp", b"picture");
        std::fs::write(root.path().join("chat-msg-sound.ogg"), b"OggS").expect("writes");
        assert_eq!(
            sound_for(&cached),
            Some(root.path().join("chat-msg-sound.ogg"))
        );
    }

    #[test]
    fn saving_twice_keeps_one_copy() {
        let root = tempfile::tempdir().expect("temp");
        let source = sticker(&root.path().join("cache"), "a.webp", b"a");
        let saved_dir = root.path().join("saved");
        save(&saved_dir, &source).expect("saves");
        save(&saved_dir, &source).expect("saves");
        assert_eq!(saved(&saved_dir).len(), 1);
    }
}
