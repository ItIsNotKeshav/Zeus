//! Where ZapFast keeps its files.
//!
//! Configuration, session state, and caches use separate standard platform
//! directories. Clearing a cache does not remove device keys.

use std::path::{Path, PathBuf};

use directories::ProjectDirs;

use crate::model::AccountId;

/// The name of Zeus's own folders. Linux keeps the lower-case `zeus` it has
/// always had there, which ZapFast's identity never changed.
#[cfg(any(windows, target_os = "macos"))]
const OWN_FOLDER: &str = crate::brand::NAME;
#[cfg(not(any(windows, target_os = "macos")))]
const OWN_FOLDER: &str = crate::brand::ID;

/// Which keyring entries named after a folder go with it when it moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Secrets {
    /// The archive keys of `archive.db` and `accounts/<id>/archive.db`.
    archives: bool,
    /// The proxy sign-in, named after the settings folder.
    proxy: bool,
}

/// What a keyring entry is, for [`KeyCopy`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Secret {
    /// An archive's key: from one `archive.db` path to another.
    Archive,
    /// The proxy sign-in: from one settings folder to another.
    Proxy,
}

/// Copies a keyring entry from the old path's name to the new one's and
/// reads it back. Both paths' parents exist while it runs.
type KeyCopy<'a> = dyn Fn(Secret, &Path, &Path) -> std::io::Result<()> + 'a;

fn platform_key_copy(secret: Secret, from: &Path, to: &Path) -> std::io::Result<()> {
    match secret {
        Secret::Archive => crate::archive::copy_archive_key(from, to)
            .map_err(|error| std::io::Error::other(format!("{error:#}"))),
        Secret::Proxy => {
            crate::proxy::Keyring::copy_profile(from, to).map_err(std::io::Error::other)
        }
    }
}

/// Whether anything is at `path`, a link or an unreadable entry included.
fn present(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Moves one folder whole to `to`, after copying the keyring entries named
/// after it. Fails, leaving `from` as it was, when anything is already at
/// `to`, when a key cannot be copied, or when the rename is refused.
fn move_folder(
    from: &Path,
    to: &Path,
    secrets: Secrets,
    copy_key: &KeyCopy<'_>,
) -> std::io::Result<()> {
    if present(to) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{} already exists", to.display()),
        ));
    }
    // The keys are named after the folders they sit in, which must exist to
    // be named: an empty outline of the destination stands in for it, and is
    // removed again before the rename.
    let copied = copy_keys(from, to, secrets, copy_key);
    let cleared = remove_empty_tree(to);
    copied?;
    cleared?;
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if let Err(error) = std::fs::rename(from, to) {
        if let Some(parent) = to.parent() {
            let _ = std::fs::remove_dir(parent);
        }
        return Err(error);
    }
    #[cfg(unix)]
    for dir in [from.parent(), to.parent()].into_iter().flatten() {
        if let Ok(dir) = std::fs::File::open(dir) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

fn copy_keys(
    from: &Path,
    to: &Path,
    secrets: Secrets,
    copy_key: &KeyCopy<'_>,
) -> std::io::Result<()> {
    if secrets.archives {
        let mut archives = vec![PathBuf::from("archive.db")];
        if let Ok(entries) = std::fs::read_dir(from.join("accounts")) {
            for entry in entries.flatten() {
                archives.push(
                    PathBuf::from("accounts")
                        .join(entry.file_name())
                        .join("archive.db"),
                );
            }
        }
        for relative in archives {
            let (old, new) = (from.join(&relative), to.join(&relative));
            if !old.is_file() {
                continue;
            }
            if let Some(parent) = new.parent() {
                std::fs::create_dir_all(parent)?;
            }
            copy_key(Secret::Archive, &old, &new)?;
        }
    }
    if secrets.proxy {
        std::fs::create_dir_all(to)?;
        copy_key(Secret::Proxy, from, to)?;
    }
    Ok(())
}

/// Removes `root` and the folders under it, all of which must be empty: a
/// file anywhere stops it with an error and is left alone.
fn remove_empty_tree(root: &Path) -> std::io::Result<()> {
    if !present(root) {
        return Ok(());
    }
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("{} appeared during the move", entry.path().display()),
            ));
        }
        remove_empty_tree(&entry.path())?;
    }
    std::fs::remove_dir(root)
}

/// Where `path`, under one of the folders Zeus used before 0.46, is now.
/// `None` for any other path. For attachments and wallpapers recorded
/// before the move.
pub fn moved_from_legacy(path: &Path) -> Option<PathBuf> {
    let (legacy, own) = (AppDirs::of(crate::brand::ID)?, AppDirs::own()?);
    rebase(
        path,
        &[
            (legacy.state, own.state),
            (legacy.cache, own.cache),
            (legacy.config, own.config),
        ],
    )
}

