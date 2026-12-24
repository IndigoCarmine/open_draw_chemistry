//! Autosave and crash recovery: unsaved work outlives the app ending unexpectedly.
//!
//! While the app runs, every document with unsaved changes is copied every [`INTERVAL`] into
//! this app's session in the recovery folder (see [`store`]), as the package (`.odchem`) Save
//! would write, with what it is a copy of ([`Meta`]). Unsaved changes include the work a
//! CDX/CDXML file cannot hold (its 3D model, assembly and results: see
//! [`Document::unheld_work`]), which the package copy keeps. A document's copy goes as soon as
//! it is saved, closed (also with "Don't save") or has no unsaved changes left, and the session's
//! folder when the app quits normally. What is still there when the app starts again was left
//! by an app that ended without quitting, and is offered back: each copy opens as the
//! unsaved changes of the file it belonged to (see [`crate::document::Document::recovered`]),
//! and stays in the recovery folder until it is saved or discarded, so a second crash loses
//! nothing either.
//!
//! The panic hook also writes a crash report (see [`crash`]), which the next start mentions.
//!
//! Only the app's normal start autosaves: an embedded object being edited for Word or
//! PowerPoint (the OLE server) is written back into its document instead.

pub mod crash;
mod store;

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chembuider_rs::{Config, Molecule};

pub use store::{Entry, Meta, Session};

use crate::assembly::Design;
use crate::conformer::SavedConformers;
use crate::document::Document;
use crate::io::{self, package};
use crate::scan::SavedScan;
use crate::three_d::Saved3d;

/// How often unsaved documents are copied: at most this much work is lost to a crash.
pub const INTERVAL: Duration = Duration::from_secs(60);

/// The recovery folder: `recovery` in the app's [`crate::user_dir`].
pub fn default_dir() -> Option<PathBuf> {
    crate::user_dir().map(|d| d.join("recovery"))
}

/// A document's place in the recovery folder.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Mark {
    /// The number of its copy in this app's session, once it has had one.
    pub id: Option<u64>,
    /// It was restored from the recovery folder and has not been saved since: it has unsaved
    /// changes whatever it holds (see [`Document::is_dirty`]).
    pub restored: bool,
}

/// What a document's copy holds, owned, so that the writer thread can encode it: encoding a
/// package (its drawing as CDXML, a scan's results as JSON, the ZIP's compression) can take
/// long enough on a large document to be felt as a hitch every minute, while taking this is
/// only copying memory.
struct Snapshot {
    molecule: Molecule,
    original: Option<Vec<u8>>,
    assembly: Design,
    view: Option<package::View>,
    model3d: Option<Saved3d>,
    conformers: Option<SavedConformers>,
    dimers: Option<crate::dimer::SavedDimers>,
    scan: Option<SavedScan>,
    /// Shared with the document rather than copied: they are never changed.
    unknown_parts: std::sync::Arc<[package::UnknownPart]>,
}

impl Snapshot {
    /// What saving `doc` as a package would write now (see [`Document::to_package`]).
    fn of(doc: &Document) -> Self {
        let (saving, _) = doc.to_package();
        Self {
            molecule: saving.molecule.clone(),
            original: saving.original.map(<[u8]>::to_vec),
            assembly: saving.assembly.cloned().unwrap_or_default(),
            view: saving.view,
            model3d: saving.model3d,
            conformers: saving.conformers,
            dimers: saving.dimers,
            scan: saving.scan,
            unknown_parts: doc.unknown_parts(),
        }
    }

    fn encode(self) -> Result<Vec<u8>, io::Error> {
        package::encode(&package::Saving {
            molecule: &self.molecule,
            original: self.original.as_deref(),
            assembly: Some(&self.assembly),
            view: self.view,
            model3d: self.model3d,
            conformers: self.conformers,
            dimers: self.dimers,
            scan: self.scan,
            unknown_parts: &self.unknown_parts,
        })
    }
}

