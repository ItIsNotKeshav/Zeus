//! Files carried out of the window go on to the system's own drag and drop,
//! so a photo or a document can be dropped in Explorer, on the desktop, or in
//! another app.
//!
//! egui and winit can take files dropped on the window but cannot start a
//! drag of their own, so the interface asks for one ([`request`]) when a
//! carried message with downloaded files leaves the window, and the shell
//! starts it on the next frame with the window at hand ([`perform`]). Only
//! Windows does so far, through the shell's own data object for the files
//! (which also draws their thumbnails under the pointer); elsewhere
//! [`supported`] is false and a carried message stays in the window.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

static PENDING: Mutex<Option<Vec<PathBuf>>> = Mutex::new(None);

/// Whether files can be dragged out of the window here.
pub fn supported() -> bool {
    cfg!(windows)
}

/// Asks for the files to be handed to the system's drag and drop.
pub fn request(files: Vec<PathBuf>) {
    *PENDING.lock().unwrap_or_else(|p| p.into_inner()) = Some(files);
}

/// Starts the drag asked for, if any. On Windows this returns once the
/// files are dropped or the drag is abandoned.
pub fn perform(frame: &eframe::Frame) {
    let Some(files) = PENDING.lock().unwrap_or_else(|p| p.into_inner()).take() else {
        return;
    };
    let files: Vec<PathBuf> = files.into_iter().filter(|file| file.is_file()).collect();
    if files.is_empty() {
        return;
    }
    platform::start(frame, &files);
}

/// Copies a downloaded file onto the system clipboard as a file reference, so
/// it can be pasted into a file manager or another app.
pub fn copy_file(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err("the file is no longer on disk".to_owned());
    }
    platform::copy_file(path)
}

