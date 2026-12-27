//! A small bounded log file. Device serial numbers and colours are never logged.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LogLevel {
    Off,
    #[default]
    Normal,
    Detailed,
}

const MAX_BYTES: u64 = 1024 * 1024;

pub struct Logger {
    path: PathBuf,
    level: AtomicU8,
    file: Mutex<Option<(File, u64)>>,
}

impl Logger {
    pub fn new(path: &Path, level: LogLevel) -> Self {
        Logger { path: path.into(), level: AtomicU8::new(level as u8), file: Mutex::new(None) }
    }

    pub fn set_level(&self, level: LogLevel) {
        self.level.store(level as u8, Ordering::Relaxed);
    }

    pub fn info(&self, message: impl std::fmt::Display) {
        self.write(LogLevel::Normal, "info", &message);
    }

    pub fn warn(&self, message: impl std::fmt::Display) {
        self.write(LogLevel::Normal, "warn", &message);
    }

    pub fn detail(&self, message: impl std::fmt::Display) {
        self.write(LogLevel::Detailed, "detail", &message);
    }

    fn write(&self, level: LogLevel, tag: &str, message: &dyn std::fmt::Display) {
        if self.level.load(Ordering::Relaxed) < level as u8 {
            return;
        }
        let mut slot = self.file.lock().unwrap_or_else(|e| e.into_inner());
        // The previous file is kept once, so the logs never exceed twice the limit.
        if slot.as_ref().is_some_and(|(_, size)| *size > MAX_BYTES) {
            *slot = None;
            let _ = std::fs::rename(&self.path, self.path.with_extension("old.log"));
        }
        if slot.is_none() {
            if let Some(dir) = self.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let Ok(file) = File::options().create(true).append(true).open(&self.path) else {
                return;
            };
            let size = file.metadata().map_or(0, |m| m.len());
            *slot = Some((file, size));
        }
        if let Some((file, size)) = slot.as_mut() {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let line = format!("{} {tag:6} {message}\n", timestamp(now));
            if file.write_all(line.as_bytes()).is_ok() {
                *size += line.len() as u64;
            }
        }
    }
}

/// `2026-01-31T12:34:56Z`.
fn timestamp(secs: u64) -> String {
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Days to civil date, after Howard Hinnant's public-domain algorithm.
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn timestamps_are_civil_dates() {
        assert_eq!(super::timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(super::timestamp(951_827_696), "2000-02-29T12:34:56Z");
    }
}