/// Work for the writer thread, in the order it is to be done.
enum Job {
    Write {
        id: u64,
        meta: Meta,
        snapshot: Box<Snapshot>,
    },
    Remove(u64),
    /// Answer once everything sent before is done.
    Flush(Sender<()>),
}

/// This app's autosave: its session in the recovery folder, the thread that writes to it, and
/// the copies found at start that are waiting for the user's answer.
pub struct Autosave {
    session: Arc<Session>,
    jobs: Option<Sender<Job>>,
    writer: Option<JoinHandle<()>>,
    /// When the documents are next copied.
    due: Instant,
    /// The copies sent for this app's documents and not removed since.
    written: HashSet<u64>,
    /// Copies left by apps that ended without quitting, taken over at start (see
    /// [`Session::adopt_orphans`]): untouched until the user restores or discards them.
    pub offered: Vec<Entry>,
}

impl Autosave {
    /// Start this app's session in the recovery folder `root`, taking over the copies of any
    /// app that ended without quitting (see [`Autosave::offered`]).
    pub fn start(root: &std::path::Path) -> std::io::Result<Self> {
        let session = Arc::new(Session::start(root)?);
        let offered = session.adopt_orphans();
        let (jobs, received) = mpsc::channel();
        let writer = {
            let session = session.clone();
            std::thread::Builder::new()
                .name("autosave".into())
                .spawn(move || write_jobs(&session, received))?
        };
        Ok(Self {
            session,
            jobs: Some(jobs),
            writer: Some(writer),
            due: Instant::now() + INTERVAL,
            written: HashSet::new(),
            offered,
        })
    }