fn rebase(path: &Path, moved: &[(PathBuf, PathBuf)]) -> Option<PathBuf> {
    moved.iter().find_map(|(from, to)| {
        (from != to)
            .then(|| path.strip_prefix(from).ok())
            .flatten()
            .map(|rest| to.join(rest))
    })
}

/// Re-points every string in a settings file that names a path under a
/// moved folder, and writes the file back in one rename.
fn repoint_settings(file: &Path, moved: &[(PathBuf, PathBuf)]) -> std::io::Result<()> {
    fn walk(value: &mut serde_json::Value, moved: &[(PathBuf, PathBuf)]) -> bool {
        match value {
            serde_json::Value::String(text) => match rebase(Path::new(text.as_str()), moved) {
                Some(path) => {
                    *text = path.to_string_lossy().into_owned();
                    true
                }
                None => false,
            },
            serde_json::Value::Array(items) => items
                .iter_mut()
                .fold(false, |changed, item| walk(item, moved) | changed),
            serde_json::Value::Object(map) => map
                .values_mut()
                .fold(false, |changed, item| walk(item, moved) | changed),
            _ => false,
        }
    }
    let text = std::fs::read_to_string(file)?;
    let mut value: serde_json::Value = serde_json::from_str(&text)?;
    if !walk(&mut value, moved) {
        return Ok(());
    }
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(".moving");
    let temporary = file.with_file_name(name);
    std::fs::write(&temporary, serde_json::to_vec_pretty(&value)?)?;
    std::fs::rename(&temporary, file)
}

#[derive(Clone, Debug)]
pub struct AppDirs {
    pub config: PathBuf,
    pub state: PathBuf,
    pub cache: PathBuf,
    /// Per-user directory for the single-instance lock and control socket.
    pub runtime: PathBuf,
}

impl AppDirs {
    pub fn discover() -> Self {
        let Some(own) = Self::own() else {
            let fallback = std::env::current_dir().unwrap_or_default();
            let id = crate::brand::ID;
            return Self {
                config: fallback.join(format!("{id}-config")),
                state: fallback.join(format!("{id}-state")),
                cache: fallback.join(format!("{id}-cache")),
                runtime: fallback.join(format!("{id}-run")),
            };
        };
        match Self::of(crate::brand::ID) {
            Some(legacy) => own.or_legacy(&legacy),
            None => own,
        }
    }

    /// Zeus's own folders: `%APPDATA%\Zeus` and `%LOCALAPPDATA%\Zeus` on
    /// Windows, `~/Library/.../Zeus` on macOS, and the same `zeus` folders as
    /// always on Linux and the BSDs.
    fn own() -> Option<Self> {
        ProjectDirs::from_path(PathBuf::from(OWN_FOLDER)).map(|project| Self::of_project(&project))
    }

    /// The folders an app called `name` had under ZapFast's `me.paolino`
    /// identity: where Zeus kept its files before 0.46, and where ZapFast
    /// keeps its own.
    fn of(name: &str) -> Option<Self> {
        ProjectDirs::from("me", "paolino", name).map(|project| Self::of_project(&project))
    }

    fn of_project(project: &ProjectDirs) -> Self {
        let state = project
            .state_dir()
            .map(|path| path.to_path_buf())
            .unwrap_or_else(|| project.data_local_dir().to_path_buf());
        Self {
            config: project.config_dir().to_path_buf(),
            runtime: runtime_dir(project, &state),
            state,
            cache: project.cache_dir().to_path_buf(),
        }
    }

    /// Each folder at Zeus's own place, unless only the old one exists yet:
    /// that one is used until [`Self::move_to_own_folder`] has moved it, so a
    /// move that could not finish leaves Zeus working where it was.
    fn or_legacy(self, legacy: &Self) -> Self {
        let pick = |own: PathBuf, old: &Path| {
            if !present(&own) && present(old) {
                old.to_path_buf()
            } else {
                own
            }
        };
        let state = pick(self.state, &legacy.state);
        // The instance lock goes with the state, so a copy of an older Zeus
        // still running on the old folders is found, and nothing moves under it.
        let runtime = if state == legacy.state {
            legacy.runtime.clone()
        } else {
            self.runtime
        };
        Self {
            config: pick(self.config, &legacy.config),
            cache: pick(self.cache, &legacy.cache),
            state,
            runtime,
        }
    }

