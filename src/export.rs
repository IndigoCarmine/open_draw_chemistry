//! What can be written to a file other than the document itself, and in which formats: the rows
//! of ファイル > 書き出す ([`Subject`]), and what the save dialog of each offers ([`Format`]).
//!
//! The dialog does not tell which format was picked in its list, only the name of the file, so
//! the format is that of the file's extension ([`choice`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::assembly;
use crate::io;
use crate::three_d::StructureFormat;
use crate::view_state::ViewMode;

/// A thing of the document that can be exported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// The 2D drawing.
    Figure,
    /// The 3D model.
    Model,
    Assembly,
    /// The conformers the last search found.
    Conformers,
    /// The dimers the last search found.
    Dimers,
    /// The points of the last parameter scan.
    Scan,
}

impl Subject {
    /// Every one, as the menu lists them.
    pub const ALL: [Self; 6] = [
        Self::Figure,
        Self::Model,
        Self::Assembly,
        Self::Conformers,
        Self::Dimers,
        Self::Scan,
    ];

    /// What `view` shows.
    pub fn shown_in(view: ViewMode) -> Self {
        match view {
            ViewMode::TwoD => Self::Figure,
            ViewMode::ThreeD => Self::Model,
            ViewMode::Assembly => Self::Assembly,
        }
    }

    /// Its row in the menu.
    pub fn label(self) -> &'static str {
        match self {
            Self::Figure => t!("menu.file.export_figure"),
            Self::Model => t!("menu.file.export_model"),
            Self::Assembly => t!("menu.file.export_assembly"),
            Self::Conformers => t!("menu.file.export_conformers"),
            Self::Dimers => t!("menu.file.export_dimers"),
            Self::Scan => t!("menu.file.export_scan"),
        }
    }

    /// The formats it can be written in; the first is offered first until another was used.
    pub fn formats(self) -> &'static [Format] {
        use StructureFormat::{Cif, Mol, Mol2, Pdb, Sdf, Xyz};
        match self {
            Self::Figure => &[Format::Smiles, Format::Png],
            Self::Model => &[
                Format::Structure(Mol),
                Format::Structure(Sdf),
                Format::Structure(Xyz),
                Format::Structure(Pdb),
                Format::Structure(Mol2),
                Format::Png,
            ],
            Self::Assembly => &[
                Format::Structure(Pdb),
                Format::Structure(Xyz),
                Format::Structure(Mol2),
                // Only of a crystal ([`StructureFormat::needs_crystal`]).
                Format::Structure(Cif),
                Format::Png,
                Format::Assembly,
            ],
            Self::Conformers | Self::Dimers => &[Format::Structure(Sdf)],
            Self::Scan => &[Format::Csv],
        }
    }

    /// Its name in the settings.
    fn id(self) -> &'static str {
        match self {
            Self::Figure => "figure",
            Self::Model => "model",
            Self::Assembly => "assembly",
            Self::Conformers => "conformers",
            Self::Dimers => "dimers",
            Self::Scan => "scan",
        }
    }

    /// What the suggested file name has after the document's, so that the document's exports do
    /// not take each other's name.
    pub fn suffix(self, format: Format) -> &'static str {
        match (self, format) {
            (Self::Figure, _) => "",
            // Of all of a model's files only its picture has the name of another's.
            (Self::Model, Format::Png) => "_3d",
            (Self::Model, _) => "",
            (Self::Assembly, _) => "_assembly",
            (Self::Conformers, _) => "_conformers",
            (Self::Dimers, _) => "_dimers",
            (Self::Scan, _) => "_scan",
        }
    }
}

/// A file format something is exported in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Smiles,
    /// A picture with a transparent background.
    Png,
    Structure(StructureFormat),
    /// The assembly's monomers and steps (`.odasm`), which open again.
    Assembly,
    Csv,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Smiles => io::Export::Smiles.extension(),
            Self::Png => io::Export::Png.extension(),
            Self::Structure(format) => format.extension(),
            Self::Assembly => assembly::file::EXTENSION,
            Self::Csv => "csv",
        }
    }

    /// Its name in the dialog's list of formats.
    pub fn description(self) -> &'static str {
        match self {
            Self::Smiles => io::Export::Smiles.description(),
            Self::Png => io::Export::Png.description(),
            Self::Structure(format) => format.description(),
            Self::Assembly => t!("dialog.filter.assembly"),
            Self::Csv => "CSV",
        }
    }

    /// Whether the extension of `path` is one of this format's, ignoring case. (A structure
    /// format has others than the one it is written with: `.ent`, `.mdl`, `.sd`.)
    pub fn is_of(self, path: &Path) -> bool {
        let own = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(self.extension()));
        let other = match self {
            Self::Structure(format) => StructureFormat::from_path(path) == Some(format),
            _ => false,
        };
        own || other
    }
}

