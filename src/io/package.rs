//! The app's own document file, `.odchem`: everything a document's tab shows, so opening it
//! brings back what was on screen.
//!
//! The file is a ZIP archive of parts, each in a format of its own that other tools can read
//! once it is taken out:
//!
//! | Part | Holds | Written by |
//! |---|---|---|
//! | `manifest.json` | the format's name and version, the app's version, the parts | [`Manifest`] |
//! | `drawing.cdxml` | the drawing, with the ChemDraw objects the editor cannot show | [`super::encode`] (CDXML) |
//! | `assembly.odasm` | the assembly, when there is one | [`crate::assembly::file::to_string`] |
//! | `view.json` | the 2D view's zoom and pan, the view shown (2D, 3D, 集合体), the 3D camera | [`View`] |
//! | `model3d/model.mol` | the 3D model, when there is one: its molfile | [`crate::three_d::Model3d::molfile`] |
//! | `model3d/meta.json` | the rest of the 3D model and what it was made from | [`Saved3d::meta_json`] |
//! | `conformers/conformers.sdf` | the last conformer search's conformers, when it has ended | [`SavedConformers::to_sdf`] |
//! | `conformers/meta.json` | that search, all of it, as the app reads it back | [`SavedConformers::meta_json`] |
//! | `dimers/dimers.sdf` | the last dimer search's dimers, when it has ended | [`SavedDimers::to_sdf`] |
//! | `dimers/meta.json` | that search, all of it, as the app reads it back | [`SavedDimers::meta_json`] |
//! | `scan/scan.json` | the last parameter scan, when it has ended: its grid, energies, relaxed structures and what was scanned | [`SavedScan::to_json`] |
//!
//! `drawing.cdxml` is exactly the CDXML that saving as CDXML writes, so ChemDraw opens it.
//! `model3d/model.mol` is an MDL molfile and `conformers/conformers.sdf` an SD file, which any
//! chemistry program reads.
//!
//! A part every package has, or one that cannot be made again (the assembly, the 3D model),
//! that cannot be read fails the whole file: opened without it, the next save would lose it. A
//! calculation's results can be: one whose part cannot be read is left out and said to be
//! (see [`Package::unread`]), and the rest of the document opens.
//!
//! A part this version does not know, which a later version wrote, is kept as it is
//! ([`Package::unknown_parts`]): the document carries it, and saving writes it back unchanged,
//! so opening a later version's file here and saving it does not lose what that version added.
//!
//! [`Writer`] and [`Reader`] handle the archive and the manifest; [`encode`] and [`decode`]
//! turn a [`Saving`] into bytes and the bytes into a [`Package`]. A new kind of content is a
//! new part: a name in [`part`] (and in [`part::KNOWN`]), a field in both, a few lines in
//! each. The manifest's [`VERSION`] goes up only when a file of the new kind would be misread
//! by this version (an unknown part is carried along unread), as
//! [`crate::assembly::file::VERSION`] does for `.odasm`.

use std::fmt;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use chembuider_rs::Molecule;
use serde::{Deserialize, Serialize};

use super::{Format, Loaded};
use crate::assembly::Design;
use crate::conformer::SavedConformers;
use crate::dimer::SavedDimers;
use crate::scan::SavedScan;
use crate::three_d::Saved3d;
use crate::ui::ViewMode;
use crate::ui::viewport3d::CameraState;

/// The file extension.
pub const EXTENSION: &str = "odchem";

/// What `manifest.json`'s `format` says, telling the app's documents from other ZIP files.
pub const FORMAT_NAME: &str = "open-draw-chemistry";

/// The newest version read; files of a newer version are refused.
pub const VERSION: u32 = 1;

/// The largest part read, uncompressed: far above any drawing, and a limit on what a damaged
/// or hostile file can make the app allocate.
const MAX_PART_BYTES: u64 = 256 * 1024 * 1024;

/// The most unknown parts a package keeps (see [`Package::unknown_parts`]): far more than a
/// later version would add, and a limit on what a damaged or hostile file can make the app hold.
const MAX_UNKNOWN_PARTS: usize = 1024;

/// The most bytes, uncompressed, of all the unknown parts a package keeps together.
const MAX_UNKNOWN_BYTES: u64 = MAX_PART_BYTES;

/// The names of the parts in the archive.
pub mod part {
    pub const MANIFEST: &str = "manifest.json";
    pub const DRAWING: &str = "drawing.cdxml";
    pub const ASSEMBLY: &str = "assembly.odasm";
    pub const VIEW: &str = "view.json";
    /// The 3D model's molfile; written with [`MODEL3D_META`] or not at all.
    pub const MODEL3D: &str = "model3d/model.mol";
    pub const MODEL3D_META: &str = "model3d/meta.json";
    /// The conformers as an SD file, for other programs; written with [`CONFORMERS_META`],
    /// which is what is read back.
    pub const CONFORMERS: &str = "conformers/conformers.sdf";
    pub const CONFORMERS_META: &str = "conformers/meta.json";
    /// The dimers as an SD file, for other programs; written with [`DIMERS_META`], which is
    /// what is read back.
    pub const DIMERS: &str = "dimers/dimers.sdf";
    pub const DIMERS_META: &str = "dimers/meta.json";
    pub const SCAN: &str = "scan/scan.json";

    /// Every part this version reads or writes: any other is an unknown part, which a later
    /// version wrote (see [`super::Package::unknown_parts`]).
    pub const KNOWN: [&str; 11] = [
        MANIFEST,
        DRAWING,
        ASSEMBLY,
        VIEW,
        MODEL3D,
        MODEL3D_META,
        CONFORMERS,
        CONFORMERS_META,
        DIMERS,
        DIMERS_META,
        SCAN,
    ];
}

/// Why a file could not be read as a package.
#[derive(Debug)]
pub enum Error {
    /// The bytes are not a ZIP archive.
    NotZip,
    /// The archive is damaged: a part could not be unpacked.
    Damaged(String),
    /// There is no `manifest.json`: a ZIP file, but not the app's.
    NoManifest,
    /// `manifest.json` is not the app's manifest.
    BadManifest(String),
    /// Written by a newer version of the app: the manifest's version, and the app's.
    Newer { version: u32, app_version: String },
    /// A part every package has is not there.
    MissingPart(&'static str),
    /// A part is there but cannot be read.
    BadPart { part: &'static str, detail: String },
    /// A part is larger than [`MAX_PART_BYTES`].
    TooLarge(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotZip => f.write_str(t!("io.package.not_zip")),
            Error::Damaged(detail) => f.write_str(&t!("io.package.damaged", detail = detail)),
            Error::NoManifest => f.write_str(t!("io.package.no_manifest")),
            Error::BadManifest(detail) => {
                f.write_str(&t!("io.package.bad_manifest", detail = detail))
            }
            Error::Newer {
                version,
                app_version,
            } => f.write_str(&t!(
                "io.package.newer",
                app = app_version,
                version = version,
                supported = VERSION
            )),
            Error::MissingPart(part) => f.write_str(&t!("io.package.missing_part", part = part)),
            Error::BadPart { part, detail } => {
                f.write_str(&t!("io.package.bad_part", part = part, detail = detail))
            }
            Error::TooLarge(part) => f.write_str(&t!("io.package.too_large", part = part)),
        }
    }
}

impl std::error::Error for Error {}

impl From<Error> for super::Error {
    fn from(e: Error) -> Self {
        super::Error::Package(e)
    }
}

/// `manifest.json`: what the file is and what is in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// Always [`FORMAT_NAME`].
    pub format: String,
    /// The format's version (see [`VERSION`]).
    pub version: u32,
    /// The version of the app that wrote the file, for the message when it is newer.
    #[serde(default)]
    pub app_version: String,
    /// The parts in the archive, the manifest aside, in the order written.
    #[serde(default)]
    pub parts: Vec<String>,
}

