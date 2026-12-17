//! The recovery folder on disk: one folder per running app (a session), each holding the
//! autosaved copies of that app's documents.
//!
//! ```text
//! recovery/
//!   session-<pid>-<start time>/
//!     session.lock      held (locked) by the app while it runs
//!     3.odchem          document 3's copy, a package as Save writes it
//!     3.json            what it is a copy of (see [`Meta`])
//!   unreadable/         copies that could not be restored, kept for whoever wants them
//! ```
//!
//! Several apps may run at once (two windows, the OLE server's process for an embedded
//! object). Each keeps to its own session, and a session belongs to a running app for as long
//! as its lock file is locked: the OS releases the lock when the process ends, however it
//! ends, so a lock that can be taken is one whose app is gone. Only then are its copies
//! offered, by the one app that took the lock, which moves them into its own session; a
//! running app's copies are never offered nor touched.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::io::Format;
use crate::io::package::write_atomically;

/// The lock file a running app holds in its session folder.
const LOCK: &str = "session.lock";
/// The start of a session folder's name.
const SESSION_PREFIX: &str = "session-";
/// Where copies that could not be restored go.
const UNREADABLE: &str = "unreadable";

/// What a copy is a copy of: enough to restore it as the document it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    /// The document's title as its tab showed it.
    pub title: String,
    /// The file the document was opened from or last saved to; `None` for one never saved.
    pub path: Option<PathBuf>,
    /// The format [`Meta::path`] is written in.
    pub format: Format,
    /// [`Meta::path`] is the 3D structure file the document was read from, which saving never
    /// writes.
    #[serde(default)]
    pub imported_3d: bool,
    /// When the copy was written, in seconds since the Unix epoch.
    pub saved_at: u64,
    /// The version of the app that wrote it.
    pub app_version: String,
}

/// A copy in the recovery folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Its number in the session that holds it.
    pub id: u64,
    pub meta: Meta,
    /// The copy itself, a package (`.odchem`).
    pub package: PathBuf,
}

/// This app's session folder, locked for as long as it lives.
#[derive(Debug)]
pub struct Session {
    root: PathBuf,
    dir: PathBuf,
    /// The locked lock file; dropping it (or the process ending) releases the session.
    lock: Mutex<Option<File>>,
    next_id: AtomicU64,
}

impl Session {
    /// Start a session of this process in the recovery folder `root`.
    pub fn start(root: &Path) -> io::Result<Session> {
        fs::create_dir_all(root)?;
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = root.join(format!("{SESSION_PREFIX}{}-{started}", std::process::id()));
        fs::create_dir(&dir)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(LOCK))?;
        lock.try_lock().map_err(io::Error::from)?;
        Ok(Session {
            root: root.to_owned(),
            dir,
            lock: Mutex::new(Some(lock)),
            next_id: AtomicU64::new(1),
        })
    }

    /// The session's folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// A number for a new copy, unused in this session.
    pub fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn package_path(&self, id: u64) -> PathBuf {
        self.dir.join(format!("{id}.odchem"))
    }

    fn meta_path(&self, id: u64) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// Write copy `id`: the package, then what it is (each whole or not at all, see
    /// [`write_atomically`]). A copy is listed by its [`Meta`], so one is never listed without
    /// its package.
    pub fn write(&self, id: u64, meta: &Meta, package: &[u8]) -> io::Result<()> {
        write_atomically(&self.package_path(id), package)?;
        let json = serde_json::to_vec_pretty(meta).expect("a meta always serialises");
        write_atomically(&self.meta_path(id), &json)
    }

    /// Remove copy `id`, if there is one: what it is first, so a removal cut short leaves
    /// nothing listed.
    pub fn remove(&self, id: u64) {
        for path in [self.meta_path(id), self.package_path(id)] {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => eprintln!("warn: cannot remove {}: {e}", path.display()),
            }
        }
    }

    /// The copies in this session, newest first.
    pub fn entries(&self) -> Vec<Entry> {
        entries_in(&self.dir)
    }

    /// Take over every session whose app is no longer running: its copies move into this
    /// session (under new numbers) and are returned, newest first, to be offered; its folder
    /// goes. A session another running app holds is left alone, and so is one this app could
    /// not lock for any other reason.
    pub fn adopt_orphans(&self) -> Vec<Entry> {
        let Ok(dirs) = fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut adopted = Vec::new();
        for dir in dirs.flatten().map(|e| e.path()) {
            let is_session = dir.is_dir()
                && dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(SESSION_PREFIX));
            if !is_session || dir == self.dir {
                continue;
            }
            // A folder without its lock file is a session still being made (or not one at
            // all): leave it.
            let Ok(lock) = OpenOptions::new().write(true).open(dir.join(LOCK)) else {
                continue;
            };
            if lock.try_lock().is_err() {
                continue;
            }
            let mut all_moved = true;
            for entry in entries_in(&dir) {
                let id = self.next_id();
                let meta_from = dir.join(format!("{}.json", entry.id));
                let moved = fs::rename(&entry.package, self.package_path(id))
                    .and_then(|()| fs::rename(&meta_from, self.meta_path(id)));
                match moved {
                    Ok(()) => adopted.push(Entry {
                        id,
                        package: self.package_path(id),
                        meta: entry.meta,
                    }),
                    Err(e) => {
                        eprintln!("warn: cannot take over {}: {e}", entry.package.display());
                        all_moved = false;
                    }
                }
            }
            drop(lock);
            // What is left is what a write cut short left behind (a temporary file, a
            // package whose meta was never written): nothing to offer.
            if all_moved && let Err(e) = fs::remove_dir_all(&dir) {
                eprintln!("warn: cannot remove {}: {e}", dir.display());
            }
        }
        sort_newest_first(&mut adopted);
        adopted
    }

    /// Move copy `id`, which could not be restored, out of the way into the recovery
    /// folder's `unreadable` folder, where it is never offered again; the path it is kept at.
    pub fn set_aside(&self, id: u64) -> io::Result<PathBuf> {
        let aside = self.root.join(UNREADABLE);
        fs::create_dir_all(&aside)?;
        let session = self
            .dir
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let to = aside.join(format!("{session}-{id}.odchem"));
        fs::rename(self.package_path(id), &to)?;
        self.remove(id);
        Ok(to)
    }

    /// End the session as the app quits: its folder goes when it holds no copies. When it
    /// still holds some (work that was neither saved nor discarded), it stays, unlocked, and
    /// the next start offers them.
    pub fn close(&self) {
        if let Ok(mut lock) = self.lock.lock() {
            drop(lock.take());
        }
        if self.entries().is_empty()
            && let Err(e) = fs::remove_dir_all(&self.dir)
        {
            eprintln!("warn: cannot remove {}: {e}", self.dir.display());
        }
    }
}

/// The copies in the session folder `dir`, newest first. A meta that cannot be read, or whose
/// package is missing, is not a copy.
pub(super) fn entries_in(dir: &Path) -> Vec<Entry> {
    let Ok(files) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<Entry> = files
        .flatten()
        .filter_map(|file| {
            let path = file.path();
            if path.extension()? != "json" {
                return None;
            }
            let id: u64 = path.file_stem()?.to_str()?.parse().ok()?;
            let meta: Meta = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
            let package = dir.join(format!("{id}.odchem"));
            package.is_file().then_some(Entry { id, meta, package })
        })
        .collect();
    sort_newest_first(&mut entries);
    entries
}

fn sort_newest_first(entries: &mut [Entry]) {
    entries.sort_by(|a, b| b.meta.saved_at.cmp(&a.meta.saved_at).then(a.id.cmp(&b.id)));
}
