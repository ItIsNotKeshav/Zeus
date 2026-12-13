//! The engine's log: logcat for developers, and a small rotating file the
//! app can export when something goes wrong.
//!
//! Lines never carry message text, and every run of five or more digits is
//! masked, so phone numbers and ids stay out of an exported log.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use log::{Level, LevelFilter, Log, Metadata, Record};

/// A log file grows to this, then becomes `core.log.1`.
const MAX_BYTES: u64 = 1024 * 1024;
/// Longest line kept; protocol dumps are cut here.
const MAX_LINE: usize = 400;

static LOGGER: OnceLock<CoreLogger> = OnceLock::new();
static VERBOSE: AtomicBool = AtomicBool::new(false);

struct CoreLogger {
    path: PathBuf,
    file: Mutex<Option<File>>,
    #[cfg(target_os = "android")]
    logcat: android_logger::AndroidLogger,
}

/// Starts logging into `dir/core.log`. Only the first call counts.
pub fn init(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let path = dir.join("core.log");
    let logger = LOGGER.get_or_init(|| CoreLogger {
        file: Mutex::new(open(&path)),
        path,
        #[cfg(target_os = "android")]
        logcat: android_logger::AndroidLogger::new(
            android_logger::Config::default()
                .with_max_level(LevelFilter::Debug)
                .with_tag("ZeusCore"),
        ),
    });
    if log::set_logger(logger).is_ok() {
        log::set_max_level(LevelFilter::Debug);
    }
    log::info!(
        "engine {} starting, verbose={}",
        env!("CARGO_PKG_VERSION"),
        VERBOSE.load(Ordering::Relaxed)
    );
}

/// Detailed logging also keeps the library's info and our debug lines.
pub fn set_verbose(on: bool) {
    VERBOSE.store(on, Ordering::Relaxed);
    log::info!("detailed logging {}", if on { "on" } else { "off" });
}

fn open(path: &Path) -> Option<File> {
    OpenOptions::new().create(true).append(true).open(path).ok()
}

fn ours(target: &str) -> bool {
    target.starts_with("zeus_core")
}

impl Log for CoreLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        let verbose = VERBOSE.load(Ordering::Relaxed);
        let floor = match (ours(metadata.target()), verbose) {
            (true, true) => Level::Debug,
            (true, false) => Level::Info,
            (false, true) => Level::Info,
            (false, false) => Level::Warn,
        };
        metadata.level() <= floor
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = redact(&record.args().to_string());
        #[cfg(target_os = "android")]
        self.logcat.log(
            &Record::builder()
                .args(format_args!("{line}"))
                .level(record.level())
                .target(record.target())
                .build(),
        );
        let stamp = stamp();
        let text = format!(
            "{stamp} {:<5} {}: {line}\n",
            record.level(),
            record.target()
        );
        let mut file = self
            .file
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .is_some_and(|meta| meta.len() > MAX_BYTES)
        {
            *file = None;
            let _ = std::fs::rename(&self.path, self.path.with_extension("log.1"));
            *file = open(&self.path);
        }
        if let Some(file) = file.as_mut() {
            let _ = file.write_all(text.as_bytes());
        }
    }

    fn flush(&self) {
        if let Some(file) = self.file.lock().ok().as_mut().and_then(|f| f.as_mut()) {
            let _ = file.flush();
        }
    }
}

/// Masks long digit runs (phone numbers, ids) and cuts long lines.
pub fn redact(line: &str) -> String {
    let mut out = String::with_capacity(line.len().min(MAX_LINE + 8));
    let mut digits = String::new();
    let flush = |digits: &mut String, out: &mut String| {
        if digits.len() >= 5 {
            out.push_str("<n>");
        } else {
            out.push_str(digits);
        }
        digits.clear();
    };
    for ch in line.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
            continue;
        }
        flush(&mut digits, &mut out);
        if ch == '\n' || ch == '\r' {
            out.push(' ');
        } else {
            out.push(ch);
        }
        if out.len() >= MAX_LINE {
            out.push('…');
            return out;
        }
    }
    flush(&mut digits, &mut out);
    out
}

/// UTC time of day with milliseconds; the export notes the date.
fn stamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (year, month, day) = civil(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        (rem / 60) % 60,
        rem % 60,
        now.subsec_millis()
    )
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_numbers_are_masked() {
        assert_eq!(
            redact("sent to 919876543210@s.whatsapp.net in 42 ms"),
            "sent to <n>@s.whatsapp.net in 42 ms"
        );
    }

    #[test]
    fn dates_are_right() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_435), (2025, 12, 13));
    }
}
