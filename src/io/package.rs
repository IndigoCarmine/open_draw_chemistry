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
//! [`Writer`] and [`Reader`] handle the archive and the manifest; [`encode`] and [`decode`]
//! turn a [`Saving`] into bytes and the bytes into a [`Package`]. A new kind of content is a
//! new part: a name in [`part`], a field in both, a few lines in each. The manifest's
//! [`VERSION`] goes up only when a file of the new kind would be misread by this version
//! (an unknown part is ignored), as [`crate::assembly::file::VERSION`] does for `.odasm`.

use std::fmt;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use chembuider_rs::Molecule;
use serde::{Deserialize, Serialize};

use super::{Format, Loaded};
use crate::assembly::Design;
use crate::conformer::SavedConformers;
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
    pub const SCAN: &str = "scan/scan.json";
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
    #[serde(deserialize_with = "or_none")]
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

/// The value, or `None` when it is not one (a damaged file's, or a later version's of
/// another shape).
fn or_none<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).ok())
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
    /// The last parameter scan, when it has ended; `None` writes no `scan/` part.
    pub scan: Option<SavedScan>,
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
    /// The last parameter scan; `None` when the file has none, or it could not be read.
    pub scan: Option<SavedScan>,
    /// The results in the file that could not be read and were left out.
    pub unread: Vec<Unread>,
    /// The manifest as read.
    pub manifest: Manifest,
}

/// A calculation's results in a package that could not be read: the rest of the document
/// opens without them (they can be computed again), and the status bar says so.
#[derive(Debug, Clone, PartialEq)]
pub enum Unread {
    /// The conformer search, and why.
    Conformers(String),
    /// The parameter scan, and why.
    Scan(String),
}

impl Unread {
    /// What to add to the status bar's "Opened …".
    pub fn note(&self) -> String {
        match self {
            Unread::Conformers(detail) => t!("io.package.unread_conformers", detail = detail),
            Unread::Scan(detail) => t!("io.package.unread_scan", detail = detail),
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
        writer.add(part::MODEL3D, saved.model.molfile.as_str());
        writer.add(part::MODEL3D_META, saved.meta_json());
    }
    if let Some(saved) = &saving.conformers {
        writer.add(part::CONFORMERS, saved.to_sdf());
        writer.add(part::CONFORMERS_META, saved.meta_json());
    }
    if let Some(saved) = &saving.scan {
        writer.add(part::SCAN, saved.to_json());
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
    let assembly = match reader.text(part::ASSEMBLY)? {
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
    // again from the drawing).
    let model3d = match (
        reader.text(part::MODEL3D)?,
        reader.part(part::MODEL3D_META)?,
    ) {
        (None, None) => None,
        (Some(molfile), Some(meta)) => Some(Saved3d::from_parts(molfile, &meta).map_err(
            |detail| Error::BadPart {
                part: part::MODEL3D_META,
                detail,
            },
        )?),
        (None, Some(_)) => return Err(Error::MissingPart(part::MODEL3D).into()),
        (Some(_), None) => return Err(Error::MissingPart(part::MODEL3D_META).into()),
    };
    // Results that cannot be read are left out, saying so: they can be computed again, and
    // the document is worth opening without them. (`conformers.sdf` is not read: the meta
    // holds the conformers at full precision.)
    let mut unread = Vec::new();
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
    Ok(Package {
        drawing,
        assembly,
        view,
        model3d,
        conformers,
        scan,
        unread,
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

/// Write `bytes` to `path` through a temporary file beside it, renamed over `path` once it is
/// complete: a save that fails part way leaves the file that was there whole.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let mut temp = tempfile::Builder::new()
        .prefix(".odchem-save-")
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
            scan: None,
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
            scan: None,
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
    /// ignored, and a damaged view only loses the view.
    #[test]
    fn unknown_parts_are_ignored_and_a_bad_view_is_left_out() {
        let cdxml = super::super::encode(Format::Cdxml, &ethanol(), None).unwrap();
        let bytes = zip_of(&[
            (part::MANIFEST, &manifest(VERSION)),
            (part::DRAWING, &cdxml),
            ("later/part.bin", b"\x00\x01"),
            (part::VIEW, b"[1, 2"),
        ]);
        let package = decode(&bytes).unwrap();
        assert_eq!(package.drawing.molecule.atoms.len(), 3);
        assert_eq!(package.view, None);
        assert_eq!(package.assembly, Design::default());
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
            scan: None,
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
            saved.model.molfile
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
        let molfile = saved.model.molfile.as_bytes();
        let meta = saved.meta_json();
        let refused = |parts: &[(&str, &[u8])]| package_error(&with_parts(parts));

        let e = refused(&[
            (part::MODEL3D, molfile),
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
            refused(&[(part::MODEL3D, molfile)]),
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
        // A restraint on an atom the model does not have.
        let mut json: serde_json::Value = serde_json::from_slice(&meta).unwrap();
        json["constraints"] = serde_json::json!([{"Distance": [[0, 42], 1.5]}]);
        let bad = serde_json::to_vec(&json).unwrap();
        let e = refused(&[(part::MODEL3D, molfile), (part::MODEL3D_META, &bad)]);
        assert!(
            e.to_string().contains(t!("io.package.model3d_bad_atom")),
            "{e}"
        );
        // A dihedral interaction on an atom the model does not have, or with no minimum.
        for term in [
            serde_json::json!({"atoms": [0, 1, 2, 42], "barrier": 1.0, "periodicity": 1, "phase": 0.0}),
            serde_json::json!({"atoms": [0, 1, 2, 3], "barrier": 1.0, "periodicity": 0, "phase": 0.0}),
        ] {
            let mut json: serde_json::Value = serde_json::from_slice(&meta).unwrap();
            json["torsion_terms"] = serde_json::json!([term]);
            let bad = serde_json::to_vec(&json).unwrap();
            let e = refused(&[(part::MODEL3D, molfile), (part::MODEL3D_META, &bad)]);
            assert!(
                e.to_string().contains(t!("io.package.model3d_bad_atom")),
                "{e}"
            );
        }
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
        let back = Saved3d::from_parts(saved.model.molfile.clone(), &meta).unwrap();
        assert!(back.model.energy.is_nan());
        assert_eq!(back.model.atoms, saved.model.atoms);
        assert_eq!(back.force_field, saved.model.force_field);
        assert_eq!(back.source, None);
        assert!(back.constraints.is_empty());
        assert!(back.use_constraints && back.lock_on_set);
        assert!(back.torsion_terms.is_empty() && back.use_torsion_terms);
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
            scan: Some(scan.clone()),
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

    #[test]
    fn a_failed_save_leaves_the_file_that_was_there() {
        let dir = std::env::temp_dir().join(format!("odchem-atomic-{}", std::process::id()));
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
        // A save that works replaces the file whole.
        write_atomically(&path, b"after").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"after");
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            left.iter().all(|n| !n.starts_with(".odchem-save-")),
            "{left:?}"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
