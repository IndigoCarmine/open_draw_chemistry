//! Reading and writing documents, independent of the UI.
//!
//! A document is kept in memory as a [`Molecule`] (its structures, and the reaction arrows and
//! texts on the page as [`Molecule::objects`]) plus, when it came from a file, that file's
//! ChemDraw object tree as CDX bytes. Saving merges the edited structures, arrows and texts
//! back into that tree ([`merge_into_cdx`]), so tables, spectra and the other
//! objects the editor cannot show yet survive an open → edit → save round trip. CDXML is the same object tree written as XML, so
//! both formats share one path.
//!
//! That tree cannot say everything a [`Molecule`] holds, so the file also carries the molecule
//! itself, as JSON in a document-level object tag that ChemDraw keeps and ignores (see
//! `io/cdx_ext.rs`).
//! Opened here again, the file gives back exactly what was saved; once its structures, arrows
//! or texts are edited elsewhere, it is read as any ChemDraw file is. The same goes for an
//! object embedded in Word or PowerPoint, which is a CDX.
//!
//! 3D structure files (MOL2, PDB, XYZ, MOL, SDF) open too ([`Kind::Structure3d`], read by
//! [`load_3d`]), but only as a starting point: they are not saved back to (see
//! [`crate::three_d::read`]).
//!
//! The app's own format, `.odchem` ([`Format::Package`], see [`package`]), keeps the whole
//! document: the drawing as CDXML, the assembly and the view.

use std::fmt;
use std::path::Path;

use chembuider_rs::molecule::cdx::{
    cdxml_document, merge_into_cdx, molecule_to_cdx_document, read_cdx, read_cdxml,
};
use chembuider_rs::molecule::cdx_codec;
use chembuider_rs::molecule::smiles::to_smiles;
use chembuider_rs::{ChemStructEditor, Config, Molecule};

use crate::three_d::molfile::MAX_NESTING;
use crate::three_d::read::{self as read_3d, Format3d, Opened3d};

mod cdx_ext;
pub mod package;

pub use cdx_ext::Extended;

/// A format a document can be opened from and saved to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Format {
    /// ChemDraw binary (`.cdx`).
    Cdx,
    /// ChemDraw XML (`.cdxml`).
    Cdxml,
    /// The app's own document file (`.odchem`, see [`package`]).
    Package,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Package, Format::Cdx, Format::Cdxml];
    /// The formats ChemDraw reads.
    pub const CHEMDRAW: [Format; 2] = [Format::Cdx, Format::Cdxml];

    /// The format a path's extension names, ignoring case.
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "cdx" => Some(Format::Cdx),
            "cdxml" => Some(Format::Cdxml),
            package::EXTENSION => Some(Format::Package),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Cdx => "cdx",
            Format::Cdxml => "cdxml",
            Format::Package => package::EXTENSION,
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Format::Cdx => "ChemDraw (CDX)",
            Format::Cdxml => "ChemDraw XML (CDXML)",
            Format::Package => t!("io.format.package"),
        }
    }
}

/// What kind of file a path is, by its extension: a document to open and save, or a 3D
/// structure that is only read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Document(Format),
    Structure3d(Format3d),
}

impl Kind {
    pub fn from_path(path: &Path) -> Option<Self> {
        Format::from_path(path)
            .map(Kind::Document)
            .or_else(|| Format3d::from_path(path).map(Kind::Structure3d))
    }
}

/// A one-way export of the structure (the file is not reopened as the document).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Export {
    Smiles,
    /// Windows only: the picture is drawn by the Windows-only image backend.
    #[cfg(windows)]
    Png,
}