/// `path` without the verbatim prefix `canonicalize` adds on Windows:
/// `\\?\C:\x` becomes `C:\x` and `\\?\UNC\server\share` becomes
/// `\\server\share`. The shell's path parser, unlike the file system, does
/// not take the verbatim form. Other paths come back as they are.
#[cfg_attr(not(windows), allow(dead_code))]
fn shell_path(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match text.strip_prefix(r"\\?\") {
        // Only a drive path: other verbatim forms (volume GUIDs) have no
        // plain spelling, so they are left for the shell to refuse.
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

#[cfg(windows)]
mod platform {
    use std::path::PathBuf;

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::Com::IDataObject;
    use windows::Win32::System::Ole::{
        DROPEFFECT_COPY, IDropSource, OleFlushClipboard, OleSetClipboard,
    };
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        BHID_DataObject, ILCreateFromPathW, ILFree, IShellItemArray,
        SHCreateShellItemArrayFromIDLists, SHDoDragDrop,
    };
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_LBUTTONUP};
    use windows::core::HSTRING;

    pub fn start(frame: &eframe::Frame, files: &[PathBuf]) {
        let Ok(handle) = frame.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        // SAFETY: shell calls on the window's own thread, which winit set up
        // for OLE to take files dropped on the window; each id list is freed
        // once the array holding copies of them is made.
        unsafe {
            let lists: Vec<*mut ITEMIDLIST> = files
                .iter()
                .map(|file| ILCreateFromPathW(&HSTRING::from(file.as_path())))
                .filter(|list| !list.is_null())
                .collect();
            let constant: Vec<*const ITEMIDLIST> =
                lists.iter().map(|list| list.cast_const()).collect();
            let data =
                SHCreateShellItemArrayFromIDLists(&constant).and_then(|items: IShellItemArray| {
                    items.BindToHandler::<_, IDataObject>(None, &BHID_DataObject)
                });
            for list in lists {
                ILFree(Some(list.cast_const()));
            }
            match data {
                // Without a drop source of ours, the shell supplies its own.
                Ok(data) => {
                    if let Err(error) =
                        SHDoDragDrop(Some(hwnd), &data, None::<&IDropSource>, DROPEFFECT_COPY)
                    {
                        log::warn!("the drag out of the window failed: {error}");
                    }
                }
                Err(error) => log::warn!("could not offer the files to drag: {error}"),
            }
            // The drag's own loop took the button's release. Give it back,
            // so winit lets go of the pointer and egui ends its drag.
            let _ = PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), LPARAM(0));
        }
    }

    pub fn copy_file(path: &std::path::Path) -> Result<(), String> {
        // `canonicalize` gives a verbatim `\\?\` path on Windows, which the
        // shell cannot parse: `ILCreateFromPathW` returned null for every
        // document, so Copy file always failed (issue #161). The shell wants
        // the plain absolute form, as Explorer itself shows it.
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let canonical = super::shell_path(&canonical);
        // SAFETY: shell and OLE calls run on the window's STA thread; the id
        // list is freed once the shell item array has copied it.
        unsafe {
            let list = ILCreateFromPathW(&HSTRING::from(canonical.as_path()));
            if list.is_null() {
                return Err("could not resolve the file path".to_owned());
            }
            let constant = [list.cast_const()];
            let data =
                SHCreateShellItemArrayFromIDLists(&constant).and_then(|items: IShellItemArray| {
                    items.BindToHandler::<_, IDataObject>(None, &BHID_DataObject)
                });
            ILFree(Some(list.cast_const()));
            let data = data.map_err(|error| error.to_string())?;
            OleSetClipboard(&data).map_err(|error| error.to_string())?;
            let _ = OleFlushClipboard();
            Ok(())
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::path::Path;
    use std::process::{Command, Stdio};

    pub fn start(_frame: &eframe::Frame, _files: &[std::path::PathBuf]) {}

    pub fn copy_file(path: &Path) -> Result<(), String> {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let status = Command::new("osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "set the clipboard to (POSIX file (item 1 of argv))",
                "-e",
                "end run",
                "--",
            ])
            .arg(&canonical)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| error.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("osascript exited with {status}"))
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use std::io::Write;
    use std::path::Path;
    use std::process::{Command, Stdio};

    pub fn start(_frame: &eframe::Frame, _files: &[std::path::PathBuf]) {}

    fn file_uri(path: &Path) -> String {
        use std::fmt::Write as _;
        let mut uri = String::from("file://");
        for &byte in path.as_os_str().as_encoded_bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                    uri.push(char::from(byte));
                }
                _ => {
                    let _ = write!(uri, "%{byte:02X}");
                }
            }
        }
        uri
    }

    fn pipe_clipboard(program: &str, args: &[&str], payload: &[u8]) -> Result<(), String> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("{program}: {error}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(payload)
                .map_err(|error| format!("{program}: {error}"))?;
        }
        let status = child
            .wait()
            .map_err(|error| format!("{program}: {error}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("{program} exited with {status}"))
        }
    }

    pub fn copy_file(path: &Path) -> Result<(), String> {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let payload = format!("{}\r\n", file_uri(&canonical));
        let bytes = payload.as_bytes();
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        if wayland && pipe_clipboard("wl-copy", &["--type", "text/uri-list"], bytes).is_ok() {
            return Ok(());
        }
        pipe_clipboard(
            "xclip",
            &["-selection", "clipboard", "-t", "text/uri-list"],
            bytes,
        )
        .or_else(|xclip_err| {
            if !wayland {
                pipe_clipboard("wl-copy", &["--type", "text/uri-list"], bytes)
                    .map_err(|_| xclip_err)
            } else {
                Err(xclip_err)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    #[test]
    fn the_shell_gets_plain_paths_not_verbatim_ones() {
        for (given, shown) in [
            (
                r"\\?\C:\Users\Ada\media\Notes.pdf",
                r"C:\Users\Ada\media\Notes.pdf",
            ),
            (
                r"\\?\UNC\server\share\Notes.pdf",
                r"\\server\share\Notes.pdf",
            ),
            (r"C:\Users\Ada\Notes.pdf", r"C:\Users\Ada\Notes.pdf"),
            (r"\\?\Volume{0b1c}\Notes.pdf", r"\\?\Volume{0b1c}\Notes.pdf"),
            ("/home/ada/Notes.pdf", "/home/ada/Notes.pdf"),
        ] {
            assert_eq!(super::shell_path(Path::new(given)), PathBuf::from(shown));
        }
    }
}