/// `view.json`: how the document was shown. `#[serde(default)]` so later versions can add to
/// it (the 3D view's camera, the assembly's selection) and earlier files still read.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    /// The 2D editor's zoom ([`chembuider_rs::ChemStructEditor::zoom`]).
    pub zoom: f32,
    /// The 2D editor's pan, in points ([`chembuider_rs::ChemStructEditor::pan`]).
    pub pan: [f32; 2],
    /// The 2D view was still the automatic fit of an opened drawing, not the user's: `zoom`
    /// and `pan` are not used, and the drawing is fitted to the canvas as any opened drawing is.
    pub fit: bool,
    /// The view that was shown: the drawing, the 3D model or the assembly.
    pub mode: ViewMode,
    /// Where the 3D view's camera was when it last showed the model; `None` frames the model
    /// as a newly shown one is. One that cannot be read is left out, the rest of the view kept.
    #[serde(deserialize_with = "crate::serde_compat::or_none")]
    pub camera3d: Option<CameraState>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: [0.0, 0.0],
            fit: false,
            mode: ViewMode::TwoD,
            camera3d: None,
        }
    }
}

impl View {
    /// The 3D camera, when it can be used (see [`CameraState::is_usable`]).
    pub fn camera3d(&self) -> Option<CameraState> {
        self.camera3d.filter(CameraState::is_usable)
    }

    /// The 2D view's zoom and pan, when they can be used: not those of a view that was the
    /// automatic fit ([`View::fit`]), nor a damaged file's (the drawing is then fitted to the
    /// canvas as any opened drawing is).
    pub fn zoom_and_pan(&self) -> Option<(f32, egui::Vec2)> {
        use chembuider_rs::widget::view::{MAX_ZOOM, MIN_ZOOM};
        let usable = !self.fit
            && self.zoom.is_finite()
            && (MIN_ZOOM..=MAX_ZOOM).contains(&self.zoom)
            && self.pan.iter().all(|p| p.is_finite());
        usable.then(|| (self.zoom, egui::vec2(self.pan[0], self.pan[1])))
    }
}

/// What a document saves into a package (see [`encode`]).
#[derive(Debug, Clone)]
pub struct Saving<'a> {
    /// The drawing.
    pub molecule: &'a Molecule,
    /// The opened file's object tree as CDX bytes, to merge the drawing into (see
    /// [`super::Loaded::original`]).
    pub original: Option<&'a [u8]>,
    /// The assembly; `None` or an empty design writes no `assembly.odasm`.
    pub assembly: Option<&'a Design>,
    pub view: Option<View>,
    /// The 3D model, made against [`Saving::molecule`] (see [`Saved3d::rebase`]); `None`
    /// writes no `model3d/` parts.
    pub model3d: Option<Saved3d>,
    /// The last conformer search, when it has ended; `None` writes no `conformers/` parts.
    pub conformers: Option<SavedConformers>,
    /// The last dimer search, when it has ended; `None` writes no `dimers/` parts.
    pub dimers: Option<SavedDimers>,
    /// The last parameter scan, when it has ended; `None` writes no `scan/` part.
    pub scan: Option<SavedScan>,
    /// The parts a later version wrote that the document was opened with, written back as
    /// they were read (see [`Package::unknown_parts`]).
    pub unknown_parts: &'a [UnknownPart],
}

/// What a package holds (see [`decode`]).
#[derive(Debug, Clone)]
pub struct Package {
    /// The drawing, read as its CDXML is.
    pub drawing: Loaded,
    /// The assembly; an empty design when the file has none.
    pub assembly: Design,
    /// How the document was shown; `None` when the file does not say.
    pub view: Option<View>,
    /// The 3D model; `None` when the file has none.
    pub model3d: Option<Saved3d>,
    /// The last conformer search; `None` when the file has none, or it could not be read.
    pub conformers: Option<SavedConformers>,
    /// The last dimer search; `None` when the file has none, or it could not be read.
    pub dimers: Option<SavedDimers>,
    /// The last parameter scan; `None` when the file has none, or it could not be read.
    pub scan: Option<SavedScan>,
    /// The results in the file that could not be read and were left out.
    pub unread: Vec<Unread>,
    /// The parts this version does not know (not in [`part::KNOWN`]), which a later version
    /// wrote: not read, but kept byte for byte, in the order the archive has them, for saving
    /// to write back (see [`Saving::unknown_parts`]). They are written back as they are even
    /// when the document has changed since, so a later version reading one must check it still
    /// fits what it goes with. At most [`MAX_UNKNOWN_PARTS`] of them, of at most
    /// [`MAX_UNKNOWN_BYTES`] together: those past that are left out and said to be
    /// ([`Unread::UnknownParts`]).
    pub unknown_parts: Vec<UnknownPart>,
    /// The manifest as read.
    pub manifest: Manifest,
}

/// A part of a package that this version does not know: its name in the archive and its bytes,
/// uncompressed, as they were read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownPart {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// What of a package could not be read: a calculation's results (the rest of the document
/// opens without them, and they can be computed again), or what of its 3D model a later
/// version wrote that this one cannot use. The status bar says so.
#[derive(Debug, Clone, PartialEq)]
pub enum Unread {
    /// The conformer search, and why.
    Conformers(String),
    /// The dimer search, and why.
    Dimers(String),
    /// The parameter scan, and why.
    Scan(String),
    /// How many parts a later version wrote were left out, over the limits of what is kept
    /// (see [`Package::unknown_parts`]): saving the document does not write them.
    UnknownParts(usize),
    /// How many of the 3D model's restraints, dihedral interactions and segments, and its
    /// fixed atom, were left out: of a kind or with values (a periodicity, an atom) this
    /// version does not have, as a later version may write them (see [`Saved3d::from_parts`]).
    /// Saving the document does not write them.
    Model3d(usize),
}

impl Unread {
    /// What to add to the status bar's "Opened …".
    pub fn note(&self) -> String {
        match self {
            Unread::Conformers(detail) => t!("io.package.unread_conformers", detail = detail),
            Unread::Dimers(detail) => t!("io.package.unread_dimers", detail = detail),
            Unread::Scan(detail) => t!("io.package.unread_scan", detail = detail),
            Unread::UnknownParts(count) => tn!("io.package.unread_unknown_parts", *count),
            Unread::Model3d(count) => tn!("io.package.unread_model3d", *count),
        }
    }
}