impl Export {
    pub fn all() -> &'static [Export] {
        &[
            Export::Smiles,
            #[cfg(windows)]
            Export::Png,
        ]
    }

    pub fn extension(self) -> &'static str {
        match self {
            Export::Smiles => "smi",
            #[cfg(windows)]
            Export::Png => "png",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Export::Smiles => "SMILES",
            #[cfg(windows)]
            Export::Png => t!("io.export.png"),
        }
    }
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// The extension names no format this app reads or writes.
    UnknownFormat,
    /// The bytes are not a document of the expected format (or are too large to read).
    Unreadable(Format),
    /// Nothing is drawn, so there is nothing to export.
    Empty,
    /// The exporter could not produce the file.
    ExportFailed(Export),
    /// A 3D structure file could not be read.
    Structure3d(read_3d::Error),
    /// The format cannot say what the drawing's brackets (a repeat unit, a multiple group)
    /// mean, so writing the atoms as drawn would give the wrong compound.
    Brackets(Export),
    /// An `.odchem` file could not be read.
    Package(package::Error),
    /// Reading the file stopped on an internal error (a panic in a parser, caught by
    /// [`guarded`]) rather than ending the app.
    ReaderFailed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::UnknownFormat => f.write_str(t!("io.error.unknown_format")),
            Error::Unreadable(format) => {
                f.write_str(&t!("io.error.unreadable", format = format.description()))
            }
            Error::Empty => f.write_str(t!("io.error.empty")),
            Error::ExportFailed(export) => {
                f.write_str(&t!("io.error.export_failed", format = export.description()))
            }
            Error::Structure3d(e) => write!(f, "{e}"),
            Error::Brackets(export) => {
                f.write_str(&t!("io.error.brackets", format = export.description()))
            }
            Error::Package(e) => write!(f, "{e}"),
            Error::ReaderFailed => f.write_str(t!("io.error.reader_failed")),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

/// A document as read from a file.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub molecule: Molecule,
    /// The file's object tree as CDX bytes, to merge the edited structures back into.
    pub original: Vec<u8>,
    /// The objects ChemDraw shows and the editor does not (a table, a spectrum, an embedded
    /// picture, …): kept but not shown. What has no appearance of its own (a reaction scheme,
    /// an annotation, …) is kept as well, and not counted.
    pub other_objects: usize,
    /// Whether the file carried the document as this app holds it, and whether that was used
    /// (see `io/cdx_ext.rs`): [`Loaded::note`] tells the user when it was there and was not.
    pub extended: Extended,
}

impl Loaded {
    /// What opening the file brought, for the status bar after 「… を開きました」: the arrows,
    /// texts and reaction tables that can be edited, and the objects that are kept but not
    /// shown. Empty when there are neither.
    pub fn summary(&self) -> String {
        let objects = &self.molecule.objects;
        let arrows = objects.iter().filter(|o| o.as_arrow().is_some()).count();
        let curly = objects.iter().filter(|o| o.as_curly().is_some()).count();
        let texts = objects.iter().filter(|o| o.as_text().is_some()).count();
        let tables = objects.iter().filter(|o| o.as_table().is_some()).count();
        let brackets = objects.iter().filter(|o| o.as_bracket().is_some()).count();
        let mut parts = Vec::new();
        if arrows > 0 {
            parts.push(tn!("io.summary.arrows", arrows));
        }
        if curly > 0 {
            parts.push(tn!("io.summary.curly_arrows", curly));
        }
        if texts > 0 {
            parts.push(tn!("io.summary.texts", texts));
        }
        if tables > 0 {
            parts.push(tn!("io.summary.tables", tables));
        }
        if brackets > 0 {
            parts.push(tn!("io.summary.brackets", brackets));
        }
        let shapes = self.molecule.page_shapes().count();
        if shapes > 0 {
            parts.push(tn!("io.summary.shapes", shapes));
        }
        let mut out = String::new();
        if !parts.is_empty() {
            out.push_str(&t!("io.summary.editable", items = join_list(&parts)));
        }
        if self.other_objects > 0 {
            if !out.is_empty() {
                out.push_str(t!("io.summary.sentence_separator"));
            }
            out.push_str(&tn!("io.summary.kept", self.other_objects));
        }
        // A structure ChemDraw turned in 3D: its atoms' depths are kept (and saved), so it can
        // be turned on with the 3D rotation tool.
        if self.molecule.has_depth() {
            if !out.is_empty() {
                out.push_str(t!("io.summary.sentence_separator"));
            }
            out.push_str(t!("io.summary.turned_3d"));
        }
        out
    }

    /// What to add to the status bar's "Opened …" (after [`Loaded::summary`]) when the file
    /// had this app's extended data and it was not used, so the drawing lost what only that
    /// held (see [`Extended::note`]), or when it has more named structures than are read,
    /// or labels in texts that another program changed; empty
    /// otherwise.
    pub fn note(&self) -> String {
        let mut note = self.extended.note().to_owned();
        let left_out = self.molecule.names_left_out();
        if left_out > 0 {
            note += &tn!("io.summary.names_left_out", left_out);
        }
        let lost = self.molecule.labels_lost();
        if lost > 0 {
            note += &tn!("io.summary.labels_lost", lost);
        }
        note
    }
}