    /// Moves every folder still at the old `paolino` place to Zeus's own,
    /// once, and returns the folders to use with what happened, for the log.
    ///
    /// Nothing is lost or unlinked on the way. A folder is renamed whole, so
    /// the session, the archive and their SQLite side files travel together;
    /// a folder already at the new place is never merged into; and the OS
    /// keyring entries that are named after a folder (the archive keys, the
    /// proxy sign-in) are copied to the new folder's names and read back
    /// before anything moves. A folder that cannot move (a file open in
    /// another program, a locked keyring) stays where it is and is used from
    /// there; the next start tries again. Paths that settings files hold into
    /// the moved folders, such as wallpapers, are re-pointed.
    ///
    /// Call only while holding the instance guard taken at `self.runtime`,
    /// and never for demo or `--profile` runs.
    pub fn move_to_own_folder(&self) -> (Self, Vec<String>) {
        match Self::own() {
            Some(own) => self.move_into(&own, &platform_key_copy),
            None => (self.clone(), Vec::new()),
        }
    }

    fn move_into(&self, own: &Self, copy_key: &KeyCopy<'_>) -> (Self, Vec<String>) {
        let mut notes = Vec::new();
        let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut failed: Vec<PathBuf> = Vec::new();
        // On macOS the settings and the state share one folder: it moves once.
        let pairs = [
            (&self.config, &own.config),
            (&self.state, &own.state),
            (&self.cache, &own.cache),
        ];
        for (from, to) in pairs {
            if from == to || moved.iter().any(|(done, _)| done == from) || failed.contains(from) {
                continue;
            }
            let secrets = Secrets {
                archives: from == &self.state,
                proxy: from == &self.config,
            };
            match move_folder(from, to, secrets, copy_key) {
                Ok(()) => {
                    notes.push(format!("moved {} to {}", from.display(), to.display()));
                    moved.push((from.clone(), to.clone()));
                }
                Err(error) => {
                    notes.push(format!(
                        "{} stays where it is for now, and is used from there: {error}",
                        from.display()
                    ));
                    failed.push(from.clone());
                }
            }
        }
        let place = |dir: &PathBuf| {
            moved
                .iter()
                .find(|(from, _)| from == dir)
                .map_or_else(|| dir.clone(), |(_, to)| to.clone())
        };
        let state = place(&self.state);
        let dirs = Self {
            config: place(&self.config),
            runtime: if state == self.state {
                self.runtime.clone()
            } else {
                own.runtime.clone()
            },
            state,
            cache: place(&self.cache),
        };
        if !moved.is_empty() {
            for file in dirs.settings_files() {
                if let Err(error) = repoint_settings(&file, &moved) {
                    notes.push(format!(
                        "could not update the paths in {}: {error}",
                        file.display()
                    ));
                }
            }
        }
        (dirs, notes)
    }