/// Builds a package: the parts, then the manifest listing them.
#[derive(Debug, Default)]
pub struct Writer {
    parts: Vec<(String, Vec<u8>)>,
}

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add the part `name` holding `bytes`. A name added twice keeps the last bytes.
    pub fn add(&mut self, name: &str, bytes: impl Into<Vec<u8>>) -> &mut Self {
        let bytes = bytes.into();
        match self.parts.iter_mut().find(|(n, _)| n == name) {
            Some(part) => part.1 = bytes,
            None => self.parts.push((name.to_owned(), bytes)),
        }
        self
    }

    /// The archive: `manifest.json` first, then the parts in the order added. The entries'
    /// dates are all the same (the ZIP epoch), so the same document gives the same bytes.
    pub fn finish(self) -> Result<Vec<u8>, super::Error> {
        let manifest = Manifest {
            format: FORMAT_NAME.to_owned(),
            version: VERSION,
            app_version: crate::APP_VERSION.to_owned(),
            parts: self.parts.iter().map(|(n, _)| n.clone()).collect(),
        };
        let manifest = serde_json::to_vec_pretty(&manifest).expect("a manifest always serialises");
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let zip_error = |e: zip::result::ZipError| super::Error::Io(std::io::Error::other(e));
        for (name, bytes) in std::iter::once((part::MANIFEST, &manifest))
            .chain(self.parts.iter().map(|(n, b)| (n.as_str(), b)))
        {
            zip.start_file(name, options).map_err(zip_error)?;
            zip.write_all(bytes)?;
        }
        Ok(zip.finish().map_err(zip_error)?.into_inner())
    }
}

/// An opened package: its manifest, checked, and its parts to read.
pub struct Reader {
    manifest: Manifest,
    archive: zip::ZipArchive<Cursor<Vec<u8>>>,
}

impl Reader {
    /// Open the archive `bytes` and check its manifest: the app's format, and a version this
    /// app reads.
    pub fn new(bytes: Vec<u8>) -> Result<Self, Error> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| Error::NotZip)?;
        let manifest = read_part(&mut archive, part::MANIFEST)?.ok_or(Error::NoManifest)?;
        let manifest: Manifest =
            serde_json::from_slice(&manifest).map_err(|e| Error::BadManifest(e.to_string()))?;
        if manifest.format != FORMAT_NAME {
            return Err(Error::BadManifest(t!(
                "io.package.other_format",
                format = manifest.format
            )));
        }
        if manifest.version > VERSION {
            return Err(Error::Newer {
                version: manifest.version,
                app_version: manifest.app_version,
            });
        }
        Ok(Self { manifest, archive })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The bytes of the part `name`; `None` when the archive has none.
    pub fn part(&mut self, name: &str) -> Result<Option<Vec<u8>>, Error> {
        read_part(&mut self.archive, name)
    }

    /// Whether the archive has the part `name`.
    pub fn has(&self, name: &str) -> bool {
        self.archive.index_for_name(name).is_some()
    }

    /// The parts not in [`part::KNOWN`], in the order the archive has them (directories, which
    /// hold nothing, and names that are not UTF-8 aside), each read as [`Reader::part`] reads
    /// one. Past [`MAX_UNKNOWN_PARTS`] or [`MAX_UNKNOWN_BYTES`], the rest are left out and
    /// counted in `unread` ([`Unread::UnknownParts`]); a part that cannot be unpacked fails
    /// the file, as a known one does.
    pub fn unknown_parts(&mut self, unread: &mut Vec<Unread>) -> Result<Vec<UnknownPart>, Error> {
        let names: Vec<String> = self
            .archive
            .file_names()
            .filter_map(Result::ok)
            .filter(|name| !name.ends_with('/') && !part::KNOWN.contains(&name.as_ref()))
            .map(String::from)
            .collect();
        let mut kept = Vec::new();
        let mut bytes_kept = 0u64;
        let mut left_out = 0;
        for name in names {
            let size = match self.archive.by_name(&name) {
                Ok(file) => file.size(),
                Err(e) => return Err(Error::Damaged(e.to_string())),
            };
            if kept.len() >= MAX_UNKNOWN_PARTS || bytes_kept + size > MAX_UNKNOWN_BYTES {
                left_out += 1;
                continue;
            }
            let Some(bytes) = self.part(&name)? else {
                continue;
            };
            // The size in the header could be a lie: count what was read.
            let total = bytes_kept + bytes.len() as u64;
            if total > MAX_UNKNOWN_BYTES {
                left_out += 1;
                continue;
            }
            bytes_kept = total;
            kept.push(UnknownPart { name, bytes });
        }
        if left_out > 0 {
            unread.push(Unread::UnknownParts(left_out));
        }
        Ok(kept)
    }

    /// The part `name` as text; `None` when the archive has none.
    pub fn text(&mut self, name: &'static str) -> Result<Option<String>, Error> {
        self.part(name)?
            .map(|bytes| {
                String::from_utf8(bytes).map_err(|e| Error::BadPart {
                    part: name,
                    detail: e.to_string(),
                })
            })
            .transpose()
    }
}

/// The bytes of the entry `name`, at most [`MAX_PART_BYTES`] of them.
fn read_part(
    archive: &mut zip::ZipArchive<Cursor<Vec<u8>>>,
    name: &str,
) -> Result<Option<Vec<u8>>, Error> {
    let mut file = match archive.by_name(name) {
        Ok(file) => file,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(Error::Damaged(e.to_string())),
    };
    if file.size() > MAX_PART_BYTES {
        return Err(Error::TooLarge(name.to_owned()));
    }
    let mut bytes = Vec::with_capacity(file.size() as usize);
    // The size in the header could be a lie: read no more than the limit either way.
    (&mut file)
        .take(MAX_PART_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| Error::Damaged(e.to_string()))?;
    if bytes.len() as u64 > MAX_PART_BYTES {
        return Err(Error::TooLarge(name.to_owned()));
    }
    Ok(Some(bytes))
}

/// The bytes of a package holding `saving`.
pub fn encode(saving: &Saving) -> Result<Vec<u8>, super::Error> {
    let mut writer = Writer::new();
    let drawing = super::encode(Format::Cdxml, saving.molecule, saving.original)?;
    // The model names atoms of the drawing: those of the drawing as it will be read back,
    // which the extended CDXML makes the drawing itself (see `Saved3d::rebase`).
    let model3d = match &saving.model3d {
        Some(saved) => {
            let reread = super::decode(Format::Cdxml, &drawing)?;
            let mut saved = saved.clone();
            saved.rebase(saving.molecule, &reread.molecule);
            Some(saved)
        }
        None => None,
    };
    writer.add(part::DRAWING, drawing);
    if let Some(design) = saving.assembly.filter(|d| **d != Design::default()) {
        writer.add(part::ASSEMBLY, crate::assembly::file::to_string(design));
    }
    if let Some(view) = &saving.view {
        writer.add(
            part::VIEW,
            serde_json::to_vec_pretty(view).expect("a view always serialises"),
        );
    }
    if let Some(saved) = &model3d {
        writer.add(part::MODEL3D, saved.model.molfile());
        writer.add(part::MODEL3D_META, saved.meta_json());
    }
    if let Some(saved) = &saving.conformers {
        writer.add(part::CONFORMERS, saved.to_sdf());
        writer.add(part::CONFORMERS_META, saved.meta_json());
    }
    if let Some(saved) = &saving.dimers {
        writer.add(part::DIMERS, saved.to_sdf());
        writer.add(part::DIMERS_META, saved.meta_json());
    }
    if let Some(saved) = &saving.scan {
        writer.add(part::SCAN, saved.to_json());
    }
    for unknown in saving.unknown_parts {
        // Never one of the parts written above: those are known.
        if !part::KNOWN.contains(&unknown.name.as_str()) {
            writer.add(&unknown.name, unknown.bytes.as_slice());
        }
    }
    writer.finish()
}

