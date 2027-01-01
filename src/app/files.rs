//! ファイル: the commands that read and write files, whichever menu row, button or key gives
//! them. What a command means does not depend on the view shown: 保存 always writes the
//! document, 書き出す writes a thing of it ([`Subject`]) and leaves the document's own file and
//! its unsaved changes as they are, and 取り込む adds to the document.

use std::path::{Path, PathBuf};

use super::dialogs::{self, Dialog};
use super::opening::read_component;
use super::{OpenDrawApp, saved_status};
use crate::assembly;
use crate::document::Document;
use crate::export::{self, Subject};
use crate::fs_util::write_atomically;
use crate::io::{self, Format};
use crate::three_d::{self, StructureFormat};
use crate::ui::ViewMode;

/// Why `subject` of `doc` cannot be exported now and what to do first, or `None` when it can.
pub(super) fn refusal(doc: Option<&Document>, subject: Subject) -> Option<&'static str> {
    let Some(doc) = doc else {
        return Some(t!("menu.file.needs.document"));
    };
    match subject {
        Subject::Figure => doc
            .editor
            .molecule
            .draws_nothing()
            .then_some(t!("menu.file.needs.figure")),
        Subject::Model if doc.three_d.model().is_some() => None,
        Subject::Model if doc.three_d.is_running() => Some(t!("menu.file.needs.idle")),
        Subject::Model => Some(t!("menu.file.needs.model")),
        Subject::Assembly => doc
            .assembly
            .is_empty()
            .then_some(t!("menu.file.needs.assembly")),
        Subject::Conformers => match &doc.conformers {
            Some(run) if run.is_running() => Some(t!("menu.file.needs.idle")),
            Some(run) if !run.conformers.is_empty() => None,
            _ => Some(t!("menu.file.needs.conformers")),
        },
        Subject::Dimers => match &doc.dimers {
            Some(run) if run.is_running() => Some(t!("menu.file.needs.idle")),
            Some(run) if !run.dimers.is_empty() => None,
            _ => Some(t!("menu.file.needs.dimers")),
        },
        // The points done so far, also while it runs.
        Subject::Scan => match &doc.scan {
            Some(run) if run.scan.done() > 0 => None,
            _ => Some(t!("menu.file.needs.scan")),
        },
    }
}

/// Whether the assembly of `doc` has a crystal step that is on.
pub(super) fn has_crystal(doc: &Document) -> bool {
    let lattice = |s: &assembly::Step| s.enabled() && matches!(s, assembly::Step::Lattice(_));
    doc.assembly.design.steps.iter().any(lattice)
}

/// The name of `doc` without an extension, for what is written of it.
fn stem(doc: &Document) -> String {
    doc.path
        .as_deref()
        .and_then(Path::file_stem)
        .map_or_else(|| doc.title(), |s| s.to_string_lossy().into_owned())
}

impl OpenDrawApp {
    // ─── 開く ────────────────────────────────────────────────────────────────────

    pub(super) fn open_dialog(&mut self) {
        let documents = Format::ALL.map(Format::extension);
        let assembly = [assembly::file::EXTENSION];
        let all = [
            &documents[..],
            &StructureFormat::READ_EXTENSIONS[..],
            &assembly[..],
        ]
        .concat();
        let dialog = Dialog {
            dir: self
                .recent
                .first()
                .and_then(|p| p.parent())
                .map(Path::to_owned),
            ..Default::default()
        }
        .format(t!("dialog.filter.all_supported"), &all)
        .format(
            Format::Package.description(),
            &[Format::Package.extension()],
        )
        .format("ChemDraw", &Format::CHEMDRAW.map(Format::extension))
        .format(
            t!("dialog.filter.structure_3d"),
            &StructureFormat::READ_EXTENSIONS,
        )
        .format(t!("dialog.filter.assembly"), &assembly);
        for path in dialog.open_several() {
            self.open_path(&path);
        }
    }

    /// Open the `.odasm` file at `path` as a new document that has its assembly, and show it.
    /// The file is not the document's: saving asks for one.
    pub(super) fn open_assembly_document(&mut self, path: &Path) {
        match read_assembly(path) {
            Ok(design) => {
                self.add_opened(Document::from_assembly(&self.config, path, design), path);
                self.view = ViewMode::Assembly;
                self.status = t!("app.status.assembly_opened", path = path.display())
                    + t!("app.status.opened_save_note");
            }
            Err(e) => self.status = t!("app.status.open_failed", path = path.display(), error = e),
        }
    }

    // ─── 取り込む ────────────────────────────────────────────────────────────────

