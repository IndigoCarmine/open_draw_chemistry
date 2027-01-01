//! Opening files into documents, and the list of those opened last.

use std::path::{Path, PathBuf};

use super::OpenDrawApp;
use crate::assembly::Component;
use crate::document::Document;
use crate::io::{self, Format, Kind};
use crate::ui::ViewMode;

/// How many files "Open Recent" remembers.
pub(super) const MAX_RECENT: usize = 10;

/// A monomer read from the 3D structure file at `path`, named after the file.
pub(super) fn read_component(path: &Path) -> Result<Component, String> {
    let opened = io::guarded(|| io::load_3d(path)).map_err(|e| e.to_string())?;
    let model = opened
        .model
        .ok_or_else(|| t!("app.status.flat_coordinates").to_owned())?;
    let name = path.file_stem().map_or_else(
        || "monomer".to_owned(),
        |s| s.to_string_lossy().into_owned(),
    );
    // A PDB file's residues, a MOL2 file's substructures: the monomer's segments.
    Ok(Component::with_segments(name, &model, &opened.segments))
}

impl OpenDrawApp {
    /// Open `path`, or switch to it when it is already open. An untouched untitled document in
    /// the active tab is replaced rather than left behind.
    pub(super) fn open_path(&mut self, path: &Path) {
        if let Some(i) = self
            .docs
            .iter()
            .position(|d| d.path.as_deref() == Some(path))
        {
            self.active = i;
            return;
        }
        let format = match Kind::from_path(path) {
            Some(Kind::Document(Format::Package)) => return self.open_package(path),
            Some(Kind::Document(format)) => format,
            Some(Kind::Structure3d(_)) => return self.open_3d(path),
            Some(Kind::Assembly) => return self.open_assembly_document(path),
            None => {
                self.status = t!(
                    "app.status.open_failed",
                    path = path.display(),
                    error = io::Error::UnknownFormat
                );
                return;
            }
        };
        // What is read comes from anywhere: a parser's panic is a file that cannot be read.
        match io::guarded(|| io::load(path)) {
            Ok(loaded) => {
                let summary = loaded.summary();
                let note = loaded.note();
                let doc = Document::from_loaded(&self.config, path, format, loaded);
                let name = doc.title();
                self.add_opened(doc, path);
                let opened = if summary.is_empty() {
                    t!("app.status.opened", name = name)
                } else {
                    t!("app.status.opened_summary", name = name, summary = summary)
                };
                // Extended data the file had and that was not used: say what was lost.
                self.status = opened + &note;
            }
            Err(e) => self.status = t!("app.status.open_failed", path = path.display(), error = e),
        }
    }

    /// Open the files another program hands over (see [`crate::opened`]), each in a tab beside the
    /// open ones, and bring the window up to show them.
    pub(super) fn open_handed_over(&mut self, files: Vec<PathBuf>, ctx: &egui::Context) {
        if files.is_empty() {
            return;
        }
        for file in &files {
            self.open_path(file);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }

    /// Open the package (`.odchem`) at `path`: the document as it was saved, shown in the view
    /// it was saved in when that view has something to show.
    pub(super) fn open_package(&mut self, path: &Path) {
        let package = match io::guarded(|| io::package::load(path)) {
            Ok(package) => package,
            Err(e) => {
                self.status = t!("app.status.open_failed", path = path.display(), error = e);
                return;
            }
        };
        let summary = package.drawing.summary();
        let unread: String = std::iter::once(package.drawing.note())
            .chain(package.unread.iter().map(io::package::Unread::note))
            .collect();
        let doc = Document::from_package(&self.config, path, package);
        let name = doc.title();
        let view = doc.view;
        self.add_opened(doc, path);
        self.view = view;
        if !self.view_has_content() {
            self.view = ViewMode::TwoD;
        }
        self.docs[self.active].view = self.view;
        let opened = if summary.is_empty() {
            t!("app.status.opened", name = name)
        } else {
            t!("app.status.opened_summary", name = name, summary = summary)
        };
        // Results that could not be read were left out, and the drawing's extended data may not
        // have been used: say so.
        self.status = opened + &unread;
    }

    /// Open the 3D structure file at `path`: its coordinates become the document's 3D model
    /// and a 2D depiction goes into the editor. The 3D view is shown when there is a model.
    pub(super) fn open_3d(&mut self, path: &Path) {
        let opened = match io::guarded(|| io::load_3d(path)) {
            Ok(opened) => opened,
            Err(e) => {
                self.status = t!("app.status.open_failed", path = path.display(), error = e);
                return;
            }
        };
        let records = opened.records;
        let projected = opened.projected;
        let has_model = opened.model.is_some();
        let doc = Document::from_structure_3d(&self.config, path, opened);
        let name = doc.title();
        self.add_opened(doc, path);
        if has_model {
            self.view = ViewMode::ThreeD;
        }
        let mut status = t!("app.status.opened", name = name);
        if records > 1 {
            status += &tn!("app.status.opened_first_record", records);
        }
        if !has_model {
            status += t!("app.status.opened_flat");
        }
        if projected {
            status += t!("app.status.opened_projected");
        }
        status += t!("app.status.opened_save_note");
        self.status = status;
    }

    /// Show a newly opened document, in place of an untouched untitled one in the active tab.
    pub(super) fn add_opened(&mut self, doc: Document, path: &Path) {
        if self.active_doc().is_some_and(Document::is_pristine) {
            self.docs[self.active] = doc;
        } else {
            self.docs.push(doc);
            self.active = self.docs.len() - 1;
        }
        self.remember(path);
    }

    pub(super) fn remember(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(MAX_RECENT);
    }
}