    /// The session's folder.
    pub fn dir(&self) -> &std::path::Path {
        self.session.dir()
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            // The writer only stops when this is dropped (or on a panic, already reported).
            let _ = jobs.send(job);
        }
    }

    /// How long until the documents are next copied (zero when they are due), so the app can
    /// wake up for it while nothing else happens.
    pub fn wait(&self, now: Instant) -> Duration {
        self.due.saturating_duration_since(now)
    }

    /// Copy the documents (see [`Autosave::sync`]) when they are due.
    pub fn tick(&mut self, docs: &mut [Document], now: Instant) {
        if now >= self.due {
            self.sync(docs);
            self.due = now + INTERVAL;
        }
    }

    /// Bring the recovery folder in line with `docs`: a copy of each document with unsaved
    /// changes ([`Document::has_unsaved_work`]; rewritten only when it has changed), none of one
    /// without, nor of a document
    /// no longer open. Embedded objects are left out: they are written back into the
    /// document they belong to.
    pub fn sync(&mut self, docs: &mut [Document]) {
        let now = unix_now();
        let mut open = HashSet::new();
        for doc in docs.iter_mut() {
            if doc.embedded.is_some() {
                continue;
            }
            if !doc.has_unsaved_work() {
                self.forget(doc);
                continue;
            }
            let id = *doc
                .recovery
                .id
                .get_or_insert_with(|| self.session.next_id());
            open.insert(id);
            self.written.insert(id);
            let meta = Meta {
                title: doc.title(),
                path: doc.path.clone(),
                format: doc.format,
                imported_3d: doc.imported_3d.is_some(),
                saved_at: now,
                app_version: crate::APP_VERSION.to_owned(),
            };
            self.send(Job::Write {
                id,
                meta,
                snapshot: Box::new(Snapshot::of(doc)),
            });
        }
        let closed: Vec<u64> = self.written.difference(&open).copied().collect();
        for id in closed {
            self.written.remove(&id);
            self.send(Job::Remove(id));
        }
    }

    /// Remove `doc`'s copy, if it has one: it has been saved or closed.
    pub fn forget(&mut self, doc: &mut Document) {
        if let Some(id) = doc.recovery.id.take() {
            self.written.remove(&id);
            self.send(Job::Remove(id));
        }
    }

    /// Wait until everything sent to the writer so far is on disk (or has failed).
    pub fn flush(&self) {
        let (done, wait) = mpsc::channel();
        self.send(Job::Flush(done));
        let _ = wait.recv();
    }

    /// Open the offered copy `entry` as the unsaved document it was, numbered
    /// `untitled_number` when it had no file. It keeps its copy, now the document's own, until
    /// it is saved or closed. An error says why it could not be read.
    pub fn restore(
        &mut self,
        entry: &Entry,
        config: &Config,
        untitled_number: usize,
    ) -> Result<Document, io::Error> {
        let package = io::guarded(|| package::load(&entry.package))?;
        let mut doc = Document::recovered(
            config,
            package,
            entry.meta.path.clone(),
            entry.meta.format,
            entry.meta.imported_3d,
            untitled_number,
        );
        self.offered.retain(|e| e.id != entry.id);
        doc.recovery.id = Some(entry.id);
        self.written.insert(entry.id);
        Ok(doc)
    }

    /// Delete the offered copy `entry` for good.
    pub fn discard(&mut self, entry: &Entry) {
        self.offered.retain(|e| e.id != entry.id);
        self.session.remove(entry.id);
    }

    /// Move the offered copy `entry`, which could not be restored, aside so it is not offered
    /// again (see [`Session::set_aside`]); where it was put.
    pub fn set_aside(&mut self, entry: &Entry) -> std::io::Result<PathBuf> {
        self.offered.retain(|e| e.id != entry.id);
        self.session.set_aside(entry.id)
    }

    /// End the session as the app quits. When the user chose to quit (every document saved,
    /// or "Don't save"), `discard` removes every document's copy; otherwise (the app closed
    /// without asking, as when the OS shuts down) the documents are copied one last time and
    /// their copies kept for the next start. Copies still on offer are kept either way: the
    /// user has not answered for them.
    pub fn finish(mut self, docs: &mut [Document], discard: bool) {
        if discard {
            for doc in docs.iter_mut() {
                self.forget(doc);
            }
        } else {
            self.sync(docs);
        }
        self.stop_writer();
        self.session.close();
    }

    /// Let the writer finish what it was sent, and wait for it.
    fn stop_writer(&mut self) {
        drop(self.jobs.take());
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

impl Drop for Autosave {
    /// Dropped without [`Autosave::finish`] (the app ending on a panic): the copies stay, and
    /// the session is released with the process, for the next start to offer.
    fn drop(&mut self) {
        self.stop_writer();
    }
}

/// The writer thread: encodes and writes the copies sent to it, skipping a copy that is the
/// same as the one last written.
fn write_jobs(session: &Session, jobs: Receiver<Job>) {
    let mut last: HashMap<u64, u64> = HashMap::new();
    for job in jobs {
        match job {
            Job::Write { id, meta, snapshot } => {
                // Encoding meets whatever the document holds: a panic is one copy not
                // written, not the end of autosave.
                let bytes = match io::guarded(|| snapshot.encode()) {
                    Ok(bytes) => bytes,
                    Err(e) => {
                        eprintln!("warn: cannot autosave \"{}\": {e}", meta.title);
                        continue;
                    }
                };
                let fingerprint = fingerprint(&meta, &bytes);
                if last.get(&id) == Some(&fingerprint) {
                    continue;
                }
                match session.write(id, &meta, &bytes) {
                    Ok(()) => {
                        last.insert(id, fingerprint);
                    }
                    Err(e) => eprintln!("warn: cannot autosave \"{}\": {e}", meta.title),
                }
            }
            Job::Remove(id) => {
                last.remove(&id);
                session.remove(id);
            }
            Job::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}

/// What tells two copies apart: the package and what it is a copy of, but not when it was
/// written.
fn fingerprint(meta: &Meta, package: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    package.hash(&mut hasher);
    meta.title.hash(&mut hasher);
    meta.path.hash(&mut hasher);
    meta.format.extension().hash(&mut hasher);
    meta.imported_3d.hash(&mut hasher);
    hasher.finish()
}

/// Now, in seconds since the Unix epoch.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests;