    /// Add a 3D file that the user picks to the active document's assembly, as a monomer.
    pub(super) fn assembly_add_file(&mut self) {
        if self.active_doc().is_none() {
            self.status = t!("menu.file.needs.document").to_owned();
            return;
        }
        let dialog = Dialog::default().format(
            t!("dialog.filter.structure_3d"),
            &StructureFormat::READ_EXTENSIONS,
        );
        let Some(path) = dialog.open() else {
            return;
        };
        match read_component(&path) {
            Ok(component) => {
                let Some(doc) = self.active_doc_mut() else {
                    return;
                };
                let message = tn!(
                    "app.status.monomer_added",
                    component.atoms.len(),
                    name = component.name
                );
                doc.assembly.edit(|d| d.components.push(component));
                self.view = ViewMode::Assembly;
                self.status = message;
            }
            Err(e) => self.status = t!("app.status.load_failed", path = path.display(), error = e),
        }
    }

    /// Read an assembly that the user picks into the active document.
    pub(super) fn import_assembly(&mut self) {
        if self.active_doc().is_none() {
            self.status = t!("menu.file.needs.document").to_owned();
            return;
        }
        let dialog =
            Dialog::default().format(t!("dialog.filter.assembly"), &[assembly::file::EXTENSION]);
        if let Some(path) = dialog.open() {
            self.import_assembly_path(&path);
        }
    }

