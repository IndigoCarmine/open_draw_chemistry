//! Crash reports: what the panic hook (`src/fatal.rs`) writes when the app ends on a panic,
//! and the notice the next start gives of them.
//!
//! A report is a text file of its own in the `crash-reports` folder of the app's
//! [`crate::user_dir`], kept for the user to look at or send. Its name also goes into the
//! folder's `unseen` list, which the next start takes (see [`take_unseen`]) to say that the app
//! ended unexpectedly: the OS keeps no record of it on macOS and Linux, and a window that just
//! vanishes says nothing.
//!
//! Nothing here may panic or use the translations: it runs inside the panic hook, which aborts
//! on a second panic, and the panic being reported may have come from loading the catalogs.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// The list of reports the next start has not told the user about yet.
const UNSEEN: &str = "unseen";
/// How many reports are kept; older ones go when the next start takes the notice.
const KEEP: usize = 20;

static WINDOW_SHOWN: AtomicBool = AtomicBool::new(false);

/// The window has been drawn once, and is on the screen: what ends the app from now on is told by
/// the next start, which comes as far.
pub fn note_window() {
    WINDOW_SHOWN.store(true, Ordering::Relaxed);
}

/// Whether the window has been on the screen in this start.
pub fn window_shown() -> bool {
    WINDOW_SHOWN.load(Ordering::Relaxed)
}

/// The folder crash reports go to: `crash-reports` in the app's [`crate::user_dir`].
pub fn default_dir() -> Option<PathBuf> {
    crate::user_dir().map(|d| d.join("crash-reports"))
}

/// The text of a report on the panic `info` (as the panic hook gets it: its message and
/// where it happened), with the app's version, the OS and the stack.
pub fn report(info: &dyn std::fmt::Display) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let backtrace = std::backtrace::Backtrace::force_capture();
    format!(
        "{app} {version} ended on an internal error.\n\
         Time: {time} UTC\n\
         OS: {os} ({arch})\n\
         \n\
         {info}\n\
         \n\
         Stack:\n{backtrace}\n",
        app = crate::APP_NAME,
        version = crate::APP_VERSION,
        time = utc_time(now),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
    )
}

/// Write the report `text` into the folder `dir` and note it for the next start. The report's
/// path.
pub fn record(dir: &Path, text: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let name = format!("crash-{now}-{}.log", std::process::id());
    let path = dir.join(&name);
    fs::write(&path, text)?;
    let mut unseen = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(UNSEEN))?;
    writeln!(unseen, "{name}")?;
    Ok(path)
}

/// The reports written since this was last called (by any app: the list is shared), oldest
/// first; each is returned once. Reports beyond the newest [`KEEP`] are deleted.
pub fn take_unseen(dir: &Path) -> Vec<PathBuf> {
    // Renamed before it is read, so that of two apps starting at once only one tells.
    let taken = dir.join(format!("{UNSEEN}-{}", std::process::id()));
    if fs::rename(dir.join(UNSEEN), &taken).is_err() {
        return Vec::new();
    }
    let text = fs::read_to_string(&taken).unwrap_or_default();
    let _ = fs::remove_file(&taken);
    let unseen: Vec<PathBuf> = text
        .lines()
        .map(str::trim)
        .filter(|name| !name.is_empty() && !name.contains(['/', '\\']))
        .map(|name| dir.join(name))
        .filter(|path| path.is_file())
        .collect();
    prune(dir, &unseen);
    unseen
}

/// Delete all but the newest [`KEEP`] reports, never one of `keep`.
fn prune(dir: &Path, keep: &[PathBuf]) {
    let Ok(files) = fs::read_dir(dir) else {
        return;
    };
    let mut reports: Vec<(std::time::SystemTime, PathBuf)> = files
        .flatten()
        .filter(|f| {
            f.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("crash-") && n.ends_with(".log"))
        })
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
        .collect();
    reports.sort_by_key(|r| std::cmp::Reverse(r.0));
    reports.retain(|(_, path)| !keep.contains(path));
    for (_, path) in reports.into_iter().skip(KEEP.saturating_sub(keep.len())) {
        let _ = fs::remove_file(path);
    }
}

/// `secs` since the Unix epoch as `YYYY-MM-DD hh:mm:ss` (UTC), without a date library.
fn utc_time(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    // Howard Hinnant's days-to-civil algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "odc-crash-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_report_is_noticed_once_by_the_next_start() {
        let dir = temp_dir("notice");
        assert!(take_unseen(&dir).is_empty());
        let text = report(&"panicked at src/app.rs:1:1:\nboom");
        assert!(text.contains("boom") && text.contains(crate::APP_VERSION));
        let path = record(&dir, &text).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        assert_eq!(take_unseen(&dir), vec![path.clone()]);
        // Told once; the report itself stays.
        assert!(take_unseen(&dir).is_empty());
        assert!(path.is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_reports_are_pruned() {
        let dir = temp_dir("prune");
        fs::create_dir_all(&dir).unwrap();
        for i in 0..KEEP + 5 {
            fs::write(dir.join(format!("crash-{i}-1.log")), "x").unwrap();
        }
        record(&dir, "latest").unwrap();
        assert_eq!(take_unseen(&dir).len(), 1);
        let left = fs::read_dir(&dir).unwrap().count();
        assert_eq!(left, KEEP);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn times_are_written_as_utc_dates() {
        assert_eq!(utc_time(0), "1970-01-01 00:00:00");
        assert_eq!(utc_time(951_782_400), "2000-02-29 00:00:00");
        assert_eq!(utc_time(1_781_740_799), "2026-06-17 23:59:59");
    }
}