    /// Removes what is left of the old `paolino` folders once Zeus has moved
    /// out of them: the old instance lock's folder and empty parents. Call
    /// after the old instance guard is dropped. Anything holding a file,
    /// ZapFast's own folders for one, keeps its parent.
    pub fn tidy_legacy(&self) {
        let Some(legacy) = Self::of(crate::brand::ID) else {
            return;
        };
        if legacy.state != self.state
            && legacy.runtime != self.runtime
            && legacy.runtime.parent() == legacy.state.parent()
            && legacy
                .runtime
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(".run"))
        {
            let _ = std::fs::remove_dir_all(&legacy.runtime);
        }
        for (old, used) in [
            (&legacy.config, &self.config),
            (&legacy.state, &self.state),
            (&legacy.cache, &self.cache),
        ] {
            if old == used {
                continue;
            }
            // Only the `paolino` and `zeus` levels, and only when empty.
            let mut dir = old.parent();
            while let Some(path) = dir {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                if !name.contains("paolino") && !name.eq_ignore_ascii_case(crate::brand::ID) {
                    break;
                }
                if std::fs::remove_dir(path).is_err() {
                    break;
                }
                dir = path.parent();
            }
        }
    }

    /// Settings files that may hold paths into the app's folders.
    fn settings_files(&self) -> Vec<PathBuf> {
        let mut files = vec![self.settings_file()];
        if let Ok(entries) = std::fs::read_dir(self.state.join("accounts")) {
            files.extend(
                entries
                    .flatten()
                    .map(|entry| entry.path().join("settings.json")),
            );
        }
        files.retain(|file| file.is_file());
        files
    }

    /// Copies the previous app's settings once, the first time this one
    /// starts. Its linked session and archive stay where they are: two apps
    /// cannot share one linked device, so this one links on its own.
    /// Call only after acquiring the instance guard, and never for demo runs.
    pub fn adopt_previous_names(&self) -> std::io::Result<()> {
        let Some(previous) = Self::of(crate::brand::PREVIOUS) else {
            return Ok(());
        };
        if !self.settings_file().exists() && previous.settings_file().is_file() {
            std::fs::create_dir_all(&self.config)?;
            std::fs::copy(previous.settings_file(), self.settings_file())?;
        }
        Ok(())
    }

    /// Places all data under one directory for tests and temporary runs.
    pub fn under(root: &std::path::Path) -> Self {
        Self {
            config: root.join("config"),
            state: root.join("state"),
            cache: root.join("cache"),
            runtime: root.join("run"),
        }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config.join("settings.json")
    }

    /// Ordered list of account ids and the active one.
    pub fn accounts_file(&self) -> PathBuf {
        self.config.join("accounts.json")
    }

    pub fn account(&self, id: &AccountId) -> AccountDirs {
        assert!(
            AccountId::is_safe(id.as_str()),
            "account id is not a safe folder name"
        );
        AccountDirs {
            id: id.clone(),
            state: self.state.join("accounts").join(id.as_str()),
            cache: self.cache.join("accounts").join(id.as_str()),
        }
    }

    /// Session files at the app root, used by tests that have not moved into
    /// `accounts/<id>/`.
    pub fn as_account(&self) -> AccountDirs {
        AccountDirs {
            id: AccountId::first(),
            state: self.state.clone(),
            cache: self.cache.clone(),
        }
    }

    /// Moves a single-account layout (databases at the root of the state
    /// directory) into `accounts/1/`.
    ///
    /// The archive is the only copy of the history, so nothing moves unless
    /// all of it can: a file already waiting at the destination stops the
    /// move before anything changes, and an encrypted archive moves only once
    /// its keyring key has been copied to the new folder's identity and read
    /// back. SQLite's side files move before their database, so an
    /// interrupted move is finished by the next start rather than leaving a
    /// write-ahead log behind.
    ///
    /// When the account folder already holds a linked session, the files at
    /// the root are not a setup waiting to move: nothing here writes there,
    /// so a build from before 0.19 made them after the move (#620). Both stay
    /// as they are and the account folder is the one used.
    pub fn adopt_single_account(&self) -> std::io::Result<()> {
        self.adopt_single_account_with(|from, to| {
            crate::archive::copy_archive_key(from, to)
                .map_err(|error| std::io::Error::other(format!("{error:#}")))
        })
    }

    fn adopt_single_account_with(
        &self,
        copy_key: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        // Side files first: a database is only moved after its log.
        const DATABASES: [&str; 8] = [
            "session.db-wal",
            "session.db-shm",
            "session.db-journal",
            "session.db",
            "archive.db-wal",
            "archive.db-shm",
            "archive.db-journal",
            "archive.db",
        ];
        let pending: Vec<&str> = DATABASES
            .into_iter()
            .filter(|name| self.state.join(name).exists())
            .collect();
        let dest = self.account(&AccountId::first());
        if !pending.is_empty() && dest.session_db().exists() {
            log::warn!(
                "single-account files beside a linked account folder are left alone: an older \
                 ZapFast may still be installed"
            );
            return Ok(());
        }
        if !pending.is_empty() {
            self.adopt_databases(&dest, &pending, copy_key)?;
        }
        // Caches and pictures carry no key; an interrupted move finishes here.
        adopt_directory(&self.state.join("stickers"), &dest.saved_sticker_dir())?;
        adopt_directory(&self.cache.join("media"), &dest.media_cache_dir())?;
        adopt_directory(&self.cache.join("avatars"), &dest.avatar_cache_dir())?;
        adopt_directory(&self.cache.join("stickers"), &dest.sticker_cache_dir())?;
        for extension in ["jpg", "png", "webp", "gif"] {
            move_file(
                &self.state.join(format!("wallpaper.{extension}")),
                &dest.wallpaper_file(extension),
            )?;
        }
        Ok(())
    }

    fn adopt_databases(
        &self,
        dest: &AccountDirs,
        pending: &[&str],
        copy_key: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        dest.ensure()?;
        // Refuse to mix two setups. Only an unrelated earlier file can be in
        // the way: a rename leaves nothing behind at its source.
        let mut blocked: Vec<PathBuf> = pending
            .iter()
            .map(|name| dest.state.join(name))
            .filter(|to| to.exists())
            .collect();
        if self.state.join("stickers").is_dir() && dest.saved_sticker_dir().exists() {
            blocked.push(dest.saved_sticker_dir());
        }
        if !blocked.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!(
                    "{} holds a single-account setup, but {} already exists. Nothing was moved; move one of them away and start Zeus again",
                    self.state.display(),
                    blocked[0].display()
                ),
            ));
        }
        let legacy_archive = self.state.join("archive.db");
        if legacy_archive.exists() {
            copy_key(&legacy_archive, &dest.archive_db()).map_err(|error| {
                std::io::Error::other(format!(
                    "Could not move the archive's key to the new account folder, so the archive was left where it is: {error}"
                ))
            })?;
        }
        for name in pending {
            std::fs::rename(self.state.join(name), dest.state.join(name))?;
        }
        // Make the renames durable before anything opens the databases.
        #[cfg(unix)]
        for dir in [&self.state, &dest.state] {
            std::fs::File::open(dir)?.sync_all()?;
        }
        Ok(())
    }

    /// whatsapp-rust device identity, Signal sessions, and state keys.
    /// Deleting this database unlinks the computer.
    pub fn session_db(&self) -> PathBuf {
        self.state.join("session.db")
    }

    /// Local message archive.
    pub fn archive_db(&self) -> PathBuf {
        self.state.join("archive.db")
    }

    /// Current-run log, replaced at startup.
    pub fn log_file(&self) -> PathBuf {
        self.state.join(format!("{}.log", crate::brand::ID))
    }

    /// Panic log written before process exit.
    pub fn panic_log(&self) -> PathBuf {
        self.state.join("panic.log")
    }

    /// Downloaded attachments keyed by message id.
    pub fn media_cache_dir(&self) -> PathBuf {
        self.cache.join("media")
    }

    /// Profile pictures keyed by chat.
    pub fn avatar_cache_dir(&self) -> PathBuf {
        self.cache.join("avatars")
    }

    /// Recent phone stickers keyed by file hash.
    pub fn sticker_cache_dir(&self) -> PathBuf {
        self.cache.join("stickers")
    }

    /// Saved stickers keyed by content hash. These are user data, not cache.
    pub fn saved_sticker_dir(&self) -> PathBuf {
        self.state.join("stickers")
    }

    /// ZapFast's copy of the chosen chat wallpaper image. User data, so it
    /// sits beside saved stickers rather than in the cache.
    pub fn wallpaper_file(&self, extension: &str) -> PathBuf {
        self.state.join(format!("wallpaper.{extension}"))
    }

    /// Cached profile-picture path. `full` selects the info-dialog size.
    pub fn avatar_file(&self, id: &str, full: bool) -> PathBuf {
        let stem: String = id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        self.avatar_cache_dir()
            .join(format!("{stem}{}.jpg", if full { "-full" } else { "" }))
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        for dir in [&self.config, &self.state, &self.cache] {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            // Create new directories privately, even with a permissive umask.
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(dir)?;
            restrict_directory(dir)?;
        }
        Ok(())
    }
}