    /// Read the `.odasm` file at `path` into the active document's assembly, in place of the one
    /// there (one undo step), and show it.
    pub(super) fn import_assembly_path(&mut self, path: &Path) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        match read_assembly(path) {
            Ok(design) => {
                doc.assembly.replace(design);
                doc.assembly_in_own_file();
                self.view = ViewMode::Assembly;
                self.status = t!("app.status.assembly_opened", path = path.display());
            }
            Err(e) => self.status = t!("app.status.open_failed", path = path.display(), error = e),
        }
    }

    // ─── 保存 ────────────────────────────────────────────────────────────────────

    /// Save the document at `index` to its own file, asking for one when it has none. Returns
    /// whether it was saved.
    pub(super) fn save_doc(&mut self, index: usize) -> bool {
        if self.docs[index].embedded.is_some() {
            return self.save_embedded(index);
        }
        self.note_view(index);
        match self.docs[index].save() {
            Ok(Some(saved)) => {
                let doc = &self.docs[index];
                let path = doc.path.clone().expect("a saved document has a path");
                self.status = saved_status(doc, doc.format) + &saved.note();
                self.remember(&path);
                self.forget_saved_recovery(index);
                true
            }
            Ok(None) => self.save_doc_as(index),
            Err(e) => {
                self.status = t!("app.status.save_failed", error = e);
                false
            }
        }
    }

    /// Ask where to save the document at `index`, then save it there. Returns whether it was
    /// saved.
    pub(super) fn save_doc_as(&mut self, index: usize) -> bool {
        // The document's own format first, so the dialog offers it by default.
        let own = self.docs[index].format;
        let mut formats = vec![own];
        formats.extend(Format::ALL.into_iter().filter(|&f| f != own));
        self.save_doc_as_one_of(index, &formats)
    }

    /// Ask where to save the document at `index` as a package, which holds everything it has
    /// (see [`Document::unheld_work`]), then save it there. Returns whether it was saved.
    pub(super) fn save_doc_as_package(&mut self, index: usize) -> bool {
        self.save_doc_as_one_of(index, &[Format::Package])
    }

    /// Ask where to save the document at `index` in one of `formats` (see
    /// [`dialogs::save_as`]), then save it there. Returns whether it was saved.
    fn save_doc_as_one_of(&mut self, index: usize, formats: &[Format]) -> bool {
        let doc = &self.docs[index];
        let asked = dialogs::save_as(
            &stem(doc),
            doc.path.as_deref().and_then(Path::parent),
            formats,
            |format, path| Format::from_path(path) == Some(format),
            Format::extension,
            Format::description,
        );
        asked.is_some_and(|(path, format)| self.save_doc_to(index, &path, format))
    }

    /// Save the document at `index` to `path` as `format`, and say so. Returns whether it was
    /// saved. Of an embedded object it is a copy: the object itself goes back into its document
    /// ([`OpenDrawApp::save_embedded`]), and is still to.
    pub(super) fn save_doc_to(&mut self, index: usize, path: &Path, format: Format) -> bool {
        self.note_view(index);
        let doc = &mut self.docs[index];
        let copy = doc.embedded.is_some();
        let saved = if copy {
            doc.save_copy(path, format)
        } else {
            doc.save_as(path, format)
        };
        match saved {
            Ok(_) if copy => {
                self.status = t!("app.status.exported", path = path.display());
                true
            }
            Ok(saved) => {
                self.status = saved_status(&self.docs[index], format) + &saved.note();
                self.remember(path);
                self.forget_saved_recovery(index);
                true
            }
            Err(e) => {
                self.status = t!("app.status.save_failed", error = e);
                false
            }
        }
    }

    // ─── 書き出す ────────────────────────────────────────────────────────────────

    /// Ask where to write `subject` of the active document, and in which format, and write it.
    /// The format is remembered, to be offered first next time.
    pub(super) fn export(&mut self, subject: Subject) {
        if let Some(why) = refusal(self.active_doc(), subject) {
            self.status = why.to_owned();
            return;
        }
        if subject == Subject::Assembly {
            self.follow_3d_model_now();
        }
        let formats = self.export_formats(subject);
        let formats = self.last_formats.first(subject, &formats);
        if let Some((path, format)) = self.ask_where_to_export(subject, &formats) {
            self.last_formats.note(subject, format);
            self.export_to(subject, format, path);
        }
    }

    /// 画像を保存: [`OpenDrawApp::export`] of what the view shows, as a picture. (A 3D model is
    /// shown, and so can be, while it is being optimised.)
    pub(super) fn export_picture(&mut self) {
        let subject = Subject::shown_in(self.view);
        let picture = self.export_formats(subject).contains(&export::Format::Png);
        if !self.view_has_content() || !picture {
            let why = refusal(self.active_doc(), subject);
            let why = why.unwrap_or(t!("app.status.no_assembly_to_export"));
            self.status = why.to_owned();
            return;
        }
        if let Some((path, format)) = self.ask_where_to_export(subject, &[export::Format::Png]) {
            self.export_to(subject, format, path);
        }
    }

    fn ask_where_to_export(
        &self,
        subject: Subject,
        formats: &[export::Format],
    ) -> Option<(PathBuf, export::Format)> {
        let name = stem(self.active_doc()?) + subject.suffix(formats[0]);
        dialogs::save_as(
            &name,
            None,
            formats,
            export::Format::is_of,
            export::Format::extension,
            export::Format::description,
        )
    }

    /// The formats `subject` can be written in as it is now: SMILES only of atoms, CIF only of a
    /// crystal, and of an assembly that cannot be built only its steps.
    pub(super) fn export_formats(&mut self, subject: Subject) -> Vec<export::Format> {
        let mut formats = subject.formats().to_vec();
        let Some(doc) = self.active_doc_mut() else {
            return formats;
        };
        match subject {
            Subject::Figure if doc.editor.molecule.atoms.is_empty() => {
                formats.retain(|f| *f != export::Format::Smiles);
            }
            Subject::Assembly => {
                let built = doc.assembly.built().ok().filter(|b| !b.is_empty());
                let crystal = built.as_ref().is_some_and(|b| b.crystal.is_some());
                formats.retain(|f| match f {
                    export::Format::Assembly => true,
                    export::Format::Structure(f) if f.needs_crystal() => crystal,
                    _ => built.is_some(),
                });
            }
            _ => {}
        }
        formats
    }

    /// Write `subject` of the active document to `path` as `format`, and say so in the status
    /// bar. A picture of the 3D model or the assembly is taken once its view is next drawn
    /// ([`OpenDrawApp::write_view_image`]), so that view is switched to.
    pub(super) fn export_to(&mut self, subject: Subject, format: export::Format, path: PathBuf) {
        let written = match (subject, format) {
            (_, export::Format::Assembly) => self.write_assembly_file(&path),
            (Subject::Model, export::Format::Png) => {
                return self.picture_of(ViewMode::ThreeD, path);
            }
            (Subject::Assembly, export::Format::Png) => {
                return self.picture_of(ViewMode::Assembly, path);
            }
            (Subject::Model, export::Format::Structure(format)) => self.write_3d(format, &path),
            (Subject::Assembly, export::Format::Structure(format)) => {
                self.write_assembly(format, &path)
            }
            _ => self.write_other(subject, format, &path),
        };
        self.status = written.unwrap_or_else(|e| e);
    }

    fn picture_of(&mut self, view: ViewMode, path: PathBuf) {
        self.pending_image = Some((view, path));
        self.view = view;
    }

    /// Write the drawing or a search's results to `path`: the status message.
    fn write_other(
        &self,
        subject: Subject,
        format: export::Format,
        path: &Path,
    ) -> Result<String, String> {
        let doc = self
            .active_doc()
            .ok_or_else(|| t!("menu.file.needs.document").to_owned())?;
        let failed = |e: String| t!("app.status.export_failed", error = e);
        let bytes = match subject {
            Subject::Figure => {
                let kind = match format {
                    export::Format::Png => io::Export::Png,
                    _ => io::Export::Smiles,
                };
                io::export(kind, &doc.editor.molecule, &doc.editor.config)
                    .map_err(|e| failed(e.to_string()))?
            }
            Subject::Conformers => doc
                .conformers
                .as_ref()
                .map(|run| run.to_sdf().into_bytes())
                .ok_or(t!("menu.file.needs.conformers"))?,
            Subject::Dimers => doc
                .dimers
                .as_ref()
                .map(|run| run.to_sdf().into_bytes())
                .ok_or(t!("menu.file.needs.dimers"))?,
            // A BOM so that Excel reads the Japanese header as UTF-8.
            Subject::Scan => doc
                .scan
                .as_ref()
                .map(|run| format!("\u{feff}{}", run.scan.to_csv()).into_bytes())
                .ok_or(t!("menu.file.needs.scan"))?,
            Subject::Model | Subject::Assembly => unreachable!("written by export_to"),
        };
        write_atomically(path, &bytes)
            .map(|()| t!("app.status.exported", path = path.display()))
            .map_err(|e| failed(e.to_string()))
    }

    /// Write the active document's 3D model to `path` as `export`: the status message.
    fn write_3d(&self, export: StructureFormat, path: &Path) -> Result<String, String> {
        let job = self.active_doc().map(|doc| &doc.three_d);
        let model = job
            .and_then(three_d::Job::model)
            .ok_or_else(|| t!("app.status.no_3d_model_to_export").to_owned())?;
        let segments = job.map(|j| &j.edit.segments).cloned().unwrap_or_default();
        // A PDB file has the segments as residues, a MOL2 file as substructures.
        let text = three_d::export_with(model, export, &segments)
            .map_err(|e| t!("app.status.export_failed", error = e))?;
        write_atomically(path, text.as_bytes())
            .map(|()| t!("app.status.exported", path = path.display()))
            .map_err(|e| t!("app.status.export_failed", error = e))
    }

    /// Write the active document's built assembly to `path` as `export`: the status message.
    fn write_assembly(&mut self, export: StructureFormat, path: &Path) -> Result<String, String> {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return Err(t!("app.status.no_assembly_to_export").to_owned());
        };
        let title = stem(doc) + "_assembly";
        let built = match doc.assembly.built() {
            Ok(built) if !built.is_empty() => built,
            Ok(_) => return Err(t!("app.status.no_assembly_to_export").to_owned()),
            Err(e) => return Err(t!("app.status.write_failed", error = e)),
        };
        let text = assembly::export::export(export, &built, &doc.assembly.design, &title)
            .ok_or_else(|| {
                t!(
                    "app.status.write_failed",
                    error = three_d::Error::ExportFailed(export)
                )
            })?;
        write_atomically(path, text.as_bytes())
            .map(|()| {
                t!(
                    "app.status.assembly_exported",
                    path = path.display(),
                    molecules = built.molecule_count(),
                    atoms = built.atoms.len()
                )
            })
            .map_err(|e| t!("app.status.write_failed", error = e))
    }

    /// Write the active document's assembly to the `.odasm` file at `path`: the status message.
    fn write_assembly_file(&mut self, path: &Path) -> Result<String, String> {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return Err(t!("app.status.no_assembly_to_export").to_owned());
        };
        assembly::file::save(path, &doc.assembly.design)
            .map_err(|e| t!("app.status.assembly_save_failed", error = e))?;
        doc.assembly_in_own_file();
        Ok(t!("app.status.assembly_saved", path = path.display()))
    }

    /// Write the picture [`OpenDrawApp::export_to`] asked for, if its view was the one drawn
    /// this frame (`shown`).
    pub(super) fn write_view_image(
        &mut self,
        shown: Option<ViewMode>,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
    ) {
        if shown.is_none() || self.pending_image.as_ref().map(|p| p.0) != shown {
            return;
        }
        let Some((view, path)) = self.pending_image.take() else {
            return;
        };
        let Some(render_state) = render_state else {
            self.status = t!(
                "app.status.export_failed",
                error = t!("three_d.error.no_gpu")
            );
            return;
        };
        let png = match view {
            ViewMode::Assembly => self.assembly_view.render_png(render_state),
            _ => self.view3d.render_png(render_state),
        };
        let written = png.and_then(|png| write_atomically(&path, &png).map_err(|e| e.to_string()));
        self.status = match written {
            Ok(()) => t!("app.status.exported", path = path.display()),
            Err(e) => t!("app.status.export_failed", error = e),
        };
    }
}

/// The assembly in the `.odasm` file at `path`. Its monomers are the file's: none follows a
/// document's 3D model.
fn read_assembly(path: &Path) -> Result<assembly::Design, String> {
    let mut design = io::caught(|| assembly::file::open(path))
        .ok_or_else(|| io::Error::ReaderFailed.to_string())?
        .map_err(|e| e.to_string())?;
    for c in &mut design.components {
        c.from_document_model = false;
    }
    Ok(design)
}

#[cfg(test)]
mod tests;