/// The package in `bytes`.
pub fn decode(bytes: &[u8]) -> Result<Package, super::Error> {
    let mut reader = Reader::new(bytes.to_vec())?;
    let drawing = reader
        .part(part::DRAWING)?
        .ok_or(Error::MissingPart(part::DRAWING))?;
    let drawing = super::decode(Format::Cdxml, &drawing).map_err(|e| Error::BadPart {
        part: part::DRAWING,
        detail: e.to_string(),
    })?;
    // An assembly that cannot be read fails the whole file: opening without it and saving
    // would lose it.
    let mut assembly = match reader.text(part::ASSEMBLY)? {
        Some(text) => crate::assembly::file::from_str(&text).map_err(|e| Error::BadPart {
            part: part::ASSEMBLY,
            detail: e.to_string(),
        })?,
        None => Design::default(),
    };
    // The view only says how things were shown: a damaged one is left out rather than
    // keeping the document from opening.
    let view = reader
        .part(part::VIEW)?
        .and_then(|bytes| serde_json::from_slice::<View>(&bytes).ok());
    // A 3D model that cannot be read fails the whole file, as the assembly does: opened
    // without it, the next save would lose it (and its hand edits, which cannot be made
    // again from the drawing). What of its hand edits a later version wrote that this one
    // cannot use is left out, saying so.
    let mut unread = Vec::new();
    let model3d = match (
        reader.text(part::MODEL3D)?,
        reader.part(part::MODEL3D_META)?,
    ) {
        (None, None) => None,
        (Some(molfile), Some(meta)) => {
            let (saved, left_out) =
                Saved3d::from_parts(molfile, &meta).map_err(|detail| Error::BadPart {
                    part: part::MODEL3D_META,
                    detail,
                })?;
            if left_out > 0 {
                unread.push(Unread::Model3d(left_out));
            }
            Some(saved)
        }
        (None, Some(_)) => return Err(Error::MissingPart(part::MODEL3D).into()),
        (Some(_), None) => return Err(Error::MissingPart(part::MODEL3D_META).into()),
    };
    // The monomer that is the document's 3D model has the charges and dative bonds the model
    // has, which a file of a version that did not keep them there gives only the model.
    if let Some(saved) = &model3d {
        assembly.restore_model_ions(&saved.model);
    }
    // Results that cannot be read are left out, saying so: they can be computed again, and
    // the document is worth opening without them. (`conformers.sdf` is not read: the meta
    // holds the conformers at full precision.)
    let conformers = match reader.part(part::CONFORMERS_META) {
        Ok(Some(meta)) => SavedConformers::from_meta(&meta)
            .map_err(|detail| {
                unread.push(Unread::Conformers(format!(
                    "{}: {detail}",
                    part::CONFORMERS_META
                )))
            })
            .ok(),
        Ok(None) if !reader.has(part::CONFORMERS) => None,
        Ok(None) => {
            unread.push(Unread::Conformers(
                Error::MissingPart(part::CONFORMERS_META).to_string(),
            ));
            None
        }
        Err(e) => {
            unread.push(Unread::Conformers(e.to_string()));
            None
        }
    };
    // A dimer search whose structure cannot be set up again is left out too: there would be
    // nothing to put into the model.
    let dimers = match reader.part(part::DIMERS_META) {
        Ok(Some(meta)) => SavedDimers::from_meta(&meta)
            .and_then(|saved| crate::dimer::Run::from_saved(saved.clone()).map(|_| saved))
            .map_err(|detail| {
                unread.push(Unread::Dimers(format!("{}: {detail}", part::DIMERS_META)))
            })
            .ok(),
        Ok(None) if !reader.has(part::DIMERS) => None,
        Ok(None) => {
            unread.push(Unread::Dimers(
                Error::MissingPart(part::DIMERS_META).to_string(),
            ));
            None
        }
        Err(e) => {
            unread.push(Unread::Dimers(e.to_string()));
            None
        }
    };
    let scan = match reader.part(part::SCAN) {
        Ok(Some(json)) => SavedScan::from_json(&json)
            .map_err(|detail| unread.push(Unread::Scan(format!("{}: {detail}", part::SCAN))))
            .ok(),
        Ok(None) => None,
        Err(e) => {
            unread.push(Unread::Scan(e.to_string()));
            None
        }
    };
    let unknown_parts = reader.unknown_parts(&mut unread)?;
    Ok(Package {
        drawing,
        assembly,
        view,
        model3d,
        conformers,
        dimers,
        scan,
        unread,
        unknown_parts,
        manifest: reader.manifest().clone(),
    })
}

/// Write `saving` to `path` as a package (see [`write_atomically`]).
pub fn save(path: &Path, saving: &Saving) -> Result<(), super::Error> {
    write_atomically(path, &encode(saving)?)?;
    Ok(())
}

/// Read the package at `path`.
pub fn load(path: &Path) -> Result<Package, super::Error> {
    decode(&std::fs::read(path)?)
}