/// The file to write for the name `path` given in a dialog that offered these extensions, and
/// which of them it is: that of the name, or the first one, given to the file, when the name
/// has none of them.
pub fn choice<F: Copy>(
    mut path: PathBuf,
    offered: &[F],
    is_of: impl Fn(F, &Path) -> bool,
    extension: impl Fn(F) -> &'static str,
) -> (PathBuf, F) {
    let named = offered.iter().copied().find(|&f| is_of(f, &path));
    let format = named.unwrap_or_else(|| {
        path.set_extension(extension(offered[0]));
        offered[0]
    });
    (path, format)
}

/// The format last used for each thing, by the names in the settings: `model` → `xyz`. As text,
/// so that settings with a thing or a format that this version does not know still load.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct LastFormats(BTreeMap<String, String>);

impl LastFormats {
    /// `formats` with the one last used for `subject` first, if it is among them.
    pub fn first(&self, subject: Subject, formats: &[Format]) -> Vec<Format> {
        let mut formats = formats.to_vec();
        let last = self.0.get(subject.id());
        if let Some(at) = last.and_then(|l| formats.iter().position(|f| f.extension() == l)) {
            formats[..=at].rotate_right(1);
        }
        formats
    }

    /// `format` was chosen for `subject`.
    pub fn note(&mut self, subject: Subject, format: Format) {
        self.0
            .insert(subject.id().to_owned(), format.extension().to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extensions(formats: &[Format]) -> Vec<&'static str> {
        formats.iter().map(|f| f.extension()).collect()
    }

    #[test]
    fn each_thing_has_its_formats() {
        let expected: [(Subject, &[&str]); 6] = [
            (Subject::Figure, &["smi", "png"]),
            (Subject::Model, &["mol", "sdf", "xyz", "pdb", "mol2", "png"]),
            (
                Subject::Assembly,
                &["pdb", "xyz", "mol2", "cif", "png", "odasm"],
            ),
            (Subject::Conformers, &["sdf"]),
            (Subject::Dimers, &["sdf"]),
            (Subject::Scan, &["csv"]),
        ];
        assert_eq!(expected.map(|(subject, _)| subject), Subject::ALL);
        for (subject, formats) in expected {
            assert_eq!(extensions(subject.formats()), formats, "{subject:?}");
        }
        // Every way a model or an assembly can be written is there.
        for (subject, all) in [
            (Subject::Model, StructureFormat::MODEL.to_vec()),
            (
                Subject::Assembly,
                [
                    &StructureFormat::ASSEMBLY[..],
                    &StructureFormat::CRYSTAL[..],
                ]
                .concat(),
            ),
        ] {
            for format in all {
                assert!(subject.formats().contains(&Format::Structure(format)));
            }
        }
    }

    /// The name says which format it is, whatever was picked in the list; one with none of the
    /// extensions offered gets the first's.
    #[test]
    fn the_name_of_the_file_chooses_the_format() {
        let choose = |subject: Subject, name: &str| {
            let (path, format) = choice(
                PathBuf::from(name),
                subject.formats(),
                Format::is_of,
                Format::extension,
            );
            (path.display().to_string(), format.extension())
        };
        for (subject, name, file, format) in [
            (Subject::Model, "a.xyz", "a.xyz", "xyz"),
            (Subject::Model, "a.PDB", "a.PDB", "pdb"),
            (Subject::Model, "a.ent", "a.ent", "pdb"),
            (Subject::Model, "a", "a.mol", "mol"),
            (Subject::Model, "a.cif", "a.mol", "mol"),
            (Subject::Assembly, "a.cif", "a.cif", "cif"),
            (Subject::Assembly, "a.odasm", "a.odasm", "odasm"),
            (Subject::Assembly, "a.sdf", "a.pdb", "pdb"),
            (Subject::Figure, "a.png", "a.png", "png"),
            (Subject::Scan, "a.txt", "a.csv", "csv"),
        ] {
            assert_eq!(choose(subject, name), (file.to_owned(), format), "{name}");
        }
    }

    #[test]
    fn the_format_last_used_is_offered_first() {
        let mut last = LastFormats::default();
        let model = Subject::Model.formats();
        assert_eq!(last.first(Subject::Model, model), model);
        last.note(Subject::Model, Format::Structure(StructureFormat::Xyz));
        assert_eq!(
            extensions(&last.first(Subject::Model, model)),
            ["xyz", "mol", "sdf", "pdb", "mol2", "png"]
        );
        // Another thing has its own.
        let assembly = Subject::Assembly.formats();
        assert_eq!(last.first(Subject::Assembly, assembly), assembly);
        // One that cannot be used now is left out, not offered.
        last.note(Subject::Assembly, Format::Structure(StructureFormat::Cif));
        let no_crystal = [Format::Structure(StructureFormat::Pdb), Format::Png];
        assert_eq!(last.first(Subject::Assembly, &no_crystal), no_crystal);
    }
}