/// Per-account session, archive, stickers, and caches.
#[derive(Clone, Debug)]
pub struct AccountDirs {
    pub id: AccountId,
    pub state: PathBuf,
    pub cache: PathBuf,
}

impl AccountDirs {
    pub fn ensure(&self) -> std::io::Result<()> {
        for dir in [&self.state, &self.cache] {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(dir)?;
            restrict_directory(dir)?;
        }
        Ok(())
    }

    /// whatsapp-rust device identity. Deleting this database unlinks the account.
    pub fn session_db(&self) -> PathBuf {
        self.state.join("session.db")
    }

    pub fn archive_db(&self) -> PathBuf {
        self.state.join("archive.db")
    }

    pub fn settings_file(&self) -> PathBuf {
        self.state.join("settings.json")
    }

    pub fn media_cache_dir(&self) -> PathBuf {
        self.cache.join("media")
    }

    pub fn avatar_cache_dir(&self) -> PathBuf {
        self.cache.join("avatars")
    }

    pub fn sticker_cache_dir(&self) -> PathBuf {
        self.cache.join("stickers")
    }

    pub fn saved_sticker_dir(&self) -> PathBuf {
        self.state.join("stickers")
    }

    /// ZapFast's copy of the chosen chat wallpaper image for this account.
    pub fn wallpaper_file(&self, extension: &str) -> PathBuf {
        self.state.join(format!("wallpaper.{extension}"))
    }

    pub fn avatar_file(&self, id: &str, full: bool) -> PathBuf {
        let stem: String = id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        self.avatar_cache_dir()
            .join(format!("{stem}{}.jpg", if full { "-full" } else { "" }))
    }
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.exists() && !to.try_exists()? {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(from, to)?;
    }
    Ok(())
}

