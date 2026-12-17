//! Lightweight, dependency-free application logger.
//!
//! Writes timestamped, human-readable lines to a rolling log file under the
//! app data directory (`<data>/logs/EEAAO-YYYYMMDD.log`) and keeps a small
//! in-memory ring buffer so the UI (Diagnostics tab) can show recent activity
//! without re-reading the file.
//!
//! The logger is intentionally bullet-proof: it never panics and never blocks
//! callers for long (a single short file append behind a mutex). It is safe to
//! call from the Windows hook thread, LAN threads and tokio workers.

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const LEVEL_INFO: &str = "INFO";
pub const LEVEL_WARN: &str = "WARN";
pub const LEVEL_ERROR: &str = "ERROR";

const RING_CAPACITY: usize = 512;

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub seq: u64,
    pub wall: String,
    pub level: &'static str,
    pub category: String,
    pub message: String,
}

impl LogEntry {
    /// Renders the entry as a single log line.
    pub fn line(&self) -> String {
        format!(
            "[{}] {:<5} {:<14} {}",
            self.wall, self.level, self.category, self.message
        )
    }
}

struct Logger {
    file: Option<File>,
    path: Option<PathBuf>,
    ring: VecDeque<LogEntry>,
    seq: u64,
}

static LOGGER: OnceLock<Mutex<Logger>> = OnceLock::new();

fn logger() -> &'static Mutex<Logger> {
    LOGGER.get_or_init(|| {
        Mutex::new(Logger {
            file: None,
            path: None,
            ring: VecDeque::with_capacity(RING_CAPACITY),
            seq: 0,
        })
    })
}

fn lock() -> std::sync::MutexGuard<'static, Logger> {
    // Recover from a poisoned mutex instead of panicking: logging must never
    // take the application down.
    match logger().lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Default directory used for log files.
pub fn default_log_dir() -> PathBuf {
    crate::config::default_data_dir().join("logs")
}

/// Returns the path of the currently active log file, if logging to disk.
pub fn current_path() -> Option<PathBuf> {
    lock().path.clone()
}

/// Initializes (or re-initializes) the logger, creating `dir` if needed.
/// Returns the log file path on success (also on failure, so callers can show
/// it), or the intended path if the file could not be opened.
pub fn init(dir: PathBuf) -> PathBuf {
    let _ = fs::create_dir_all(&dir);
    let path = dir.join(file_name_for_today());

    // Rotate/blow away an oversized file so logs cannot grow without bound.
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 8 * 1024 * 1024 {
            let _ = fs::remove_file(&path);
        }
    }

    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok();

    let mut g = lock();
    g.file = file;
    g.path = Some(path.clone());
    drop(g);
    path
}

/// Initializes the logger at the default location.
pub fn init_default() -> PathBuf {
    init(default_log_dir())
}

/// Core append function. `level` should be one of the `LEVEL_*` constants.
pub fn log(level: &'static str, category: &str, message: impl Into<String>) {
    let wall = wall_clock_string();
    let mut g = lock();
    g.seq += 1;
    let entry = LogEntry {
        seq: g.seq,
        wall,
        level,
        category: category.to_string(),
        message: message.into(),
    };

    if let Some(file) = g.file.as_mut() {
        let _ = writeln!(file, "{}", entry.line());
        let _ = file.flush();
    }

    if g.ring.len() >= RING_CAPACITY {
        g.ring.pop_front();
    }
    g.ring.push_back(entry);
}

pub fn info(category: &str, message: impl Into<String>) {
    log(LEVEL_INFO, category, message);
}

pub fn warn(category: &str, message: impl Into<String>) {
    log(LEVEL_WARN, category, message);
}

pub fn error(category: &str, message: impl Into<String>) {
    log(LEVEL_ERROR, category, message);
}

/// Returns the most recent `max` entries, oldest first.
pub fn recent(max: usize) -> Vec<LogEntry> {
    let g = lock();
    let take = max.min(g.ring.len());
    g.ring.iter().skip(g.ring.len() - take).cloned().collect()
}

/// Total number of entries recorded this session.
pub fn entry_count() -> u64 {
    lock().seq
}

fn file_name_for_today() -> String {
    let secs = unix_secs();
    let (y, m, d) = civil_from_unix_days(secs.div_euclid(86_400));
    format!("EEAAO-{:04}{:02}{:02}.log", y, m, d)
}

fn unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn wall_clock_string() -> String {
    let secs = unix_secs();
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_unix_days(days);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", y, m, d, hh, mm, ss)
}

/// Converts days since the Unix epoch to a civil (year, month, day).
/// Algorithm: Howard Hinnant's `civil_from_days` (public domain).
fn civil_from_unix_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_date_matches_known_epochs() {
        assert_eq!(civil_from_unix_days(0), (1970, 1, 1));
        assert_eq!(civil_from_unix_days(19_000), (2022, 1, 8));
    }
}