/// `items` as one list in the current language: "a, b and c" in English, 「a・b・c」 in
/// Japanese.
pub(crate) fn join_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [init @ .., last] => format!(
            "{}{}{last}",
            init.join(t!("io.summary.list_separator")),
            t!("io.summary.list_last_separator")
        ),
    }
}

thread_local! {
    /// How many [`guarded`] calls this thread is inside.
    static GUARDS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Run `read`, the reading of a file or of the clipboard, turning a panic in it into
/// [`Error::ReaderFailed`].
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
pub fn guarded<T>(read: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            GUARDS.with(|g| g.set(g.get().saturating_sub(1)));
        }
    }
    GUARDS.with(|g| g.set(g.get() + 1));
    let _guard = Guard;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).unwrap_or(Err(Error::ReaderFailed))
}

/// Whether a panic on this thread now would be caught by [`guarded`], for the panic hook:
/// such a panic is a file that could not be read, not the app ending.
pub fn panic_is_caught() -> bool {
    GUARDS.with(|g| g.get() > 0)
}

/// Read a document from `path`, choosing the format by extension.
pub fn load(path: &Path) -> Result<Loaded, Error> {
    let format = Format::from_path(path).ok_or(Error::UnknownFormat)?;
    decode(format, &std::fs::read(path)?)
}

/// Read a document from the bytes of a file in `format`. A CDX or CDXML file this app wrote
/// gives back the molecule it was written from, losslessly, unless it was edited elsewhere since
/// (see `io/cdx_ext.rs`). Of a package, only its drawing (see [`package::decode`] for the rest).
pub fn decode(format: Format, bytes: &[u8]) -> Result<Loaded, Error> {
    let unreadable = || Error::Unreadable(format);
    let tree = match format {
        Format::Package => return Ok(package::decode(bytes)?.drawing),
        Format::Cdx => cdx_codec::parse(bytes),
        Format::Cdxml => cdxml_document(std::str::from_utf8(bytes).map_err(|_| unreadable())?),
    }
    .ok_or_else(unreadable)?;
    let original = match format {
        Format::Package => unreachable!("read above"),
        Format::Cdx => bytes.to_vec(),
        Format::Cdxml => cdx_codec::write(&tree),
    };
    let import = match format {
        Format::Cdx => read_cdx(&original),
        // Read from the XML itself rather than the re-encoded CDX: the same tree, but this is
        // the path chembuider-rs tests for CDXML.
        Format::Cdxml => read_cdxml(std::str::from_utf8(bytes).map_err(|_| unreadable())?),
        Format::Package => unreachable!("read above"),
    }
    .ok_or_else(unreadable)?;
    let (tagged, extended) = cdx_ext::tagged_molecule(&tree, &import.molecule);
    let molecule = match tagged {
        // The page's shapes (rectangles, symbols, …) are those of the file when the tag has none
        // of them (written before they could be edited) or others were made of them since.
        Some((mut molecule, shapes_hold)) => {
            if shapes_hold {
                molecule.take_charges_of(&import.molecule);
            } else {
                molecule.take_shapes_of(&import.molecule);
            }
            molecule
        }
        None => import.molecule,
    };
    Ok(Loaded {
        molecule,
        original,
        other_objects: import.other_objects,
        extended,
    })
}

/// Read the first structure of the 3D file at `path` (see [`crate::three_d::read`]).
pub fn load_3d(path: &Path) -> Result<Opened3d, Error> {
    let format = Format3d::from_path(path).ok_or(Error::UnknownFormat)?;
    if std::fs::metadata(path)?.len() > read_3d::MAX_FILE_BYTES {
        return Err(Error::Structure3d(read_3d::Error::FileTooLarge));
    }
    let bytes = std::fs::read(path)?;
    read_3d::read(format, &String::from_utf8_lossy(&bytes)).map_err(Error::Structure3d)
}

