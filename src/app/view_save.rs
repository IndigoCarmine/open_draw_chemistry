//! Save in the 3D and assembly views: the document as a package, or what the view shows (the 3D
//! model, or the built assembly) as a 3D structure file.
//!
//! Save (Ctrl+S, the toolbar's, the File menu's) writes a document already saved as a package
//! to its file, as in the drawing. Otherwise, and always for Save As, it asks, offering the
//! package first and then MOL2, XYZ and PDB for what the view shows (when it shows anything).
//! A structure file is an export: the document keeps its own file, and stays unsaved.

use std::path::{Path, PathBuf};

use super::OpenDrawApp;
use crate::assembly;
use crate::assembly::export::AssemblyExport;
use crate::io::Format;
use crate::three_d::{self, Export3d};

/// A 3D structure format Save offers in the 3D and assembly views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Structure {
    Mol2,
    Xyz,
    Pdb,
}

impl Structure {
    pub(super) const ALL: [Structure; 3] = [Structure::Mol2, Structure::Xyz, Structure::Pdb];

    fn export_3d(self) -> Export3d {
        match self {
            Structure::Mol2 => Export3d::Mol2,
            Structure::Xyz => Export3d::Xyz,
            Structure::Pdb => Export3d::Pdb,
        }
    }

    fn assembly(self) -> AssemblyExport {
        match self {
            Structure::Mol2 => AssemblyExport::Mol2,
            Structure::Xyz => AssemblyExport::Xyz,
            Structure::Pdb => AssemblyExport::Pdb,
        }
    }

    fn extension(self) -> &'static str {
        self.export_3d().extension()
    }

    fn description(self) -> &'static str {
        self.export_3d().description()
    }

    fn of_path(path: &Path) -> Option<Structure> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        Structure::ALL
            .into_iter()
            .find(|s| s.extension() == extension)
    }
}

impl OpenDrawApp {
    /// Save in the 3D or assembly view (see the module documentation); `ask`: Save As, which
    /// always asks. Returns whether something was written.
    pub(super) fn save_in_view(&mut self, ask: bool) -> bool {
        let index = self.active;
        let Some(doc) = self.docs.get(index) else {
            return false;
        };
        // An embedded object saves back into its Office document, whatever the view.
        if doc.embedded.is_some() || (!ask && doc.format == Format::Package && doc.path.is_some()) {
            return self.save_doc(index);
        }
        let structure = self.view_has_structure();
        let doc = &self.docs[index];
        let stem = doc
            .path
            .as_deref()
            .and_then(Path::file_stem)
            .map_or_else(|| doc.title(), |s| s.to_string_lossy().into_owned());
        let mut dialog = rfd::FileDialog::new()
            .set_file_name(format!("{stem}.{}", Format::Package.extension()))
            .add_filter(
                Format::Package.description(),
                &[Format::Package.extension()],
            );
        if structure {
            for structure in Structure::ALL {
                dialog = dialog.add_filter(structure.description(), &[structure.extension()]);
            }
        }
        if let Some(dir) = doc.path.as_deref().and_then(Path::parent) {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.save_file() else {
            return false;
        };
        self.save_in_view_to(path)
    }

    /// Write to `path`, by its extension: what the view shows as MOL2, XYZ or PDB, or else the
    /// document as a package (given the package's extension when it has another).
    pub(super) fn save_in_view_to(&mut self, mut path: PathBuf) -> bool {
        if let Some(structure) = Structure::of_path(&path) {
            return self.write_structure(structure, &path);
        }
        if Format::from_path(&path) != Some(Format::Package) {
            path.set_extension(Format::Package.extension());
        }
        self.save_doc_to(self.active, &path, Format::Package)
    }

    /// Whether the view shows something to write as a structure file: the 3D model, or a built
    /// assembly with atoms.
    fn view_has_structure(&mut self) -> bool {
        let assembly = self.view.is_assembly();
        self.docs.get_mut(self.active).is_some_and(|doc| {
            if assembly {
                doc.assembly.built().is_ok_and(|b| !b.is_empty())
            } else {
                doc.three_d.model().is_some()
            }
        })
    }

    /// Write what the view shows to `path` as `structure`, and say so in the status bar.
    fn write_structure(&mut self, structure: Structure, path: &Path) -> bool {
        let written = if self.view.is_assembly() {
            self.write_assembly(structure.assembly(), path)
        } else {
            self.write_3d(structure.export_3d(), path)
        };
        match written {
            Ok(message) => {
                self.status = message;
                true
            }
            Err(message) => {
                self.status = message;
                false
            }
        }
    }

    /// Write the active document's 3D model to `path` as `export`: the status message.
    pub(super) fn write_3d(&self, export: Export3d, path: &Path) -> Result<String, String> {
        let job = self.active_doc().map(|doc| &doc.three_d);
        let model = job
            .and_then(three_d::Job::model)
            .ok_or_else(|| t!("app.status.no_3d_model_to_export").to_owned())?;
        let segments = job.map(|j| &j.edit.segments).cloned().unwrap_or_default();
        // A PDB file has the segments as residues, a MOL2 file as substructures.
        let text = three_d::export_with(model, export, &segments)
            .map_err(|e| t!("app.status.export_failed", error = e))?;
        std::fs::write(path, text)
            .map(|()| t!("app.status.exported", path = path.display()))
            .map_err(|e| t!("app.status.export_failed", error = e))
    }

    /// Write the active document's built assembly to `path` as `export`: the status message.
    pub(super) fn write_assembly(
        &mut self,
        export: AssemblyExport,
        path: &Path,
    ) -> Result<String, String> {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return Err(t!("app.status.no_assembly_to_export").to_owned());
        };
        let stem = Self::assembly_stem(doc);
        let built = match doc.assembly.built() {
            Ok(built) if !built.is_empty() => built,
            Ok(_) => return Err(t!("app.status.no_assembly_to_export").to_owned()),
            Err(e) => return Err(t!("app.status.write_failed", error = e)),
        };
        let text = assembly::export::export(export, &built, &doc.assembly.design, &stem);
        std::fs::write(path, text)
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
}