/// The app's atomic write, which packages were the first to use; kept here under its old
/// path for callers that name it so.
pub use super::write_atomically;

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

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn manifest(version: u32) -> Vec<u8> {
        format!(
            r#"{{"format": "open-draw-chemistry", "version": {version}, "app_version": "99.0.0", "parts": ["drawing.cdxml"]}}"#
        )
        .into_bytes()
    }

    fn package_error(bytes: &[u8]) -> Error {
        match decode(bytes) {
            Err(super::super::Error::Package(e)) => e,
            Err(e) => panic!("not a package error: {e}"),
            Ok(_) => panic!("read"),
        }
    }

    #[test]
    fn the_manifest_lists_the_parts_and_the_drawing_is_plain_cdxml() {
        let mol = ethanol();
        let bytes = encode(&Saving {
            molecule: &mol,
            original: None,
            assembly: None,
            view: Some(View::default()),
            model3d: None,
            conformers: None,
            dimers: None,
            scan: None,
            unknown_parts: &[],
        })
        .unwrap();
        let mut reader = Reader::new(bytes.clone()).unwrap();
        let manifest = reader.manifest().clone();
        assert_eq!(manifest.format, FORMAT_NAME);
        assert_eq!(manifest.version, VERSION);
        assert_eq!(manifest.app_version, crate::APP_VERSION);
        assert_eq!(manifest.parts, [part::DRAWING, part::VIEW]);
        assert_eq!(reader.part(part::ASSEMBLY).unwrap(), None, "no assembly");

        // Taken out of the archive, the drawing is the CDXML saving as CDXML writes.
        let cdxml = reader.part(part::DRAWING).unwrap().unwrap();
        assert_eq!(
            cdxml,
            super::super::encode(Format::Cdxml, &mol, None).unwrap()
        );
        let plain = super::super::decode(Format::Cdxml, &cdxml).unwrap();
        assert_eq!(plain.molecule.atoms.len(), 3);
        assert_eq!(plain.molecule.bonds.len(), 2);

        // The same document gives the same bytes.
        let again = encode(&Saving {
            molecule: &mol,
            original: None,
            assembly: None,
            view: Some(View::default()),
            model3d: None,
            conformers: None,
            dimers: None,
            scan: None,
            unknown_parts: &[],
        })
        .unwrap();
        assert_eq!(bytes, again);
    }

    #[test]
    fn a_newer_package_is_refused_and_says_so() {
        let bytes = zip_of(&[
            (part::MANIFEST, &manifest(VERSION + 1)),
            (part::DRAWING, b"<CDXML/>"),
        ]);
        let e = package_error(&bytes);
        assert!(matches!(e, Error::Newer { version, .. } if version == VERSION + 1));
        let text = e.to_string();
        assert!(text.contains("99.0.0"), "{text}");
        assert!(text.contains("newer"), "{text}");
    }

    #[test]
    fn what_is_not_a_package_is_refused() {
        assert!(matches!(package_error(b"not a zip"), Error::NotZip));
        assert!(matches!(package_error(b""), Error::NotZip));

        let no_manifest = zip_of(&[(part::DRAWING, b"<CDXML/>")]);
        assert!(matches!(package_error(&no_manifest), Error::NoManifest));

        let garbage = zip_of(&[(part::MANIFEST, b"{not json")]);
        assert!(matches!(package_error(&garbage), Error::BadManifest(_)));

        let other = zip_of(&[(
            part::MANIFEST,
            br#"{"format": "something-else", "version": 1}"#,
        )]);
        let e = package_error(&other);
        assert!(matches!(e, Error::BadManifest(_)));
        assert!(e.to_string().contains("something-else"), "{e}");

        let no_drawing = zip_of(&[(part::MANIFEST, &manifest(VERSION))]);
        assert!(matches!(
            package_error(&no_drawing),
            Error::MissingPart(part::DRAWING)
        ));

        let bad_drawing = zip_of(&[
            (part::MANIFEST, &manifest(VERSION)),
            (part::DRAWING, b"<html/>"),
        ]);
        assert!(matches!(
            package_error(&bad_drawing),
            Error::BadPart {
                part: part::DRAWING,
                ..
            }
        ));
    }

    /// An unknown part (from a later version that did not need a new format version) is
    /// kept unread, and a damaged view only loses the view.
    #[test]
    fn unknown_parts_are_kept_and_a_bad_view_is_left_out() {
        let cdxml = super::super::encode(Format::Cdxml, &ethanol(), None).unwrap();
        let bytes = zip_of(&[
            (part::MANIFEST, &manifest(VERSION)),
            (part::DRAWING, &cdxml),
            ("later/part.bin", b"\x00\x01"),
            (part::VIEW, b"[1, 2"),
            ("later/", b""),
            ("later.json", b"{\"x\": 1}"),
        ]);
        let package = decode(&bytes).unwrap();
        assert_eq!(package.drawing.molecule.atoms.len(), 3);
        assert_eq!(package.view, None);
        assert_eq!(package.assembly, Design::default());
        assert!(package.unread.is_empty(), "{:?}", package.unread);
        assert_eq!(
            package.unknown_parts,
            [
                UnknownPart {
                    name: "later/part.bin".to_owned(),
                    bytes: b"\x00\x01".to_vec(),
                },
                UnknownPart {
                    name: "later.json".to_owned(),
                    bytes: b"{\"x\": 1}".to_vec(),
                },
            ],
            "in the archive's order, the directory and the known parts aside"
        );
    }

    /// Opened and saved again, a package keeps the parts a later version wrote, byte for byte,
    /// after the parts this version writes; a part of a known name is never one of them.
    #[test]
    fn unknown_parts_are_written_back_unchanged() {
        let later: &[u8] = b"\x89PNG\r\n\x1a\n binary \x00\xff and CRLF\r\n";
        let package = decode(&with_parts(&[
            ("later/thumbnail.png", later),
            ("notes.txt", b"kept"),
        ]))
        .unwrap();
        let mut unknown_parts = package.unknown_parts.clone();
        // Not a part this version would read back: a known name is written as this version
        // writes it, never from the parts carried along.
        unknown_parts.push(UnknownPart {
            name: part::SCAN.to_owned(),
            bytes: b"not a scan".to_vec(),
        });
        let saved = encode(&Saving {
            molecule: &package.drawing.molecule,
            original: Some(&package.drawing.original),
            assembly: None,
            view: None,
            model3d: None,
            conformers: None,
            dimers: None,
            scan: None,
            unknown_parts: &unknown_parts,
        })
        .unwrap();
        let mut reader = Reader::new(saved.clone()).unwrap();
        assert_eq!(
            reader.manifest().parts,
            [part::DRAWING, "later/thumbnail.png", "notes.txt"]
        );
        assert_eq!(reader.part("later/thumbnail.png").unwrap().unwrap(), later);
        assert_eq!(reader.part("notes.txt").unwrap().unwrap(), b"kept");
        assert!(!reader.has(part::SCAN));
        let again = decode(&saved).unwrap();
        assert_eq!(again.unknown_parts, package.unknown_parts);
    }

    /// Past the limits on how many unknown parts are kept, the rest are left out and said to
    /// be, and the document opens.
    #[test]
    fn unknown_parts_past_the_limit_are_left_out_and_said_to_be() {
        let names: Vec<String> = (0..MAX_UNKNOWN_PARTS + 3)
            .map(|i| format!("later/{i:04}"))
            .collect();
        let parts: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x"[..])).collect();
        let package = decode(&with_parts(&parts)).unwrap();
        assert_eq!(package.unknown_parts.len(), MAX_UNKNOWN_PARTS);
        assert_eq!(package.unknown_parts[0].name, "later/0000");
        assert_eq!(package.unread, [Unread::UnknownParts(3)]);
        let note = package.unread[0].note();
        assert!(note.contains('3'), "{note}");
    }

    #[test]
    fn a_view_from_a_later_or_damaged_file_reads_what_it_can() {
        let view: View =
            serde_json::from_str(r#"{"zoom": 2.5, "mode": "Assembly", "camera3d": [1, 2]}"#)
                .unwrap();
        assert_eq!(view.zoom, 2.5);
        assert_eq!(view.pan, [0.0, 0.0]);
        assert_eq!(view.mode, ViewMode::Assembly);
        assert_eq!(view.camera3d, None, "a camera of another shape is left out");
        assert_eq!(view.zoom_and_pan(), Some((2.5, egui::Vec2::ZERO)));
        for zoom in [0.0, -1.0, 1e9] {
            assert_eq!(View { zoom, ..view }.zoom_and_pan(), None, "{zoom}");
        }
        let bad_pan = View {
            pan: [f32::NAN, 0.0],
            ..view
        };
        assert_eq!(bad_pan.zoom_and_pan(), None);
        let fitted = View { fit: true, ..view };
        assert_eq!(
            fitted.zoom_and_pan(),
            None,
            "an automatic fit is fitted again"
        );
        let old: View = serde_json::from_str(r#"{"zoom": 1.5, "pan": [3, 4]}"#).unwrap();
        assert!(!old.fit, "written before there was `fit`: the user's view");
    }

    #[test]
    fn the_3d_camera_is_kept_when_it_can_be_used() {
        let camera = CameraState {
            center: [0.0, 1.0, -2.0],
            rotation: [1.0, 0.0, 0.0, 0.0],
            radius: 3.0,
        };
        let view = View {
            camera3d: Some(camera),
            ..View::default()
        };
        let back: View = serde_json::from_slice(&serde_json::to_vec(&view).unwrap()).unwrap();
        assert_eq!(back, view);
        assert_eq!(back.camera3d(), Some(camera));
        let flat = View {
            camera3d: Some(CameraState {
                radius: 0.0,
                ..camera
            }),
            ..View::default()
        };
        assert_eq!(flat.camera3d(), None);
        // Written before there was a camera.
        let old: View = serde_json::from_str(r#"{"zoom": 1.5, "mode": "ThreeD"}"#).unwrap();
        assert_eq!(old.camera3d, None);
    }

    /// A drawing of ethanol's heavy atoms and the 3D model of it, with a restraint and a
    /// dihedral interaction (over atoms that are not a chain), switched off.
    fn with_model() -> (Molecule, Saved3d) {
        let mol = ethanol();
        let mut job =
            crate::three_d::Job::with_model(crate::ole_server::model3d::tests::ethanol(), &mol);
        job.edit.constrain(&[0, 1, 2, 8], 60.0);
        job.edit
            .set_torsion_terms(vec![crate::three_d::PeriodicTorsion {
                atoms: [3, 0, 2, 8],
                barrier: 4.5,
                periodicity: 3,
                phase: -30.0,
            }]);
        job.edit.use_torsion_terms = false;
        (mol, job.to_saved().0.unwrap())
    }

    fn with_parts(parts: &[(&str, &[u8])]) -> Vec<u8> {
        let mol = ethanol();
        let cdxml = super::super::encode(Format::Cdxml, &mol, None).unwrap();
        let manifest = manifest(VERSION);
        let mut entries: Vec<(&str, &[u8])> =
            vec![(part::MANIFEST, &manifest), (part::DRAWING, &cdxml)];
        entries.extend_from_slice(parts);
        zip_of(&entries)
    }

    /// The model is two parts: its molfile as it is, and the rest as JSON; both read back to
    /// the model saved. Written by this version, they are what an older reader of version 1
    /// ignores, so the version stays 1.
    #[test]
    fn a_3d_model_is_a_molfile_and_its_meta() {
        let (mol, saved) = with_model();
        let bytes = encode(&Saving {
            molecule: &mol,
            original: None,
            assembly: None,
            view: None,
            model3d: Some(saved.clone()),
            conformers: None,
            dimers: None,
            scan: None,
            unknown_parts: &[],
        })
        .unwrap();
        let mut reader = Reader::new(bytes.clone()).unwrap();
        assert_eq!(reader.manifest().version, 1);
        assert_eq!(
            reader.manifest().parts,
            [part::DRAWING, part::MODEL3D, part::MODEL3D_META]
        );
        assert_eq!(
            reader.text(part::MODEL3D).unwrap().unwrap(),
            saved.model.molfile()
        );
        let package = decode(&bytes).unwrap();
        let back = package.model3d.expect("the model");
        assert_eq!(back.model, saved.model);
        assert_eq!(back.constraints, saved.constraints);
        assert_eq!(back.use_constraints, saved.use_constraints);
        assert_eq!(back.torsion_terms, saved.torsion_terms);
        assert_eq!(back.torsion_terms.len(), 1);
        assert!(!back.use_torsion_terms);
        assert_eq!(back.atom_sources, None);
        assert_eq!(package.drawing.molecule.atoms.len(), 3);
    }

    /// A model whose parts cannot be read fails the file, saying which part: opened without
    /// it, the next save would lose it.
    #[test]
    fn a_damaged_3d_model_is_refused_and_says_which_part() {
        let (_, saved) = with_model();
        let molfile = saved.model.molfile();
        let meta = saved.meta_json();
        let refused = |parts: &[(&str, &[u8])]| package_error(&with_parts(parts));

        let e = refused(&[
            (part::MODEL3D, molfile.as_bytes()),
            (part::MODEL3D_META, b"{\"atoms\": ["),
        ]);
        assert!(
            matches!(
                e,
                Error::BadPart {
                    part: part::MODEL3D_META,
                    ..
                }
            ),
            "{e}"
        );
        assert!(e.to_string().contains(part::MODEL3D_META), "{e}");
        assert!(matches!(
            refused(&[(part::MODEL3D_META, &meta)]),
            Error::MissingPart(part::MODEL3D)
        ));
        assert!(matches!(
            refused(&[(part::MODEL3D, molfile.as_bytes())]),
            Error::MissingPart(part::MODEL3D_META)
        ));
        // The molfile of another structure.
        let water = "water\n  test\n\n  3  2  0  0  0  0  0  0  0  0999 V2000\n";
        let e = refused(&[
            (part::MODEL3D, water.as_bytes()),
            (part::MODEL3D_META, &meta),
        ]);
        assert!(
            e.to_string().contains(t!("io.package.model3d_mismatch")),
            "{e}"
        );
        // A bond to an atom the model does not have.
        let mut json: serde_json::Value = serde_json::from_slice(&meta).unwrap();
        json["bonds"][0]["end"] = serde_json::json!(42);
        let bad = serde_json::to_vec(&json).unwrap();
        let e = refused(&[
            (part::MODEL3D, molfile.as_bytes()),
            (part::MODEL3D_META, &bad),
        ]);
        assert!(
            e.to_string().contains(t!("io.package.model3d_mismatch")),
            "{e}"
        );
    }

    /// A restraint, a dihedral interaction or the fixed atom this version cannot use (on an
    /// atom past the model's, a periodicity above its limit, of a kind it does not have), as a
    /// later version may write them, is left out and the rest opens, the status bar saying
    /// how many were.
    #[test]
    fn a_3d_models_edits_this_version_cannot_use_are_left_out_and_said_to_be() {
        let (_, saved) = with_model();
        let molfile = saved.model.molfile();
        let mut json: serde_json::Value = serde_json::from_slice(&saved.meta_json()).unwrap();
        json["anchor"] = serde_json::json!(42);
        json["constraints"].as_array_mut().unwrap().extend([
            serde_json::json!({"Distance": [[0, 42], 1.5]}),
            serde_json::json!({"Plane": [[0, 1, 2], 0.0]}),
        ]);
        json["torsion_terms"].as_array_mut().unwrap().extend([
            serde_json::json!({"atoms": [0, 1, 2, 42], "barrier": 1.0, "periodicity": 1, "phase": 0.0}),
            serde_json::json!({"atoms": [0, 1, 2, 3], "barrier": 1.0, "periodicity": 12, "phase": 0.0}),
            serde_json::json!({"atoms": [0, 1, 2, 3], "barrier": 1.0, "periodicity": 0, "phase": 0.0}),
        ]);
        let meta = serde_json::to_vec(&json).unwrap();
        let package = decode(&with_parts(&[
            (part::MODEL3D, molfile.as_bytes()),
            (part::MODEL3D_META, &meta),
        ]))
        .unwrap();
        let back = package.model3d.expect("the model");
        assert_eq!(back.model, saved.model);
        assert_eq!(back.anchor, None);
        assert_eq!(back.constraints, saved.constraints);
        assert_eq!(back.torsion_terms, saved.torsion_terms);
        assert_eq!(package.unread, [Unread::Model3d(6)]);
        let note = package.unread[0].note();
        assert!(note.contains('6'), "{note}");

        // Nothing left out, nothing said.
        let package = decode(&with_parts(&[
            (part::MODEL3D, molfile.as_bytes()),
            (part::MODEL3D_META, &saved.meta_json()),
        ]))
        .unwrap();
        assert!(package.unread.is_empty(), "{:?}", package.unread);
    }

    /// What the model was generated from, in a shape this version cannot read (a later
    /// version's drawing), is none: the model opens, as stale, and is not regenerated by
    /// itself.
    #[test]
    fn a_3d_models_source_this_version_cannot_read_is_none() {
        let (mol, saved) = with_model();
        assert!(saved.source.is_some());
        let mut json: serde_json::Value = serde_json::from_slice(&saved.meta_json()).unwrap();
        json["source"] = serde_json::json!({"atoms": "a later version's", "bonds": 7});
        // As a model generated from the drawing has them, which one current would be
        // regenerated by once the drawing changed.
        let mut sources: Vec<Option<u32>> = mol.atoms.iter().map(|a| Some(a.id)).collect();
        sources.resize(saved.model.atoms.len(), None);
        json["atom_sources"] = serde_json::json!(sources);
        let meta = serde_json::to_vec(&json).unwrap();
        let package = decode(&with_parts(&[
            (part::MODEL3D, saved.model.molfile().as_bytes()),
            (part::MODEL3D_META, &meta),
        ]))
        .unwrap();
        assert!(package.unread.is_empty(), "{:?}", package.unread);
        let back = package.model3d.expect("the model");
        assert_eq!(back.source, None);
        assert_eq!(back.model, saved.model);
        assert_eq!(back.constraints, saved.constraints);
        let mut job = crate::three_d::Job::from_saved(back);
        assert!(job.is_stale(&mol));
        assert!(!job.regenerate_if_stale(&mol, &chembuider_rs::Config::default()));
        assert!(!job.is_running());
    }

    /// Meta written by a later version (a field added) or without the fields it may leave out
    /// still reads; an energy that could not be computed is written `null` and read as NaN.
    #[test]
    fn the_3d_meta_reads_what_it_can() {
        let (_, saved) = with_model();
        let mut json: serde_json::Value = serde_json::from_slice(&saved.meta_json()).unwrap();
        json["later_field"] = serde_json::json!({"x": 1});
        json["energy"] = serde_json::Value::Null;
        let object = json.as_object_mut().unwrap();
        for optional in [
            "next_force_field",
            "next_solvation",
            "source",
            "constraints",
            // As a file saved before there were dihedral interactions.
            "torsion_terms",
            "use_torsion_terms",
        ] {
            object.remove(optional);
        }
        let meta = serde_json::to_vec(&json).unwrap();
        let (back, left_out) = Saved3d::from_parts(saved.model.molfile().clone(), &meta).unwrap();
        assert_eq!(left_out, 0);
        assert!(back.model.energy.is_nan());
        assert_eq!(back.model.atoms, saved.model.atoms);
        assert_eq!(back.force_field, saved.model.force_field);
        assert_eq!(back.source, None);
        assert!(back.constraints.is_empty());
        assert!(back.use_constraints && back.lock_on_set);
        assert!(back.torsion_terms.is_empty() && back.use_torsion_terms);
    }

    /// Meta written by a later version with values this one does not have still reads: a
    /// force field or solvent it does not know as the default (the GAFF of the versions that
    /// had it before is GAFF again), a restraint or dihedral interaction of a kind it does not know
    /// left out, the others kept.
    #[test]
    fn the_3d_meta_reads_a_later_versions_values() {
        use crate::three_d::{ForceField, Solvent};
        let (_, saved) = with_model();
        assert_eq!(saved.constraints.len(), 1);
        assert_eq!(saved.torsion_terms.len(), 1);
        let mut json: serde_json::Value = serde_json::from_slice(&saved.meta_json()).unwrap();
        json["force_field"] = serde_json::json!("Amoeba");
        json["next_force_field"] = serde_json::json!("Gaff");
        json["solvation"] =
            serde_json::json!({"solvent": "Supercritical CO2", "distance_dependent": true});
        json["next_solvation"] =
            serde_json::json!({"solvent": "Ionic liquid", "distance_dependent": false});
        json["constraints"]
            .as_array_mut()
            .unwrap()
            .insert(0, serde_json::json!({"Plane": [[0, 1, 2], 0.0]}));
        let terms = json["torsion_terms"].as_array_mut().unwrap();
        terms.push(serde_json::json!({"Fourier": {"atoms": [0, 1, 2, 3], "coefficients": [1.0]}}));
        terms.push(serde_json::json!({"atoms": [0, 1, 2, 3], "kind": "cosine squared"}));
        let meta = serde_json::to_vec(&json).unwrap();
        let (back, left_out) = Saved3d::from_parts(saved.model.molfile().clone(), &meta).unwrap();
        assert_eq!(left_out, 3, "a restraint and two interactions");
        assert_eq!(back.model.force_field, ForceField::default());
        assert_eq!(
            back.force_field,
            ForceField::Gaff,
            "GAFF, as earlier versions saved it"
        );
        assert_eq!(back.model.solvation.solvent, Solvent::Vacuum);
        assert!(
            back.model.solvation.distance_dependent,
            "the rest of it is kept"
        );
        assert_eq!(back.solvation.solvent, Solvent::Vacuum);
        assert_eq!(back.constraints, saved.constraints);
        assert_eq!(back.torsion_terms, saved.torsion_terms);
        assert_eq!(back.model.atoms, saved.model.atoms);
    }

    /// The model's segments go into the meta and read back; without any the meta has no
    /// trace of them (as before there were segments). A colour rule or style a later version
    /// added reads as following the view; segments that cannot be read, or name atoms the model
    /// does not have, are left out rather than the model with them.
    #[test]
    fn the_3d_meta_keeps_the_segments() {
        use crate::three_d::segments::{SegmentColor, SegmentStyle, Segments};
        let (_, saved) = with_model();
        assert!(saved.segments.is_empty());
        let plain = saved.meta_json();
        assert!(!String::from_utf8_lossy(&plain).contains("segments"));

        let atoms = saved.model.atoms.len();
        let (mut segments, id) = Segments::default().with_new(&[0, 1, 2], atoms).unwrap();
        let segment = segments.segment_mut(id).unwrap();
        segment.name = "ETH".into();
        segment.color = SegmentColor::Carbon;
        segment.rgb = [10, 20, 30];
        segment.style = SegmentStyle::Spheres;
        segment.visible = false;
        segment.scale = 1.5;
        segment.opacity = 0.5;
        let with = Saved3d {
            segments: segments.clone(),
            ..saved.clone()
        };
        let meta = with.meta_json();
        let (back, _) = Saved3d::from_parts(saved.model.molfile().clone(), &meta).unwrap();
        assert_eq!(back.segments, segments);
        assert_eq!(back, with);

        let mut json: serde_json::Value = serde_json::from_slice(&meta).unwrap();
        json["segments"]["list"][0]["color"] = serde_json::json!("Rainbow");
        json["segments"]["list"][0]["style"] = serde_json::json!("Ribbon");
        let later = serde_json::to_vec(&json).unwrap();
        let (back, left_out) = Saved3d::from_parts(saved.model.molfile().clone(), &later).unwrap();
        assert_eq!(left_out, 0);
        let read = &back.segments.list[0];
        assert_eq!(read.color, SegmentColor::FollowView);
        assert_eq!(read.style, SegmentStyle::FollowView);
        assert_eq!(
            (read.name.as_str(), read.rgb, read.scale),
            ("ETH", [10, 20, 30], 1.5)
        );

        for bad in [
            serde_json::json!("not segments"),
            serde_json::json!({"of_atom": [1], "list": [{"id": 1}]}),
        ] {
            let mut json = json.clone();
            json["segments"] = bad;
            let meta = serde_json::to_vec(&json).unwrap();
            let (back, _) = Saved3d::from_parts(saved.model.molfile().clone(), &meta).unwrap();
            assert!(back.segments.is_empty());
            assert_eq!(back.model, saved.model);
        }

        // A second segment, then one of a later version's shape (a chain of two letters, a
        // colour of four values): only that one is left out, and counted, its atoms in none.
        let (segments, other) = segments.with_new(&[3, 4], atoms).unwrap();
        let mut json: serde_json::Value = serde_json::from_slice(
            &Saved3d {
                segments: segments.clone(),
                ..saved.clone()
            }
            .meta_json(),
        )
        .unwrap();
        json["segments"]["list"][0]["chain"] = serde_json::json!("AB");
        json["segments"]["list"][0]["rgb"] = serde_json::json!([1, 2, 3, 4]);
        let meta = serde_json::to_vec(&json).unwrap();
        let (back, left_out) = Saved3d::from_parts(saved.model.molfile().clone(), &meta).unwrap();
        assert_eq!(left_out, 1);
        assert_eq!(back.segments.list.len(), 1);
        assert_eq!(back.segments.list[0], *segments.segment(other).unwrap());
        assert_eq!(back.segments.atoms_of(other), [3, 4]);
        assert_eq!(back.segments.of_atom[0], None);
        // Without an atom list it can read, every segment listed is.
        json["segments"]["of_atom"] = serde_json::json!("later");
        let meta = serde_json::to_vec(&json).unwrap();
        let (back, left_out) = Saved3d::from_parts(saved.model.molfile().clone(), &meta).unwrap();
        assert_eq!((back.segments.is_empty(), left_out), (true, 2));
    }

    /// A finished conformer search and a finished relaxed scan of butane.
    fn results() -> (SavedConformers, SavedScan, String) {
        use crate::three_d::ForceField;
        let model = crate::conformer::tests::butane(ForceField::Uff);
        let settings = crate::conformer::Settings {
            starts: 4,
            force_field: ForceField::Uff,
            ..Default::default()
        };
        let mut search = crate::conformer::Run::start(&model, settings, &[], &[]).unwrap();
        search.wait();
        let scan = crate::scan::saved::tests::relaxed_butane_scan(&model);
        (
            search.to_saved().unwrap(),
            scan.to_saved().unwrap(),
            search.to_sdf(),
        )
    }

    /// The conformer search is an SD file of its conformers, as the window saves it, and its
    /// meta; the scan one JSON part. Both read back as saved. Version 1 readers ignore them,
    /// so the version stays 1.
    #[test]
    fn results_are_parts_of_their_own() {
        let (conformers, scan, sdf) = results();
        let mol = ethanol();
        let bytes = encode(&Saving {
            molecule: &mol,
            original: None,
            assembly: None,
            view: None,
            model3d: None,
            conformers: Some(conformers.clone()),
            dimers: None,
            scan: Some(scan.clone()),
            unknown_parts: &[],
        })
        .unwrap();
        let mut reader = Reader::new(bytes.clone()).unwrap();
        assert_eq!(reader.manifest().version, 1);
        assert_eq!(
            reader.manifest().parts,
            [
                part::DRAWING,
                part::CONFORMERS,
                part::CONFORMERS_META,
                part::SCAN
            ]
        );
        let written = reader.text(part::CONFORMERS).unwrap().unwrap();
        assert_eq!(written, sdf);
        assert_eq!(written.matches("$$$$").count(), conformers.conformers.len());
        let package = decode(&bytes).unwrap();
        assert_eq!(package.conformers, Some(conformers));
        assert_eq!(package.scan, Some(scan));
        assert!(package.unread.is_empty());
    }

    /// Results whose parts cannot be read are left out, saying which and why, and the rest
    /// of the document opens: they can be computed again.
    #[test]
    fn damaged_results_are_left_out_and_said_to_be() {
        let package = decode(&with_parts(&[
            (part::CONFORMERS, b"not an SD file"),
            (part::CONFORMERS_META, b"{\"conformers\": ["),
            (part::SCAN, b"[1, 2"),
        ]))
        .unwrap();
        assert_eq!(package.drawing.molecule.atoms.len(), 3);
        assert_eq!((package.conformers, package.scan), (None, None));
        let [Unread::Conformers(why_conformers), Unread::Scan(why_scan)] = &package.unread[..]
        else {
            panic!("{:?}", package.unread);
        };
        assert!(
            why_conformers.starts_with(part::CONFORMERS_META),
            "{why_conformers}"
        );
        assert!(why_scan.starts_with(part::SCAN), "{why_scan}");
        let note = package.unread[1].note();
        assert!(note.contains(why_scan.as_str()), "{note}");

        // The SD file without the meta that is read.
        let package = decode(&with_parts(&[(part::CONFORMERS, b"")])).unwrap();
        assert_eq!(
            package.unread,
            [Unread::Conformers(
                Error::MissingPart(part::CONFORMERS_META).to_string()
            )]
        );
        // The meta without the SD file (only written for other programs) reads.
        let (conformers, ..) = results();
        let package = decode(&with_parts(&[(
            part::CONFORMERS_META,
            &conformers.meta_json(),
        )]))
        .unwrap();
        assert_eq!(package.conformers, Some(conformers));
        assert!(package.unread.is_empty());
    }
}