/// The file bytes of `mol` in `format`, merged into `original` (see [`Loaded::original`]) when
/// the document came from a file. A CDX or CDXML file carries `mol` itself in its
/// `ODC/Molecule` tag (see `io/cdx_ext.rs`); a package holds only the drawing then (see
/// [`package::encode`] for the rest).
pub fn encode(format: Format, mol: &Molecule, original: Option<&[u8]>) -> Result<Vec<u8>, Error> {
    if format == Format::Package {
        return package::encode(&package::Saving {
            molecule: mol,
            original,
            assembly: None,
            view: None,
            model3d: None,
            conformers: None,
            dimers: None,
            scan: None,
            unknown_parts: &[],
        });
    }
    let standard = match original {
        Some(original) => merge_into_cdx(original, mol),
        None => molecule_to_cdx_document(mol),
    };
    let mut doc = cdx_codec::parse(&standard).ok_or(Error::Unreadable(Format::Cdx))?;
    Ok(cdx_ext::write_tagged(format, &mut doc, mol))
}

/// Write `mol` to `path` in `format`; see [`encode`]. The file is replaced whole or not at all
/// (see [`write_atomically`]).
pub fn save(
    path: &Path,
    format: Format,
    mol: &Molecule,
    original: Option<&[u8]>,
) -> Result<(), Error> {
    write_atomically(path, &encode(format, mol, original)?)?;
    Ok(())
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

/// The bytes of `mol` exported as `export`, with the abbreviations and the style (the canvas's) of
/// `config`.
pub fn export(export: Export, mol: &Molecule, config: &Config) -> Result<Vec<u8>, Error> {
    // A picture of arrows and text alone is still a picture; the chemical formats need atoms.
    let empty = match export {
        #[cfg(windows)]
        Export::Png => mol.draws_nothing(),
        _ => mol.atoms.is_empty(),
    };
    if empty {
        return Err(Error::Empty);
    }
    match export {
        Export::Smiles => {
            let mut whole = ChemStructEditor::default();
            whole.config = config.clone();
            whole.molecule = mol.resolve_compounds().molecule.into_owned();
            // SMILES would write the atoms as drawn: a repeat unit's open ends as methyls, a
            // multiple group once. Wrong chemistry is worse than none.
            if whole.molecule.brackets().next().is_some() {
                return Err(Error::Brackets(export));
            }
            // An abbreviation is written as what it stands for, those inside it too; what has no
            // reading (R) as `[*]`.
            for _ in 0..=MAX_NESTING {
                let labels = whole.molecule.atoms.len();
                whole.expand_all_labels();
                if whole.molecule.atoms.len() == labels {
                    break;
                }
            }
            Ok(format!("{}\n", to_smiles(&whole.molecule)).into_bytes())
        }
        #[cfg(windows)]
        Export::Png => chembuider_rs::molecule::image::molecule_to_png_styled(mol, &config.style)
            .ok_or(Error::ExportFailed(export)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ethanol() -> Molecule {
        let mut mol = Molecule::default();
        let c1 = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let c2 = mol.add_atom("C".to_owned(), [1.3, 0.75], 0);
        let o = mol.add_atom("O".to_owned(), [2.6, 0.0], 0);
        mol.add_bond(c1, c2, chembuider_rs::BondOrder::Single);
        mol.add_bond(c2, o, chembuider_rs::BondOrder::Single);
        mol
    }

    /// SMILES would write a bracketed drawing's atoms as drawn — wrong chemistry — so it
    /// refuses it; the ChemDraw formats keep the brackets.
    #[test]
    fn brackets_are_not_exported_to_smiles() {
        let mut mol = ethanol();
        let middle = mol.atoms[1].id;
        mol.add_bracket(&[middle].into(), chembuider_rs::molecule::BracketUsage::Sru);
        let err = super::export(Export::Smiles, &mol, &Config::default()).unwrap_err();
        assert!(matches!(err, Error::Brackets(Export::Smiles)));
        assert!(err.to_string().contains("bracket"));
        for format in [Format::Cdx, Format::Cdxml] {
            let bytes = encode(format, &mol, None).unwrap();
            let back = match format {
                Format::Cdx => chembuider_rs::molecule::cdx::read_cdx(&bytes),
                _ => chembuider_rs::molecule::cdx::read_cdxml(std::str::from_utf8(&bytes).unwrap()),
            }
            .unwrap();
            assert_eq!(back.molecule.brackets().count(), 1, "{format:?}");
            assert_eq!(back.other_objects, 0, "{format:?}: not a hidden object");
        }
    }

    #[test]
    fn format_follows_the_extension_in_any_case() {
        assert_eq!(Format::from_path(Path::new("a/b.CDX")), Some(Format::Cdx));
        assert_eq!(Format::from_path(Path::new("b.cdxml")), Some(Format::Cdxml));
        assert_eq!(
            Format::from_path(Path::new("b.ODCHEM")),
            Some(Format::Package)
        );
        assert_eq!(Format::from_path(Path::new("b.mol")), None);
        assert_eq!(Format::from_path(Path::new("cdx")), None);
    }

    #[test]
    fn kind_routes_documents_and_3d_structures() {
        assert_eq!(
            Kind::from_path(Path::new("a.CDXML")),
            Some(Kind::Document(Format::Cdxml))
        );
        assert_eq!(
            Kind::from_path(Path::new("a.odchem")),
            Some(Kind::Document(Format::Package))
        );
        assert_eq!(
            Kind::from_path(Path::new("a.pdb")),
            Some(Kind::Structure3d(Format3d::Pdb))
        );
        assert_eq!(
            Kind::from_path(Path::new("a.sdf")),
            Some(Kind::Structure3d(Format3d::Sdf))
        );
        assert_eq!(Kind::from_path(Path::new("a.png")), None);
    }

    #[test]
    fn a_new_structure_survives_both_formats() {
        let mol = ethanol();
        for format in Format::ALL {
            let bytes = encode(format, &mol, None).unwrap();
            let back = decode(format, &bytes).unwrap();
            assert_eq!(back.molecule.atoms.len(), 3, "{format:?}");
            assert_eq!(back.molecule.bonds.len(), 2, "{format:?}");
            assert_eq!(back.other_objects, 0, "{format:?}");
        }
    }

    #[test]
    fn drawn_arrows_and_text_survive_both_formats() {
        let mut mol = ethanol();
        mol.add_arrow(
            [4.0, 0.0],
            [8.5, 0.0],
            chembuider_rs::molecule::ArrowKind::Reaction,
        );
        mol.add_arrow(
            [4.0, 2.0],
            [8.5, 2.0],
            chembuider_rs::molecule::ArrowKind::Equilibrium,
        );
        mol.add_text([4.5, -0.6], "H_2SO_4\nreflux");
        for format in Format::ALL {
            let bytes = encode(format, &mol, None).unwrap();
            let back = decode(format, &bytes).unwrap();
            assert_eq!(back.molecule.objects.len(), 3, "{format:?}");
            assert_eq!(back.other_objects, 0, "{format:?}");
            let text = back.molecule.objects[2].as_text().unwrap();
            assert_eq!(text.text, "H_2SO_4\nreflux", "{format:?}");
            assert_eq!(back.summary(), "2 arrows and 1 text can be edited");
        }
    }

    #[test]
    fn the_summary_names_what_is_editable_and_what_is_kept() {
        let loaded = Loaded {
            molecule: ethanol(),
            original: Vec::new(),
            other_objects: 2,
            extended: Extended::Absent,
        };
        assert_eq!(
            loaded.summary(),
            "2 hidden objects will be kept when saving"
        );
        let plain = Loaded {
            other_objects: 0,
            ..loaded
        };
        assert_eq!(plain.summary(), "");
    }

    /// ChemDraw's own reaction table (its 「Reaction Analysis」 grid) opens as an editable
    /// table, not as a hidden object, and both formats keep it. The reaction scheme beside it
    /// has no appearance, so it is no hidden object either.
    #[test]
    fn a_chemdraw_reaction_table_is_editable_and_kept() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/ReactionAnalysis.cdx");
        let loaded = load(&path).unwrap();
        assert_eq!(
            loaded.summary(),
            "1 arrow and 1 reaction table can be edited"
        );
        {
            let _lang = crate::i18n::ScopedLanguage::new(crate::i18n::Lang::Ja);
            assert_eq!(loaded.summary(), "矢印 1 本・反応表 1 個を編集できます");
        }
        for format in Format::ALL {
            let bytes = encode(format, &loaded.molecule, Some(&loaded.original)).unwrap();
            let back = decode(format, &bytes).unwrap();
            let tables: Vec<_> = back
                .molecule
                .objects
                .iter()
                .filter_map(|o| o.as_table())
                .collect();
            assert_eq!(tables.len(), 1, "{format:?}");
            assert!(tables[0].reactants[0].limiting, "{format:?}");
            assert_eq!(back.other_objects, 0, "{format:?}");
        }
    }

    /// A rectangle and an oval drawn in ChemDraw show, are kept by every format (also beside
    /// this app's own form of the drawing), and are a picture of their own; a table cannot be
    /// drawn, and is said to be hidden.
    #[test]
    fn shapes_show_and_are_kept_and_only_what_cannot_be_drawn_is_hidden() {
        let xml = |rest: &str| {
            format!(
                r#"<?xml version="1.0" encoding="UTF-8" ?><CDXML><page id="1">
<graphic id="2" BoundingBox="40 40 90 70" Z="1" GraphicType="Rectangle" RectangleType="Plain"/>
<graphic id="3" BoundingBox="130 55 110 55" Z="2" GraphicType="Oval" OvalType="Circle Filled"/>
{rest}</page></CDXML>"#
            )
        };
        let loaded = decode(Format::Cdxml, xml("").as_bytes()).unwrap();
        assert_eq!(loaded.summary(), "2 shapes and symbols can be edited");
        assert!(!loaded.molecule.draws_nothing());
        #[cfg(windows)]
        assert!(export(Export::Png, &loaded.molecule, &Config::default()).is_ok());

        // With something drawn beside them, so the app's own form of the drawing is there too.
        let mut mol = loaded.molecule.clone();
        mol.add_atom("N".to_owned(), [20.0, 6.0], 0);
        for format in Format::ALL {
            let bytes = encode(format, &mol, Some(&loaded.original)).unwrap();
            let back = decode(format, &bytes).unwrap();
            assert_eq!(back.molecule.atoms.len(), 1, "{format:?}");
            assert_eq!(back.other_objects, 0, "{format:?}");
            let mut alone = back.molecule.clone();
            let ids: Vec<u32> = alone.atoms.iter().map(|a| a.id).collect();
            ids.into_iter().for_each(|id| alone.remove_atom(id));
            assert_eq!(alone.page_shapes().count(), 2, "{format:?}: the shapes");
        }

        let table = xml(r#"<table id="4" BoundingBox="150 40 200 90"/>"#);
        let loaded = decode(Format::Cdxml, table.as_bytes()).unwrap();
        assert!(
            loaded
                .summary()
                .ends_with("1 hidden object will be kept when saving")
        );
    }

    /// What is drawn with the Shape tool comes back from every format as it was, and a second
    /// save doubles nothing.
    #[test]
    fn shapes_drawn_here_come_back() {
        use chembuider_rs::molecule::{PageObject, PageShape};
        let mut mol = ethanol();
        for (k, kind) in crate::ui::page_objects::Group::ALL
            .into_iter()
            .flat_map(|g| g.kinds())
            .enumerate()
        {
            let at = [10.0 + 6.0 * (k % 8) as f32, 12.0 + 7.0 * (k / 8) as f32];
            let mut shape = PageShape::new(kind, at, [at[0] + 3.0, at[1] + 2.0], &mol);
            shape.set_over(k % 5 == 0);
            mol.push_object(PageObject::Shape(shape));
            if k == 20 {
                mol.add_text([5.0, 5.0], "between them");
            }
        }
        for format in Format::ALL {
            let bytes = encode(format, &mol, None).unwrap();
            let back = decode(format, &bytes).unwrap();
            assert_eq!(back.extended, Extended::Used, "{format:?}");
            assert_eq!(back.molecule, mol, "{format:?}");
            let again = encode(format, &back.molecule, Some(&back.original)).unwrap();
            let back = decode(format, &again).unwrap();
            assert_eq!(back.molecule, mol, "{format:?} saved again");
        }
    }

    /// Of a file whose shapes were edited in ChemDraw since, the shapes are the file's and the
    /// rest is what was saved here; so of one written before shapes could be edited.
    #[test]
    fn shapes_edited_elsewhere_are_taken_from_the_file() {
        use chembuider_rs::molecule::{PageObject, PageShape, ShapeKind};
        let mut mol = ethanol();
        mol.name = "kept".to_owned();
        for x in [10.0, 20.0] {
            let circle = PageShape::new(ShapeKind::Circle, [x, 10.0], [x + 3.0, 13.0], &mol);
            mol.push_object(PageObject::Shape(circle));
        }
        let xml = String::from_utf8(encode(Format::Cdxml, &mol, None).unwrap()).unwrap();
        // One circle taken away.
        let from = xml.find("<graphic").unwrap();
        let to = from + xml[from..].find("/>").unwrap() + 2;
        let edited = format!("{}{}", &xml[..from], &xml[to..]);
        let back = decode(Format::Cdxml, edited.as_bytes()).unwrap();
        assert_eq!(back.extended, Extended::Used);
        assert_eq!(back.molecule.name, "kept");
        assert_eq!(back.molecule.page_shapes().count(), 1);
        // The tag as earlier versions wrote it, saying nothing of shapes.
        let start = xml.find("%22shapes%22").or(xml.find("&quot;shapes&quot;"));
        let start = start.expect("the tag says what the shapes were");
        let older = format!(
            "{}{}",
            &xml[..start],
            xml[start..].replacen("shapes", "sh4pes", 1)
        );
        let back = decode(Format::Cdxml, older.as_bytes()).unwrap();
        assert_eq!(back.extended, Extended::Used);
        assert_eq!(back.molecule.page_shapes().count(), 2);
    }

    #[test]
    fn a_panic_while_reading_is_an_error_not_the_end_of_the_app() {
        assert!(!panic_is_caught());
        let result: Result<(), Error> = guarded(|| {
            assert!(panic_is_caught());
            panic!("a parser met something it did not expect")
        });
        assert!(matches!(result, Err(Error::ReaderFailed)));
        assert!(!result.unwrap_err().to_string().is_empty());
        // The guard is gone again, and what does not panic passes through as it is.
        assert!(!panic_is_caught());
        assert_eq!(guarded(|| Ok(2)).unwrap(), 2);
        assert!(matches!(
            guarded::<()>(|| Err(Error::UnknownFormat)),
            Err(Error::UnknownFormat)
        ));
    }

    #[test]
    fn garbage_is_reported_not_read() {
        assert!(matches!(
            decode(Format::Cdx, b"not a cdx"),
            Err(Error::Unreadable(Format::Cdx))
        ));
        assert!(matches!(
            decode(Format::Cdxml, b"<html/>"),
            Err(Error::Unreadable(Format::Cdxml))
        ));
    }

    #[test]
    fn nothing_drawn_exports_nothing() {
        assert!(matches!(
            export(Export::Smiles, &Molecule::default(), &Config::default()),
            Err(Error::Empty)
        ));
        let smiles =
            String::from_utf8(export(Export::Smiles, &ethanol(), &Config::default()).unwrap())
                .unwrap();
        assert_eq!(smiles.trim(), "CCO");
    }

    /// The exported PNG is drawn in the style it is given (the canvas's), not the default one.
    #[cfg(windows)]
    #[test]
    fn the_png_is_drawn_in_the_canvas_style() {
        use chembuider_rs::config::StyleConfig;
        let wide = StyleConfig {
            bond_width: StyleConfig::default().bond_width * 3.0,
            ..StyleConfig::default()
        };
        let png = |style: &StyleConfig| {
            let config = Config {
                style: style.clone(),
                ..Config::default()
            };
            export(Export::Png, &ethanol(), &config).unwrap()
        };
        assert_ne!(png(&wide), png(&StyleConfig::default()));
    }

    #[test]
    fn a_failed_save_leaves_the_file_that_was_there() {
        let dir = std::env::temp_dir().join(format!("odc-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("kept.odchem");
        std::fs::write(&path, b"before").unwrap();
        // Saving into a directory that is not there fails before anything is written.
        let missing = dir.join("no such dir").join("kept.odchem");
        assert!(write_atomically(&missing, b"after").is_err());
        // Saving over a directory fails at the rename: the old one stays, and no temporary
        // file is left behind.
        let blocked = dir.join("blocked.odchem");
        std::fs::create_dir_all(blocked.join("inside")).unwrap();
        assert!(write_atomically(&blocked, b"after").is_err());
        assert!(blocked.join("inside").is_dir());
        assert_eq!(std::fs::read(&path).unwrap(), b"before");
        // A save that works replaces the file whole.
        write_atomically(&path, b"after").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"after");
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(left.iter().all(|n| !n.starts_with(TEMP_PREFIX)), "{left:?}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
