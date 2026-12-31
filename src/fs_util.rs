//! What reading and writing files takes, whatever is in them: writing one whole or not at all,
//! and keeping a parser's panic from ending the app.

use std::path::Path;

thread_local! {
    /// How many [`caught`] calls this thread is inside.
    static GUARDS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Run `read`, the reading of a file or of the clipboard, `None` when it panicked.
///
/// What is read comes from outside (a file opened or dropped, data pasted from any program),
/// and the parsers it goes through, the structure library's CDX and CDXML readers among them,
/// may panic on input nobody foresaw. Without this one bad file would end the app and lose
/// every open document's unsaved work; with it, it is an ordinary "could not read". The panic
/// hook still runs (its message reaches stderr), but sees [`panic_is_caught`] and does not
/// report the app as ending.
///
/// `read` should only read: something it had half changed when it panicked stays half
/// changed.
pub fn caught<T>(read: impl FnOnce() -> T) -> Option<T> {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            GUARDS.with(|g| g.set(g.get().saturating_sub(1)));
        }
    }
    GUARDS.with(|g| g.set(g.get() + 1));
    let _guard = Guard;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).ok()
}

/// Whether a panic on this thread now would be caught by [`caught`], for the panic hook:
/// such a panic is a file that could not be read, not the app ending.
pub fn panic_is_caught() -> bool {
    GUARDS.with(|g| g.get() > 0)
}

/// The name every temporary file [`write_atomically`] makes starts with, so one left behind by
/// a crash is recognisable as the app's.
pub const TEMP_PREFIX: &str = ".odc-save-";

/// Write `bytes` to `path` through a temporary file beside it, renamed over `path` once it is
/// complete: a save that fails part way (a full disk, a lost network share, the app closed
/// mid-write) leaves the file that was there whole, where writing it in place would leave it
/// cut short. Every document and setting the user keeps is written this way.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;

    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let mut temp = tempfile::Builder::new()
        .prefix(TEMP_PREFIX)
        .tempfile_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    // The temporary file is private to the user; the saved file keeps the permissions the
    // one it replaces had, and a new one gets the usual ones.
    match std::fs::metadata(path) {
        Ok(meta) => std::fs::set_permissions(temp.path(), meta.permissions())?,
        #[cfg(unix)]
        Err(_) => {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(temp.path(), std::fs::Permissions::from_mode(0o644))?;
        }
        #[cfg(not(unix))]
        Err(_) => {}
    }
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}