#[cfg(unix)]
fn restrict_directory(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn restrict_directory(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Private directory for the instance lock and control channel. Uses
/// `$XDG_RUNTIME_DIR` where there is one. Elsewhere the directory sits
/// beside the state directory rather than inside it, because the state
/// directory must not exist before an earlier name's data is adopted.
fn runtime_dir(project: &ProjectDirs, state: &Path) -> PathBuf {
    // Flatpak gives each sandbox a private runtime directory and shares only
    // this one between instances of the app.
    #[cfg(target_os = "linux")]
    if let (Some(runtime), Some(id)) = (
        project.runtime_dir().and_then(Path::parent),
        std::env::var_os("FLATPAK_ID"),
    ) {
        return runtime.join("app").join(id);
    }
    if let Some(runtime) = project.runtime_dir() {
        return runtime.to_path_buf();
    }
    let mut name = state.file_name().unwrap_or_default().to_os_string();
    name.push(".run");
    state.with_file_name(name)
}

/// Rename whole directories so SQLite databases travel with their WAL files.
/// A failed move stops startup before empty replacement directories are made.
fn adopt_directory(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() && !to.try_exists()? {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(from, to)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("zapfast-paths-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[cfg(unix)]
    #[test]
    fn ensure_restricts_base_directories() {
        use std::os::unix::fs::PermissionsExt;

        let root = root("permissions");
        let dirs = AppDirs::under(&root);
        dirs.ensure().unwrap();
        for path in [&dirs.config, &dirs.state, &dirs.cache] {
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn ensure_repairs_existing_directory_permissions_without_changing_data() {
        use std::os::unix::fs::PermissionsExt;

        let root = root("existing-permissions");
        let dirs = AppDirs::under(&root);
        for path in [&dirs.config, &dirs.state, &dirs.cache] {
            std::fs::create_dir_all(path).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::write(path.join("fixture"), b"preserved").unwrap();
        }
        dirs.ensure().unwrap();
        for path in [&dirs.config, &dirs.state, &dirs.cache] {
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(std::fs::read(path.join("fixture")).unwrap(), b"preserved");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ensure_stops_when_an_application_directory_cannot_be_created() {
        let root = root("blocked-directory");
        let dirs = AppDirs::under(&root);
        std::fs::write(&dirs.state, b"existing file").unwrap();
        assert!(dirs.ensure().is_err());
        assert!(!dirs.cache.exists());
        assert_eq!(std::fs::read(&dirs.state).unwrap(), b"existing file");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_legacy_session_moves_into_the_first_account_folder() {
        let root = root("single-account");
        let dirs = AppDirs::under(&root);
        dirs.ensure().unwrap();
        std::fs::write(dirs.session_db(), b"session").unwrap();
        std::fs::write(dirs.archive_db(), b"SQLite format 3\0").unwrap();
        std::fs::create_dir_all(dirs.media_cache_dir()).unwrap();
        std::fs::write(dirs.media_cache_dir().join("photo.jpg"), b"photo").unwrap();
        std::fs::write(dirs.state.join("wallpaper.png"), b"wall").unwrap();
        dirs.adopt_single_account().unwrap();
        let account = dirs.account(&AccountId::first());
        assert_eq!(std::fs::read(account.session_db()).unwrap(), b"session");
        assert_eq!(
            std::fs::read(account.archive_db()).unwrap(),
            b"SQLite format 3\0"
        );
        assert_eq!(
            std::fs::read(account.media_cache_dir().join("photo.jpg")).unwrap(),
            b"photo"
        );
        assert!(!dirs.session_db().exists());
        assert!(!dirs.archive_db().exists());
        assert_eq!(
            std::fs::read(account.wallpaper_file("png")).unwrap(),
            b"wall"
        );
        assert!(!dirs.state.join("wallpaper.png").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A single-account setup with an encrypted-looking archive and its log.
    fn legacy(name: &str) -> (PathBuf, AppDirs) {
        let root = root(name);
        let dirs = AppDirs::under(&root);
        dirs.ensure().unwrap();
        std::fs::write(dirs.session_db(), b"session").unwrap();
        std::fs::write(dirs.archive_db(), b"encrypted pages").unwrap();
        std::fs::write(dirs.state.join("archive.db-wal"), b"committed").unwrap();
        (root, dirs)
    }

    #[test]
    fn an_archive_whose_key_cannot_move_stays_where_it_is() {
        let (root, dirs) = legacy("key-refused");
        let error = dirs
            .adopt_single_account_with(|_, _| Err(std::io::Error::other("keyring locked")))
            .unwrap_err();
        assert!(error.to_string().contains("keyring locked"), "{error}");
        assert_eq!(
            std::fs::read(dirs.archive_db()).unwrap(),
            b"encrypted pages"
        );
        assert_eq!(
            std::fs::read(dirs.state.join("archive.db-wal")).unwrap(),
            b"committed"
        );
        assert_eq!(std::fs::read(dirs.session_db()).unwrap(), b"session");
        let account = dirs.account(&AccountId::first());
        assert!(!account.archive_db().exists());
        assert!(!account.session_db().exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_key_is_copied_before_the_archive_moves() {
        let (root, dirs) = legacy("key-first");
        let account = dirs.account(&AccountId::first());
        let mut seen = None;
        dirs.adopt_single_account_with(|from, to| {
            // The archive is still at its old place while its key is copied.
            assert!(from.exists() && !to.exists());
            seen = Some((from.to_path_buf(), to.to_path_buf()));
            Ok(())
        })
        .unwrap();
        assert_eq!(seen, Some((dirs.archive_db(), account.archive_db())));
        assert_eq!(
            std::fs::read(account.archive_db()).unwrap(),
            b"encrypted pages"
        );
        assert_eq!(
            std::fs::read(account.state.join("archive.db-wal")).unwrap(),
            b"committed"
        );
        // A second start finds nothing left to move and asks for no key.
        dirs.adopt_single_account_with(|_, _| panic!("nothing to copy"))
            .unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_interrupted_move_finishes_with_its_log() {
        let (root, dirs) = legacy("interrupted");
        let account = dirs.account(&AccountId::first());
        account.ensure().unwrap();
        // The log went first, then the process stopped.
        std::fs::rename(
            dirs.state.join("archive.db-wal"),
            account.state.join("archive.db-wal"),
        )
        .unwrap();
        dirs.adopt_single_account_with(|_, _| Ok(())).unwrap();
        assert_eq!(
            std::fs::read(account.archive_db()).unwrap(),
            b"encrypted pages"
        );
        assert_eq!(
            std::fs::read(account.state.join("archive.db-wal")).unwrap(),
            b"committed"
        );
        assert!(!dirs.archive_db().exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_linked_account_folder_wins_and_leaves_the_older_files_alone() {
        let (root, dirs) = legacy("linked-already");
        let account = dirs.account(&AccountId::first());
        account.ensure().unwrap();
        std::fs::write(account.session_db(), b"linked").unwrap();
        std::fs::write(account.archive_db(), b"another history").unwrap();
        dirs.adopt_single_account_with(|_, _| panic!("no key is copied"))
            .unwrap();
        assert_eq!(std::fs::read(dirs.session_db()).unwrap(), b"session");
        assert_eq!(
            std::fs::read(dirs.archive_db()).unwrap(),
            b"encrypted pages"
        );
        assert_eq!(std::fs::read(account.session_db()).unwrap(), b"linked");
        assert_eq!(
            std::fs::read(account.archive_db()).unwrap(),
            b"another history"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_account_folder_in_the_way_stops_the_move_before_anything_changes() {
        let (root, dirs) = legacy("in-the-way");
        let account = dirs.account(&AccountId::first());
        account.ensure().unwrap();
        std::fs::write(account.archive_db(), b"another history").unwrap();
        let error = dirs
            .adopt_single_account_with(|_, _| panic!("no key is copied"))
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(
            std::fs::read(dirs.archive_db()).unwrap(),
            b"encrypted pages"
        );
        assert_eq!(std::fs::read(dirs.session_db()).unwrap(), b"session");
        assert_eq!(
            std::fs::read(account.archive_db()).unwrap(),
            b"another history"
        );
        assert!(!account.session_db().exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The old and new places of one app, under `root`.
    fn places(root: &Path) -> (AppDirs, AppDirs) {
        let old = AppDirs {
            config: root.join("Roaming/paolino/zeus/config"),
            state: root.join("Local/paolino/zeus/data"),
            cache: root.join("Local/paolino/zeus/cache"),
            runtime: root.join("Local/paolino/zeus/data.run"),
        };
        let own = AppDirs {
            config: root.join("Roaming/Zeus/config"),
            state: root.join("Local/Zeus/data"),
            cache: root.join("Local/Zeus/cache"),
            runtime: root.join("Local/Zeus/data.run"),
        };
        (old, own)
    }

    fn linked_setup(old: &AppDirs) {
        let account = old.account(&AccountId::first());
        account.ensure().unwrap();
        std::fs::create_dir_all(&old.config).unwrap();
        std::fs::write(account.session_db(), b"session").unwrap();
        std::fs::write(account.archive_db(), b"encrypted pages").unwrap();
        std::fs::write(account.state.join("archive.db-wal"), b"committed").unwrap();
        std::fs::create_dir_all(account.media_cache_dir().join("edited")).unwrap();
        std::fs::write(account.media_cache_dir().join("edited/a.jpg"), b"a").unwrap();
        let wallpaper = account.wallpaper_file("png");
        std::fs::write(&wallpaper, b"wall").unwrap();
        std::fs::write(
            account.settings_file(),
            serde_json::to_vec(&serde_json::json!({ "wallpaper_image": wallpaper })).unwrap(),
        )
        .unwrap();
        std::fs::write(old.settings_file(), b"{\"theme\":\"dark\"}").unwrap();
    }

    #[test]
    fn the_old_folders_are_used_until_they_move() {
        let root = root("or-legacy");
        let (old, own) = places(&root);
        linked_setup(&old);
        let picked = own.clone().or_legacy(&old);
        assert_eq!(picked.state, old.state);
        assert_eq!(picked.runtime, old.runtime);
        assert_eq!(picked.config, old.config);
        // Nothing old at all: a new install starts at its own place.
        let fresh = root.join("fresh");
        let (none, own_fresh) = places(&fresh);
        let picked = own_fresh.clone().or_legacy(&none);
        assert_eq!(picked.state, own_fresh.state);
        assert_eq!(picked.runtime, own_fresh.runtime);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_linked_setup_moves_whole_with_its_keys_copied_first() {
        let root = root("move-own");
        let (old, own) = places(&root);
        linked_setup(&old);
        let copied = std::cell::RefCell::new(Vec::new());
        let (dirs, notes) = old.move_into(&own, &|secret, from: &Path, to: &Path| {
            // The key is copied while the history is still at its old place.
            assert!(from.exists());
            assert!(to.parent().unwrap().is_dir());
            copied
                .borrow_mut()
                .push((secret, from.to_path_buf(), to.to_path_buf()));
            Ok(())
        });
        assert_eq!(dirs.state, own.state, "{notes:?}");
        assert_eq!(dirs.config, own.config);
        assert_eq!(dirs.cache, own.cache);
        assert_eq!(dirs.runtime, own.runtime);
        let account = own.account(&AccountId::first());
        assert_eq!(
            copied.into_inner(),
            vec![
                (Secret::Proxy, old.config.clone(), own.config.clone()),
                (
                    Secret::Archive,
                    old.account(&AccountId::first()).archive_db(),
                    account.archive_db()
                ),
            ]
        );
        assert_eq!(std::fs::read(account.session_db()).unwrap(), b"session");
        assert_eq!(
            std::fs::read(account.state.join("archive.db-wal")).unwrap(),
            b"committed"
        );
        assert_eq!(
            std::fs::read(account.media_cache_dir().join("edited/a.jpg")).unwrap(),
            b"a"
        );
        assert_eq!(
            std::fs::read(own.settings_file()).unwrap(),
            b"{\"theme\":\"dark\"}",
            "a file without paths is left byte for byte"
        );
        let settings: serde_json::Value =
            serde_json::from_slice(&std::fs::read(account.settings_file()).unwrap()).unwrap();
        assert_eq!(
            settings["wallpaper_image"].as_str().map(PathBuf::from),
            Some(account.wallpaper_file("png"))
        );
        assert!(!old.state.exists() && !old.cache.exists() && !old.config.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_key_that_cannot_be_copied_keeps_the_folder_where_it_is() {
        let root = root("move-refused");
        let (old, own) = places(&root);
        linked_setup(&old);
        let (dirs, notes) = old.move_into(&own, &|secret, _: &Path, _: &Path| match secret {
            Secret::Archive => Err(std::io::Error::other("keyring locked")),
            Secret::Proxy => Ok(()),
        });
        assert_eq!(dirs.state, old.state);
        assert_eq!(dirs.runtime, old.runtime);
        assert!(
            notes.iter().any(|note| note.contains("keyring locked")),
            "{notes:?}"
        );
        assert!(
            !own.state.exists(),
            "the outline made for the keys is removed"
        );
        let account = old.account(&AccountId::first());
        assert_eq!(std::fs::read(account.session_db()).unwrap(), b"session");
        // The other folders, which hold no archive key, moved.
        assert_eq!(dirs.cache, own.cache);
        assert_eq!(dirs.config, own.config);
        // The next start finds the state still at the old place, and moves it.
        let picked = own.clone().or_legacy(&old);
        assert_eq!(picked.state, old.state);
        assert_eq!(picked.cache, own.cache);
        let (dirs, _) = picked.move_into(&own, &|_, _: &Path, _: &Path| Ok(()));
        assert_eq!(dirs.state, own.state);
        assert_eq!(
            std::fs::read(own.account(&AccountId::first()).session_db()).unwrap(),
            b"session"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_already_at_the_new_place_is_never_merged_into() {
        let root = root("move-occupied");
        let (old, own) = places(&root);
        linked_setup(&old);
        std::fs::create_dir_all(&own.state).unwrap();
        std::fs::write(own.state.join("other"), b"other").unwrap();
        let (dirs, _) = old.move_into(&own, &|_, _: &Path, _: &Path| Ok(()));
        assert_eq!(dirs.state, old.state);
        assert_eq!(std::fs::read(own.state.join("other")).unwrap(), b"other");
        assert!(old.account(&AccountId::first()).session_db().exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn paths_under_a_moved_folder_are_rebased() {
        let moved = [(PathBuf::from("/old/cache"), PathBuf::from("/new/cache"))];
        assert_eq!(
            rebase(Path::new("/old/cache/accounts/1/media/a.pdf"), &moved),
            Some(PathBuf::from("/new/cache/accounts/1/media/a.pdf"))
        );
        assert_eq!(rebase(Path::new("/old/cachet/a.pdf"), &moved), None);
        assert_eq!(rebase(Path::new("/home/me/a.pdf"), &moved), None);
    }
}
