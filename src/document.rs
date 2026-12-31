//! One open document: an editor tab and where it is saved.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chembuider_rs::{ChemStructEditor, Config, Molecule};

use crate::assembly::{AssemblyState, Design};
use crate::io::package::{self, Package};
use crate::io::{self, Format, Loaded};
use crate::ole_server::model3d::{Look3d, Object3d};
use crate::three_d::read::{Format3d, Opened3d};
use crate::three_d::{Atom3d, Bond3d, Job, Saved3d, Task};
use crate::ui::ViewMode;
use crate::ui::glide::Glide;
use crate::ui::viewport3d::{CameraState, Picture};

pub struct Document {
    /// Tells this document from every other one opened in this run of the app (never saved):
    /// what a comparison of structures belongs to ([`crate::ui::compare`]).
    pub key: u64,
    pub editor: ChemStructEditor,
    /// Where the document was opened from or last saved to; `None` until it is saved.
    pub path: Option<PathBuf>,
    /// The format [`Document::path`] is written in.
    pub format: Format,
    /// The opened file's object tree as CDX bytes, so saving keeps what the editor cannot show.
    pub original: Option<Vec<u8>>,
    /// [`Document::original`] came with a paste into the empty drawing
    /// ([`Document::paste_into_empty`]) rather than from a file.
    original_pasted: bool,
    /// Objects in [`Document::original`] other than structures.
    pub other_objects: usize,
    /// The structure as last opened or saved: the document has unsaved changes while the
    /// editor's differs from it. (A snapshot rather than a flag, so undoing back to the saved
    /// state counts as unchanged, and every kind of edit is caught.)
    saved: Molecule,
    /// Keep a newly opened drawing fitted to its canvas until the user takes over the view
    /// (see [`Document::show`]).
    auto_fit: Option<AutoFit>,
    /// The user asked for the whole drawing to be shown (the button, or in the last frame a
    /// double-click on empty canvas): a fit in the next frame glides there.
    pub(crate) fit_asked: bool,
    /// The 2D view on its way to such a fit.
    glide: Glide<(f32, egui::Vec2)>,
    /// Shown as "Untitled N" until the document has a path.
    untitled_number: usize,
    /// The structure's 3D model, generated on demand.
    pub three_d: Job,
    /// The 3D model as last opened or saved in a package: a package document has unsaved
    /// changes while [`Document::three_d`] differs from it (see [`Job::differs_from`]). `None`
    /// for a CDX/CDXML document, whose file holds no model: any it has is work that file
    /// cannot hold (see [`Document::unheld_work`]).
    saved_3d: Option<Saved3d>,
    /// Where the 3D view's camera was when it last showed the model (the app keeps it up to
    /// date), saved in a package so the model opens as it was seen.
    pub camera3d: Option<CameraState>,
    /// Show the model from [`Document::camera3d`] when the 3D view first shows it, rather
    /// than framing it: set when a package with a camera is opened, cleared once shown.
    pub open_with_camera: bool,
    /// Set when [`Document::path`] is a 3D structure file the document was read from. That
    /// file is never written: saving asks for a new file instead.
    pub imported_3d: Option<Format3d>,
    /// The molecular assembly built from the document's monomers (the 集合体 view). Saved with
    /// the drawing in a package ([`Format::Package`]); beside a CDX/CDXML drawing, to its own
    /// `.odasm` file.
    pub assembly: AssemblyState,
    /// The assembly as last opened or saved in a package: a package document has unsaved
    /// changes while [`AssemblyState::design`] differs from it (see [`Document::is_dirty`]).
    /// For a CDX/CDXML document, the assembly as last saved to or opened from an `.odasm`
    /// file (see [`Document::assembly_in_own_file`]), none until then.
    saved_assembly: Design,
    /// The view the document is shown in (2D, 3D, 集合体): the app keeps it up to date while
    /// the document is the active one, and a package saves it.
    pub view: ViewMode,
    /// Set when the document is an OLE object embedded in another application's document
    /// (Word, PowerPoint, …) and opened for editing here: saving writes back into that
    /// document rather than to a file (see [`crate::ole_server`]).
    pub embedded: Option<Embedded>,
    /// The last parameter scan of the assembly or the 3D model (パラメータスキャン), running or
    /// done. A package saves it once it has ended.
    pub scan: Option<crate::scan::Run>,
    /// The last conformational search of the 3D model (配座探索), running or done. A package
    /// saves it once it has ended.
    pub conformers: Option<crate::conformer::Run>,
    /// The last dimer search of the 3D model (２量体探索), running or done. A package saves it
    /// once it has ended.
    pub dimers: Option<crate::dimer::Run>,
    /// The runs (their [`crate::conformer::Run::id`] and [`crate::scan::Run::id`]) whose results
    /// a package document's file holds, as last opened or saved: one that has ended since is
    /// an unsaved change (see [`Document::is_dirty`]). None for a CDX/CDXML document.
    saved_results: SavedResults,
    /// The last soft-core build of the 3D model or the assembly (ソフトコア最適化), running or
    /// done.
    pub softcore: Option<crate::softcore::Run>,
    /// The push on the 3D model (外力最適化), while it runs.
    pub push: Option<crate::push::Run>,
    /// Floor's plate (外力), where it was put in the 3D view: not saved.
    pub plate: Option<crate::three_d::push::Plate>,
    /// Ctrl+V on the canvas, taken from the editor widget (see [`crate::ole::PasteShortcut`]).
    paste_shortcut: crate::ole::PasteShortcut,
    /// Ctrl+V was pressed on the canvas: the app pastes (see [`Document::take_paste_request`]).
    paste_requested: bool,
    /// Ctrl+C or Ctrl+X pressed on the canvas, for the app to run as Copy or Cut.
    clipboard_request: Option<crate::ole::Clip>,
    /// The palette's ring and chain tools, which the editor widget does not have.
    pub canvas_tools: crate::ui::canvas_tools::CanvasTools,
    /// The curly arrows suggested for the drawing's reactions, and whether to suggest them
    /// (the app's setting).
    pub mechanism: crate::ui::mechanism_preview::MechanismPreview,
    pub suggest_mechanism: bool,
    /// Ctrl+Enter was pressed on the canvas (see [`Document::take_mechanism_request`]).
    mechanism_requested: bool,
    /// The document's copy in the recovery folder, and whether it was brought back from
    /// there (see [`crate::recovery`]).
    pub recovery: crate::recovery::Mark,
    /// The parts of the package the document was opened from that a later version wrote and
    /// this one does not know: saving as a package writes them back unchanged (see
    /// [`Package::unknown_parts`]). Shared, as they never change, so that autosave does not
    /// copy them.
    unknown_parts: Arc<[package::UnknownPart]>,
}

/// A part of a document that a CDX/CDXML file does not hold (see [`Document::left_out_of`] and
/// [`Document::unheld_work`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOut {
    Model3d,
    Assembly,
    Conformers,
    Dimers,
    Scan,
}

impl LeftOut {
    /// The part's name, for a list in the status bar.
    pub fn label(self) -> &'static str {
        match self {
            LeftOut::Model3d => t!("app.status.left_out_model3d"),
            LeftOut::Assembly => t!("app.status.left_out_assembly"),
            LeftOut::Conformers => t!("app.status.left_out_conformers"),
            LeftOut::Dimers => t!("app.status.left_out_dimers"),
            LeftOut::Scan => t!("app.status.left_out_scan"),
        }
    }
}

/// The OLE object a document edits, and the document it is embedded in.
#[derive(Debug, Clone, PartialEq)]
pub struct Embedded {
    /// The object's id in the OLE server.
    pub id: u64,
    /// The containing application, shortened for the tab ("Word", "PowerPoint").
    pub container: String,
    /// The containing document's name, as the container reports it.
    pub document: String,
    /// Set when the object is a 3D model (the 3D view embedded): what is written back is the
    /// document's 3D model, shown as this says.
    pub model3d: Option<Embedded3d>,
}

/// An embedded 3D model's look, and the model and look as last opened or saved (what tells
/// an edit).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Embedded3d {
    /// How the model is shown now: the app keeps it up to date while the 3D view shows it.
    pub look: Look3d,
    saved_look: Look3d,
    saved_model: Option<(Vec<Atom3d>, Vec<Bond3d>)>,
}

impl Embedded3d {
    /// A model shown as `look`, unchanged from `model`.
    pub fn new(look: Look3d, model: Option<&crate::three_d::Model3d>) -> Self {
        Self {
            saved_look: look.clone(),
            look,
            saved_model: model.map(|m| (m.atoms.clone(), m.bonds.clone())),
        }
    }

    /// Whether `model` or the look differs from what was last saved. The view's size does
    /// not count (the window is not the object), nor a camera moved by less than rounding.
    fn changed(&self, model: Option<&crate::three_d::Model3d>) -> bool {
        let model = model.map(|m| (&m.atoms, &m.bonds));
        let saved = self.saved_model.as_ref().map(|(a, b)| (a, b));
        model != saved || self.look.differs_visibly(&self.saved_look)
    }

    fn mark_saved(&mut self, model: &crate::three_d::Model3d) {
        self.saved_look = self.look.clone();
        self.saved_model = Some((model.atoms.clone(), model.bonds.clone()));
    }
}

/// A key no document has had yet in this run of the app.
fn next_key() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Document {
    /// An empty, untitled document.
    pub fn new(config: &Config, untitled_number: usize) -> Self {
        Self {
            key: next_key(),
            editor: editor(config),
            path: None,
            format: Format::Package,
            original: None,
            original_pasted: false,
            other_objects: 0,
            saved: Molecule::default(),
            auto_fit: None,
            fit_asked: false,
            glide: Glide::default(),
            untitled_number,
            three_d: Job::default(),
            saved_3d: None,
            camera3d: None,
            open_with_camera: false,
            imported_3d: None,
            assembly: AssemblyState::default(),
            saved_assembly: Design::default(),
            view: ViewMode::TwoD,
            embedded: None,
            scan: None,
            conformers: None,
            dimers: None,
            softcore: None,
            push: None,
            plate: None,
            saved_results: SavedResults::default(),
            paste_shortcut: Default::default(),
            paste_requested: false,
            clipboard_request: None,
            canvas_tools: Default::default(),
            mechanism: Default::default(),
            suggest_mechanism: true,
            mechanism_requested: false,
            recovery: Default::default(),
            unknown_parts: Default::default(),
        }
    }

    /// A document holding what was read from `path`.
    pub fn from_loaded(config: &Config, path: &Path, format: Format, loaded: Loaded) -> Self {
        let mut editor = editor(config);
        editor.molecule = loaded.molecule.clone();
        Self {
            key: next_key(),
            editor,
            path: Some(path.to_owned()),
            format,
            original: Some(loaded.original),
            original_pasted: false,
            other_objects: loaded.other_objects,
            saved: loaded.molecule,
            auto_fit: Some(AutoFit::default()),
            fit_asked: false,
            glide: Glide::default(),
            untitled_number: 0,
            three_d: Job::default(),
            saved_3d: None,
            camera3d: None,
            open_with_camera: false,
            imported_3d: None,
            assembly: AssemblyState::default(),
            saved_assembly: Design::default(),
            view: ViewMode::TwoD,
            embedded: None,
            scan: None,
            conformers: None,
            dimers: None,
            softcore: None,
            push: None,
            plate: None,
            saved_results: SavedResults::default(),
            paste_shortcut: Default::default(),
            paste_requested: false,
            clipboard_request: None,
            canvas_tools: Default::default(),
            mechanism: Default::default(),
            suggest_mechanism: true,
            mechanism_requested: false,
            recovery: Default::default(),
            unknown_parts: Default::default(),
        }
    }

    /// A document holding the package read from `path`: its drawing, its assembly, its 3D
    /// model, its last conformer search and scan (finished, as their windows show them) and
    /// the view it was saved in. The drawing comes back at the zoom and pan it was
    /// saved at rather than fitted to the canvas, and the model is shown from the camera it
    /// was saved with; the caller shows [`Document::view`].
    pub fn from_package(config: &Config, path: &Path, package: Package) -> Self {
        let mut doc = Self::from_loaded(config, path, Format::Package, package.drawing);
        doc.assembly = AssemblyState::with_design(package.assembly.clone());
        doc.saved_assembly = package.assembly;
        if let Some(saved) = package.model3d {
            doc.three_d = Job::from_saved(saved.clone());
            doc.saved_3d = Some(saved);
        }
        // Read and checked with the package: a search that could not be made again here was
        // left out there (see `Package::unread`).
        doc.conformers = package
            .conformers
            .and_then(|saved| crate::conformer::Run::from_saved(saved).ok());
        doc.dimers = package
            .dimers
            .and_then(|saved| crate::dimer::Run::from_saved(saved).ok());
        doc.scan = package.scan.map(crate::scan::Run::from_saved);
        doc.saved_results = doc.finished_results();
        doc.unknown_parts = package.unknown_parts.into();
        if let Some(view) = package.view {
            if let Some((zoom, pan)) = view.zoom_and_pan() {
                doc.editor.zoom = zoom;
                doc.editor.pan = pan;
                doc.auto_fit = None;
            }
            doc.view = view.mode;
            doc.camera3d = view.camera3d();
            doc.open_with_camera = doc.camera3d.is_some();
        }
        doc
    }

    /// The document a crash left in the recovery folder, as `package` holds it (see
    /// [`crate::recovery`]). It is shown as an unsaved change of the file it had, `path` in
    /// `format` (`imported_3d` when that is the 3D file it was read from, which is never
    /// written), or as untitled document `untitled_number` when it had none: saving writes
    /// it where saving the lost document would have.
    pub fn recovered(
        config: &Config,
        package: Package,
        path: Option<PathBuf>,
        format: Format,
        imported_3d: bool,
        untitled_number: usize,
    ) -> Self {
        // Read as the package it is, then given back the file it stands for.
        let mut doc = Self::from_package(config, Path::new(""), package);
        doc.imported_3d = path
            .as_deref()
            .filter(|_| imported_3d)
            .and_then(Format3d::from_path);
        doc.path = path;
        doc.format = format;
        doc.untitled_number = untitled_number;
        doc.recovery.restored = true;
        // Its 3D model, assembly and results came with the copy, but its CDX/CDXML file holds
        // none of them: they are still to be saved, as a package.
        if format != Format::Package {
            doc.hold_drawing_only();
        }
        doc
    }

    /// What saving the document as a package writes (see [`package::encode`]), and what is
    /// running whose work is not in it: the 3D task (see [`Job::to_saved`]), a conformer
    /// search or a scan (left out until they end; one that failed is left out too, having
    /// nothing to show).
    pub fn to_package(&self) -> (package::Saving<'_>, Saved) {
        let (model3d, running_3d) = self.three_d.to_saved();
        let running = Saved {
            running_3d,
            kept_previous_3d: running_3d == Some(Task::Generate) && model3d.is_some(),
            running_conformers: self
                .conformers
                .as_ref()
                .is_some_and(crate::conformer::Run::is_running),
            running_dimers: self
                .dimers
                .as_ref()
                .is_some_and(crate::dimer::Run::is_running),
            running_scan: self.scan.as_ref().is_some_and(crate::scan::Run::is_running),
        };
        let saving = package::Saving {
            molecule: &self.editor.molecule,
            original: self.original(),
            assembly: Some(&self.assembly.design),
            view: Some(package::View {
                zoom: self.editor.zoom,
                pan: self.editor.pan.into(),
                fit: self.view_is_fitted(),
                mode: self.view,
                camera3d: self.camera3d,
            }),
            model3d,
            conformers: self
                .conformers
                .as_ref()
                .and_then(crate::conformer::Run::to_saved),
            dimers: self.dimers.as_ref().and_then(crate::dimer::Run::to_saved),
            scan: self.scan.as_ref().and_then(crate::scan::Run::to_saved),
            unknown_parts: &self.unknown_parts,
        };
        (saving, running)
    }

    /// The parts a later version wrote that the document carries (see
    /// [`Document::to_package`]), shared.
    pub fn unknown_parts(&self) -> Arc<[package::UnknownPart]> {
        Arc::clone(&self.unknown_parts)
    }

    /// The runs whose results a package saves now: the conformer search and the scan, each
    /// once it has ended without failing.
    fn finished_results(&self) -> SavedResults {
        SavedResults {
            conformers: self
                .conformers
                .as_ref()
                .filter(|r| !r.is_running() && r.error().is_none())
                .map(crate::conformer::Run::id),
            dimers: self
                .dimers
                .as_ref()
                .filter(|r| !r.is_running() && r.error().is_none())
                .map(crate::dimer::Run::id),
            scan: self
                .scan
                .as_ref()
                .filter(|r| !r.is_running() && r.error.is_none())
                .map(crate::scan::Run::id),
        }
    }

    /// An untitled document holding a structure made here (a built assembly): `opened`'s
    /// model as the 3D state and its 2D depiction in the editor, unchanged until edited.
    pub fn untitled_with_structure_3d(
        config: &Config,
        untitled_number: usize,
        opened: Opened3d,
    ) -> Self {
        let mut doc = Self::new(config, untitled_number);
        doc.editor.molecule = opened.drawing.clone();
        if let Some(model) = opened.model {
            doc.three_d = Job::with_model(model, &opened.drawing);
            doc.three_d.edit.segments = opened.segments;
        }
        doc.saved_3d = doc.three_d.to_saved().0;
        doc.saved = opened.drawing;
        doc.auto_fit = Some(AutoFit::default());
        doc
    }

    /// A document holding the structure read from the 3D file at `path`: the file's model as
    /// the 3D state and its 2D depiction in the editor. Saving goes to a new file, a package
    /// unless the user picks another format.
    pub fn from_structure_3d(
        config: &Config,
        path: &Path,
        format: Format3d,
        opened: Opened3d,
    ) -> Self {
        let mut editor = editor(config);
        editor.molecule = opened.drawing.clone();
        let three_d = match opened.model {
            Some(model) => {
                let mut job = Job::with_model(model, &opened.drawing);
                job.edit.segments = opened.segments;
                job
            }
            None => Job::default(),
        };
        // Unchanged until edited: saving goes to a new package, which then holds the model.
        let saved_3d = three_d.to_saved().0;
        Self {
            key: next_key(),
            editor,
            path: Some(path.to_owned()),
            format: Format::Package,
            original: None,
            original_pasted: false,
            other_objects: 0,
            saved: opened.drawing,
            auto_fit: Some(AutoFit::default()),
            fit_asked: false,
            glide: Glide::default(),
            untitled_number: 0,
            three_d,
            saved_3d,
            camera3d: None,
            open_with_camera: false,
            imported_3d: Some(format),
            assembly: AssemblyState::default(),
            saved_assembly: Design::default(),
            view: ViewMode::TwoD,
            embedded: None,
            scan: None,
            conformers: None,
            dimers: None,
            softcore: None,
            push: None,
            plate: None,
            saved_results: SavedResults::default(),
            paste_shortcut: Default::default(),
            paste_requested: false,
            clipboard_request: None,
            canvas_tools: Default::default(),
            mechanism: Default::default(),
            suggest_mechanism: true,
            mechanism_requested: false,
            recovery: Default::default(),
            unknown_parts: Default::default(),
        }
    }

    /// A document editing the embedded OLE object `embedded`, holding what was read from the
    /// object's CDX (`None` for a newly inserted, empty object).
    pub fn embedded(config: &Config, loaded: Option<Loaded>, embedded: Embedded) -> Self {
        let mut doc = Self::new(config, 0);
        if let Some(loaded) = loaded {
            doc.editor.molecule = loaded.molecule.clone();
            doc.saved = loaded.molecule;
            doc.original = Some(loaded.original);
            doc.other_objects = loaded.other_objects;
            doc.auto_fit = Some(AutoFit::default());
        }
        doc.format = Format::Cdx;
        doc.embedded = Some(embedded);
        doc
    }

    /// A document editing the embedded 3D model `embedded`, holding `object`'s model as its
    /// 3D model and a depiction of it in the editor (nothing for a newly inserted object).
    /// The error says why an object's MOL2 could not be read; the document is empty then.
    pub fn embedded_3d(
        config: &Config,
        object: Option<&Object3d>,
        mut embedded: Embedded,
    ) -> (Self, Option<String>) {
        let mut doc = Self::new(config, 0);
        let mut error = None;
        if let Some(object) = object {
            match object.open() {
                Ok(opened) => {
                    doc.editor.molecule = opened.drawing.clone();
                    if let Some(model) = opened.model {
                        // How the segments were shown, when the look has them for this model;
                        // else those of the MOL2's substructures.
                        let shown = &object.look.segments;
                        let segments = if !shown.is_empty() && shown.fits(model.atoms.len()) {
                            shown.clone().normalized(model.atoms.len())
                        } else {
                            opened.segments
                        };
                        doc.three_d = Job::with_model(model, &opened.drawing);
                        doc.three_d.edit.segments = segments;
                    }
                    doc.saved = opened.drawing;
                    doc.auto_fit = Some(AutoFit::default());
                }
                Err(e) => error = Some(e.to_string()),
            }
        }
        let mut look = object.map(|o| o.look.clone()).unwrap_or_default();
        look.segments = doc.three_d.edit.segments.clone();
        embedded.model3d = Some(Embedded3d::new(look, doc.three_d.model()));
        doc.embedded = Some(embedded);
        (doc, error)
    }

    /// The embedded 3D model's look, when the document is one.
    pub fn embedded_3d_mut(&mut self) -> Option<&mut Embedded3d> {
        self.embedded.as_mut().and_then(|e| e.model3d.as_mut())
    }

    /// The embedded 3D model to write back: the 3D model as MOL2, its look and `picture`
    /// (drawn from that look; without one the object keeps the picture it has). Marks it
    /// saved. An error when there is no model to write.
    pub fn commit_embedded_3d(&mut self, picture: Option<&Picture>) -> Result<Object3d, String> {
        let Some(model) = self.three_d.model() else {
            return Err(t!("app.status.no_3d_model_to_export").to_owned());
        };
        let Some(embedded) = self.embedded.as_mut().and_then(|e| e.model3d.as_mut()) else {
            return Err(t!("app.status.no_3d_model_to_export").to_owned());
        };
        let object =
            Object3d::new(model, embedded.look.clone(), picture).map_err(|e| e.to_string())?;
        embedded.look.extent = object.look.extent;
        embedded.mark_saved(model);
        self.saved = self.editor.molecule.clone();
        Ok(object)
    }

    /// The document to merge the drawing into on saving or copying it. What a paste brought is
    /// gone again once the paste was undone.
    pub fn original(&self) -> Option<&[u8]> {
        let undone = self.original_pasted && self.editor.molecule.draws_nothing();
        self.original.as_deref().filter(|_| !undone)
    }

    /// Paste into this drawing while it is empty and of no file: the clipboard's ChemDraw
    /// document is taken as it is, where it is, with what the editor only shows or keeps
    /// (boxes, shapes, settings), as if its file had been opened. False when this drawing is not
    /// empty or there is no such document; an ordinary paste is then the way.
    pub fn paste_into_empty(&mut self) -> bool {
        self.takes_document()
            && crate::ole::clipboard_document().is_some_and(|loaded| self.take_pasted(loaded))
    }

    fn takes_document(&self) -> bool {
        self.editor.molecule.draws_nothing() && self.original().is_none()
    }

    fn take_pasted(&mut self, loaded: io::Loaded) -> bool {
        self.editor.cancel_cleanup();
        self.editor.push_undo();
        self.editor.selected_atoms = loaded.molecule.atoms.iter().map(|a| a.id).collect();
        self.editor.selected_bonds.clear();
        self.editor.selected_objects = loaded.molecule.objects.iter().map(|o| o.id()).collect();
        self.editor.molecule = loaded.molecule;
        self.editor.request_fit();
        self.original = Some(loaded.original);
        self.original_pasted = true;
        self.other_objects = loaded.other_objects;
        true
    }

    /// The structure as CDX, for writing back into the embedding document: merged into the
    /// object's original CDX so what the editor cannot show is kept. Marks it saved.
    pub fn commit_embedded(&mut self) -> Result<Vec<u8>, io::Error> {
        let cdx = io::encode(Format::Cdx, &self.editor.molecule, self.original())?;
        self.saved = self.editor.molecule.clone();
        Ok(cdx)
    }

    /// Draw the editor into `ui`, keeping a newly opened drawing fitted to the canvas.
    ///
    /// The canvas only settles over the first frames — the window's scale set at start-up
    /// applies from the second, and side panels find their size after that — and it changes
    /// again when the 3D view is shown or hidden. So the drawing is refitted whenever the canvas
    /// changes size, until the user zooms, pans or edits; from then on the view is theirs.
    pub fn show(&mut self, ui: &mut egui::Ui) -> chembuider_rs::EditorResponse {
        let size = ui.available_size();
        let first_pass = ui.ctx().cumulative_pass_nr() == 0;
        let mut fitting = false;
        if !self.view_is_fitted() {
            self.auto_fit = None;
        }
        if let Some(fit) = &mut self.auto_fit
            && !first_pass
            && fit.size != Some(size)
        {
            fit.size = Some(size);
            fitting = true;
            self.editor.request_fit();
        }
        // Ctrl+C and Ctrl+X go through the app's Copy and Cut (an OLE object Office embeds,
        // and a word in the status bar), not the widget's.
        if let Some(clip) = crate::ole::take_clipboard_shortcut(ui.ctx()) {
            self.clipboard_request = Some(clip);
        }
        // So does Ctrl+V: the app's paste also takes objects copied in Word/PowerPoint, and
        // SMILES.
        let editor = &self.editor;
        let typing = editor.label_edit.is_some()
            || editor.text_edit.is_some()
            || editor.table_edit.is_some()
            || editor.is_rotate_input_open();
        if self.paste_shortcut.take(ui.ctx(), typing) {
            self.paste_requested = true;
        }
        // Ctrl+Enter puts the suggested curly arrows in, by the app (which says so).
        if crate::ui::mechanism_preview::take_apply_shortcut(&self.editor, ui.ctx()) {
            self.mechanism_requested = true;
        }
        if let Some((zoom, pan)) = self.glide.step(ui.ctx()) {
            (self.editor.zoom, self.editor.pan) = (zoom, pan);
        }
        let view = (self.editor.zoom, self.editor.pan);
        let fit_asked = std::mem::take(&mut self.fit_asked) | crate::input::fit_pressed(ui.ctx());
        self.canvas_tools.before_show(&mut self.editor, ui.ctx());
        let mut response = self.editor.show_with(ui, crate::input::map());
        self.canvas_tools
            .after_show(&mut self.editor, ui, &mut response);
        let shown = (self.editor.zoom, self.editor.pan);
        if shown != view {
            // Zoomed or panned by the user, who has the view from here, or fitted.
            self.glide.stop();
            if fit_asked && !fitting {
                // The editor fits at once: this pass, which shows that, is not painted, and the
                // one in its place starts from where the view was.
                self.glide.start(view, shown);
                (self.editor.zoom, self.editor.pan) = view;
                ui.ctx().request_discard("the view glides to its fit");
            }
        }
        // The editor may fit the drawing then, from the next frame on.
        self.fit_asked = response.response.double_clicked();
        if self.suggest_mechanism {
            // So does the Apply button beside a selected reaction arrow.
            self.mechanism_requested |=
                self.mechanism
                    .show(&self.editor, ui, response.response.rect);
        } else {
            self.mechanism.clear();
        }
        self.paste_shortcut.release(ui.ctx());
        if let Some(fit) = self.auto_fit.as_mut().filter(|_| fitting) {
            fit.view = Some((self.editor.zoom, self.editor.pan));
            // Edits made before (from the 3D view) were fitted with the rest.
            fit.drawing =
                (self.editor.molecule != self.saved).then(|| self.editor.molecule.clone());
        }
        response
    }

    /// Whether the 2D view is still the automatic fit of [`Document::show`]: the user has not
    /// zoomed, panned or (since the drawing was fitted) edited since it was opened. A
    /// package saved then does not keep the zoom and pan, which are not the user's (or never
    /// fitted, the drawing not shown yet), so that the drawing is fitted when it is opened.
    fn view_is_fitted(&self) -> bool {
        static OPENED: std::sync::LazyLock<(f32, egui::Vec2)> = std::sync::LazyLock::new(|| {
            let editor = ChemStructEditor::default();
            (editor.zoom, editor.pan)
        });
        let view = (self.editor.zoom, self.editor.pan);
        self.auto_fit.as_ref().is_some_and(|fit| match fit.view {
            Some(fitted) => {
                fitted == view
                    && self.editor.molecule == *fit.drawing.as_ref().unwrap_or(&self.saved)
            }
            // Not fitted yet, the 2D view not shown: an edit made meanwhile (from the 3D view,
            // say, laying the model out in 2D) is fitted with the rest when it is shown.
            None => view == *OPENED,
        })
    }

    /// Whether Ctrl+V was pressed on the canvas since last asked; the caller pastes with
    /// [`crate::ole::paste`] (Edit > Paste), which reports to the status bar.
    pub fn take_paste_request(&mut self) -> bool {
        std::mem::take(&mut self.paste_requested)
    }

    /// The text that Ctrl+V brought, for that paste (none on Windows, or from the menu).
    pub fn take_pasted_text(&mut self) -> Option<String> {
        self.paste_shortcut.text()
    }

    /// Whether Ctrl+Enter was pressed on the canvas, or the suggestion's Apply button clicked,
    /// since last asked; the caller puts the suggested curly arrows in ([`crate::ui::Command::ApplyMechanism`]).
    pub fn take_mechanism_request(&mut self) -> bool {
        std::mem::take(&mut self.mechanism_requested)
    }

    /// The Ctrl+C or Ctrl+X pressed on the canvas this frame, if any (see [`Document::show`]).
    pub fn take_clipboard_request(&mut self) -> Option<crate::ole::Clip> {
        self.clipboard_request.take()
    }

    /// Bring the assembly's monomer that follows the 3D model up to date with it, as one
    /// assembly undo step ([`crate::assembly::AssemblyState::follow_model`]): cheap while the
    /// model is as last seen, and nothing while it is being made or optimised (there is no
    /// finished model then). What it did, if anything.
    pub fn follow_3d_model(&mut self) -> Option<crate::assembly::Followed> {
        let job = &self.three_d;
        self.assembly.follow_model(crate::assembly::ModelSource {
            model: job.model()?,
            segments: &job.edit.segments,
            drawing_atoms: job.drawing_atoms(),
            revision: job.edit.revision(),
        })
    }

    /// Whether the document's file is out of date: the structure differs from what was last
    /// opened or saved (and, for a package, the assembly, the 3D model, and the conformer
    /// search and scan: one that has ended since is a change; for an embedded 3D model, the
    /// model or how it is shown, as [`Embedded3d`] tells), so that saving to it is called for.
    /// A CDX/CDXML file holds none of the rest, so it does not count here: it is
    /// [`Document::unheld_work`], which saving as a package keeps (see
    /// [`Document::has_unsaved_work`] for both).
    pub fn is_dirty(&self) -> bool {
        // Brought back after a crash: nothing of it is in its file until it is saved.
        self.recovery.restored
            || self.editor.molecule != self.saved
            || (self.format == Format::Package
                && (self.assembly.design != self.saved_assembly
                    || (self.embedded.is_none()
                        && (self.three_d.differs_from(self.saved_3d.as_ref())
                            || self.finished_results() != self.saved_results))))
            || self
                .embedded
                .as_ref()
                .and_then(|e| e.model3d.as_ref())
                .is_some_and(|e| e.changed(self.three_d.model()))
    }

    /// Whether anything of the document would be lost by closing it: its file is out of date
    /// ([`Document::is_dirty`]), or it has work its file cannot hold
    /// ([`Document::unheld_work`]). Closing asks about it, the tab and the window title mark
    /// it, and autosave keeps a copy of it.
    pub fn has_unsaved_work(&self) -> bool {
        self.is_dirty() || !self.unheld_work().is_empty()
    }

    /// What a CDX/CDXML document has made that its file cannot hold, in the order of
    /// [`Document::left_out_of`]: a 3D model, an assembly not in an `.odasm` file as it is
    /// (see [`Document::assembly_in_own_file`]), a finished conformer search or scan. Saving
    /// the drawing to its file leaves them so; saving the document as a package keeps them.
    /// Nothing for a package (whose changes [`Document::is_dirty`] tells) or an embedded
    /// object (written back into its Office document as it is).
    pub fn unheld_work(&self) -> Vec<LeftOut> {
        if !Format::CHEMDRAW.contains(&self.format) || self.embedded.is_some() {
            return Vec::new();
        }
        let results = self.finished_results();
        [
            (
                self.three_d.differs_from(self.saved_3d.as_ref()),
                LeftOut::Model3d,
            ),
            (
                self.assembly.design != self.saved_assembly,
                LeftOut::Assembly,
            ),
            (
                results.conformers != self.saved_results.conformers,
                LeftOut::Conformers,
            ),
            (results.dimers != self.saved_results.dimers, LeftOut::Dimers),
            (results.scan != self.saved_results.scan, LeftOut::Scan),
        ]
        .into_iter()
        .filter_map(|(has, part)| has.then_some(part))
        .collect()
    }

    /// The assembly as it is has just been saved to, or opened from, an `.odasm` file. A CDX/CDXML
    /// document keeps its assembly there, so it is no longer work to save (see
    /// [`Document::unheld_work`]); a package document's is still to be saved in the package.
    pub fn assembly_in_own_file(&mut self) {
        if Format::CHEMDRAW.contains(&self.format) {
            self.saved_assembly = self.assembly.design.clone();
        }
    }

    /// Hold nothing but the drawing as saved, as a CDX/CDXML file does: the 3D model, the
    /// assembly and the results the document has are then work still to be saved (see
    /// [`Document::unheld_work`]).
    fn hold_drawing_only(&mut self) {
        self.saved_3d = None;
        self.saved_assembly = Design::default();
        self.saved_results = SavedResults::default();
    }

    /// What the document has that a file in `format` does not hold, so saving it there leaves
    /// it out (for the status bar after saving, which suggests a package). Nothing for a
    /// package, which holds the drawing, the assembly, the 3D model and the last conformer
    /// search and scan (once they have ended: see [`Saved::note`] for one still running). A
    /// CDX/CDXML document's assembly is saved to an `.odasm` file of its own, but not to the
    /// drawing's file, so it is listed.
    pub fn left_out_of(&self, format: Format) -> Vec<LeftOut> {
        if !Format::CHEMDRAW.contains(&format) {
            return Vec::new();
        }
        [
            (self.three_d.model().is_some(), LeftOut::Model3d),
            (!self.assembly.is_empty(), LeftOut::Assembly),
            (self.conformers.is_some(), LeftOut::Conformers),
            (self.dimers.is_some(), LeftOut::Dimers),
            (self.scan.is_some(), LeftOut::Scan),
        ]
        .into_iter()
        .filter_map(|(has, part)| has.then_some(part))
        .collect()
    }

    /// Whether a job of this document is running that quitting would end. These results are
    /// not in the drawing, so [`Document::is_dirty`] says nothing about them.
    pub fn has_running_work(&self) -> bool {
        self.three_d.is_running()
            || self.scan.as_ref().is_some_and(crate::scan::Run::is_running)
            || self
                .conformers
                .as_ref()
                .is_some_and(crate::conformer::Run::is_running)
            || self
                .dimers
                .as_ref()
                .is_some_and(crate::dimer::Run::is_running)
            || self
                .softcore
                .as_ref()
                .is_some_and(crate::softcore::Run::is_running)
    }

    /// Whether a push is moving the 3D model (see [`crate::push`]): the model is not to be
    /// edited meanwhile.
    pub fn is_pushing(&self) -> bool {
        self.push.as_ref().is_some_and(crate::push::Run::is_running)
    }

    /// Move the 3D model to where its push has got, `coords`: the whole run is one undoable
    /// step. Nothing moves when the model is no longer the structure pushed.
    pub fn apply_push_frame(&mut self, coords: Vec<[f64; 3]>) {
        let Some(run) = &mut self.push else {
            return;
        };
        let Some((model, edit3d)) = self.three_d.model_and_edit() else {
            return;
        };
        if run.fits(model) {
            let label = run.kind.undo_label();
            run.step.apply(model, edit3d, coords, label);
        }
    }

    /// End the push at once, if one runs, keeping where the model has got (one undoable
    /// step). The status message, when there was a push.
    pub fn finish_push(&mut self) -> Option<String> {
        let polled = self.push.as_mut()?.poll();
        if let Some(coords) = polled.coords {
            self.apply_push_frame(coords);
        }
        // Dropping the run stops it; what it does after this is not taken.
        self.push = None;
        Some(t!("three_d.push.status.stopped").to_owned())
    }

    /// An untitled document nobody has drawn in: opening a file replaces it.
    pub fn is_pristine(&self) -> bool {
        self.path.is_none()
            && self.editor.molecule.draws_nothing()
            && self.editor.undo_stack.is_empty()
    }

    /// The tab's title: the file name, or "Untitled N".
    pub fn title(&self) -> String {
        if let Some(e) = &self.embedded {
            return if e.document.is_empty() {
                t!("document.embedded", app = e.container)
            } else {
                t!(
                    "document.embedded_named",
                    app = e.container,
                    name = e.document
                )
            };
        }
        match self.path.as_deref().and_then(Path::file_name) {
            Some(name) => name.to_string_lossy().into_owned(),
            None => t!("document.untitled", number = self.untitled_number),
        }
    }

    /// Save to `path` in `format`, which become the document's from now on. A package holds
    /// the assembly, the 3D model, the calculation results and the view too; CDX and CDXML
    /// only the drawing (the rest stays [`Document::unheld_work`]).
    pub fn save_as(&mut self, path: &Path, format: Format) -> Result<Saved, io::Error> {
        let mut done = Saved::default();
        let was_package = self.format == Format::Package;
        match format {
            Format::Package => {
                let (saving, running) = self.to_package();
                package::save(path, &saving)?;
                done = running;
                self.saved_3d = saving.model3d;
                self.saved_results = self.finished_results();
            }
            Format::Cdx | Format::Cdxml => {
                io::save(path, format, &self.editor.molecule, self.original())?
            }
        }
        // What the package held, the ChemDraw file does not. (One that was a ChemDraw
        // document already keeps the assembly saved to its `.odasm` file.)
        if was_package && format != Format::Package {
            self.hold_drawing_only();
        }
        self.path = Some(path.to_owned());
        self.format = format;
        self.imported_3d = None;
        self.recovery.restored = false;
        self.saved = self.editor.molecule.clone();
        if format == Format::Package {
            self.saved_assembly = self.assembly.design.clone();
        }
        Ok(done)
    }

    /// Save to the document's own path; `Ok(None)` when it has none yet, or only the 3D file
    /// it was read from (ask for one).
    pub fn save(&mut self) -> Result<Option<Saved>, io::Error> {
        let Some(path) = self.path.clone().filter(|_| self.imported_3d.is_none()) else {
            return Ok(None);
        };
        self.save_as(&path, self.format).map(Some)
    }
}

/// A save that was made: what it left out, for the status bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Saved {
    /// The 3D task that was running: its work is not in the file (a model being generated
    /// is not saved, but the one it is to replace is; one being optimised is saved as it was
    /// before).
    pub running_3d: Option<Task>,
    /// A generation was running and the file holds the model it is to replace.
    pub kept_previous_3d: bool,
    /// A conformer search was running: the file has no conformer search (the one it ran
    /// after is gone from the document).
    pub running_conformers: bool,
    /// A dimer search was running: the file has no dimer search.
    pub running_dimers: bool,
    /// A scan was running: the file has no scan.
    pub running_scan: bool,
}

impl Saved {
    /// What to add to the status bar's "Saved …": empty when the file holds everything.
    pub fn note(&self) -> String {
        let mut note = String::from(match self.running_3d {
            Some(Task::Generate) if self.kept_previous_3d => {
                t!("io.package.saved_before_generating_3d")
            }
            Some(Task::Generate) => t!("io.package.saved_without_generating_3d"),
            Some(Task::Optimize) => t!("io.package.saved_before_optimizing_3d"),
            None => "",
        });
        if self.running_conformers {
            note.push_str(t!("io.package.saved_without_running_conformers"));
        }
        if self.running_dimers {
            note.push_str(t!("io.package.saved_without_running_dimers"));
        }
        if self.running_scan {
            note.push_str(t!("io.package.saved_without_running_scan"));
        }
        note
    }
}

/// Which conformer search and scan a package document's file holds (see
/// [`Document::is_dirty`]): their runs' ids, `None` for none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct SavedResults {
    conformers: Option<u64>,
    dimers: Option<u64>,
    scan: Option<u64>,
}

/// The state of [`Document::show`]'s automatic fit.
#[derive(Debug, Default)]
struct AutoFit {
    /// The canvas size the drawing was last fitted to.
    size: Option<egui::Vec2>,
    /// The zoom and pan that fit produced; any other means the user moved the view.
    view: Option<(f32, egui::Vec2)>,
    /// The drawing that was fitted when it was no longer the one opened or saved (edited
    /// before the 2D view was first shown); any other drawing means the user edited it.
    drawing: Option<Molecule>,
}

fn editor(config: &Config) -> ChemStructEditor {
    let mut editor = ChemStructEditor::default();
    editor.config = config.clone();
    editor
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn untitled_documents_are_numbered() {
        let doc = Document::new(&Config::default(), 3);
        assert_eq!(doc.title(), "Untitled 3");
        assert!(!doc.is_dirty());
        assert!(doc.is_pristine());
    }

    #[test]
    fn saving_without_a_path_asks_for_one() {
        let mut doc = Document::new(&Config::default(), 1);
        assert!(doc.save().unwrap().is_none());
    }

    #[test]
    fn save_as_names_the_document_and_clears_dirty() {
        let dir = std::env::temp_dir().join(format!("odc-doc-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("drawn.cdx");

        let mut doc = Document::new(&Config::default(), 1);
        doc.editor.molecule.add_atom("C".to_owned(), [0.0, 0.0], 0);
        assert!(doc.is_dirty());
        doc.save_as(&path, Format::Cdx).unwrap();

        assert_eq!(doc.title(), "drawn.cdx");
        assert!(!doc.is_dirty());
        assert_eq!(io::load(&path).unwrap().molecule.atoms.len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A design with one monomer placed twice by hand: something to save.
    fn small_design() -> Design {
        use crate::assembly::math::Rigid;
        use crate::assembly::{Component, Instance};
        let atom = |element: &str, pos| Atom3d {
            element: element.into(),
            pos,
            ..Default::default()
        };
        let placed = |x| Instance {
            component: 0,
            transform: Rigid::translation([x, 0.0, 0.0]),
        };
        Design {
            components: vec![Component {
                name: "water".into(),
                atoms: vec![
                    atom("O", [0.0, 0.0, 0.0]),
                    atom("H", [0.96, 0.0, 0.0]),
                    atom("H", [-0.24, 0.93, 0.0]),
                ],
                bonds: vec![
                    Bond3d {
                        begin: 0,
                        end: 1,
                        order: 1,
                        ..Default::default()
                    },
                    Bond3d {
                        begin: 0,
                        end: 2,
                        order: 1,
                        ..Default::default()
                    },
                ],
                orient: None,
                ..Default::default()
            }],
            manual: vec![placed(0.0), placed(3.0)],
            ..Default::default()
        }
    }

    /// A CDX/CDXML file holds only the drawing: what else the document has is listed as left
    /// out, in order. Nothing is listed for a package.
    #[test]
    fn a_chemdraw_file_leaves_out_the_3d_model_assembly_and_results() {
        let mut doc = Document::new(&Config::default(), 1);
        for format in Format::ALL {
            assert!(doc.left_out_of(format).is_empty(), "a drawing alone");
        }

        let model = crate::conformer::tests::butane(crate::three_d::ForceField::Uff);
        doc.three_d = Job::with_model(model, &doc.editor.molecule);
        doc.assembly.replace(small_design());
        doc.conformers = Some(crate::conformer::Run::running_for_test());
        doc.scan = Some(crate::scan::Run::running_for_test());
        let all = vec![
            LeftOut::Model3d,
            LeftOut::Assembly,
            LeftOut::Conformers,
            LeftOut::Scan,
        ];
        assert_eq!(doc.left_out_of(Format::Cdx), all);
        assert_eq!(doc.left_out_of(Format::Cdxml), all);
        assert!(doc.left_out_of(Format::Package).is_empty());

        doc.three_d = Job::default();
        doc.conformers = None;
        assert_eq!(
            doc.left_out_of(Format::Cdxml),
            vec![LeftOut::Assembly, LeftOut::Scan]
        );
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("odc-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A ChemDraw document pasted into a new drawing is taken as it is, with what the editor
    /// does not show, as one undo step; undone, nothing of it is left. A drawing that has
    /// something keeps its own.
    #[test]
    fn a_document_pasted_into_an_empty_drawing_is_kept_whole() {
        let mut mol = Molecule::default();
        mol.add_atom("O".into(), [40.0, 30.0], 0);
        let cdx = io::encode(Format::Cdx, &mol, None).unwrap();
        let mut doc = Document::new(&Config::default(), 1);
        assert!(doc.takes_document());
        assert!(doc.take_pasted(io::decode(Format::Cdx, &cdx).unwrap()));
        assert_eq!(doc.editor.molecule.atoms[0].pos, [40.0, 30.0]);
        assert_eq!(doc.editor.selected_atoms.len(), 1);
        assert!(doc.original().is_some() && doc.is_dirty());
        assert!(!doc.takes_document());
        assert!(doc.editor.undo());
        assert!(doc.editor.molecule.draws_nothing() && doc.original().is_none());
        assert!(doc.takes_document(), "ready for another");
    }

    /// A ChemDraw file with a hidden object, drawn on, given an assembly and a view, saved as
    /// a package: opening it brings all of it back as it was, unedited.
    #[test]
    fn a_package_brings_back_the_drawing_the_hidden_objects_the_assembly_and_the_view() {
        use chembuider_rs::molecule::cdx_codec::{self, CdxObject};
        let dir = temp_dir("package-round-trip");
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/ReactionAnalysis.cdx");
        // The sample's own unread object, a reaction scheme, has no appearance to hide: a table
        // does.
        let mut tree = cdx_codec::parse(&std::fs::read(sample).unwrap()).unwrap();
        const OBJ_PAGE: u16 = 0x8001;
        const OBJ_TABLE: u16 = 0x8016;
        let page = tree.children.iter_mut().find(|c| c.tag == OBJ_PAGE);
        page.unwrap()
            .children
            .push(CdxObject::new(OBJ_TABLE, 90_000));
        let source = dir.join("source.cdx");
        std::fs::write(&source, cdx_codec::write(&tree)).unwrap();
        let loaded = io::load(&source).unwrap();
        assert_eq!(loaded.other_objects, 1, "the table is a hidden object");
        let mut doc = Document::from_loaded(&Config::default(), &source, Format::Cdx, loaded);
        let mol = &mut doc.editor.molecule;
        let c1 = mol.add_atom("C".to_owned(), [30.0, 0.0], 0);
        let c2 = mol.add_atom("N".to_owned(), [31.3, 0.75], 0);
        mol.add_bond(c1, c2, chembuider_rs::BondOrder::Double);
        mol.add_arrow(
            [34.0, 0.0],
            [38.5, 0.0],
            chembuider_rs::molecule::ArrowKind::Equilibrium,
        );
        mol.add_text([34.5, -0.6], "H_2O\nΔ");
        doc.assembly.replace(small_design());
        doc.editor.zoom = 1.75;
        doc.editor.pan = egui::vec2(-120.5, 42.25);
        doc.view = ViewMode::Assembly;
        let before = doc.editor.molecule.clone();

        let path = dir.join("scheme.odchem");
        doc.save_as(&path, Format::Package).unwrap();
        assert!(!doc.is_dirty());
        assert_eq!(doc.title(), "scheme.odchem");

        let opened =
            Document::from_package(&Config::default(), &path, package::load(&path).unwrap());
        // The drawing is exactly what was saved (its CDXML carries the molecule itself; see
        // `crate::io`), with ChemDraw's hidden object still there.
        assert_eq!(opened.editor.molecule, before);
        assert_eq!(opened.other_objects, doc.other_objects);
        assert_eq!(opened.assembly.design, doc.assembly.design);
        assert_eq!(opened.view, ViewMode::Assembly);
        assert_eq!(opened.format, Format::Package);
        assert_eq!(opened.path.as_deref(), Some(path.as_path()));
        assert!(!opened.is_dirty());
        assert!(!opened.assembly.can_undo(), "opening is not an undo step");

        // The view stays where it was saved: the drawing is not fitted to the canvas.
        let mut opened = opened;
        let ctx = egui::Context::default();
        for width in [1200.0, 1200.0, 700.0] {
            frame(&ctx, &mut opened, width);
        }
        assert_eq!(opened.editor.zoom, 1.75);
        assert_eq!(opened.editor.pan, egui::vec2(-120.5, 42.25));

        // Saved again as CDXML, the drawing is still exact and the hidden object still ChemDraw's.
        let cdxml = dir.join("scheme.cdxml");
        opened.save_as(&cdxml, Format::Cdxml).unwrap();
        let reloaded = io::load(&cdxml).unwrap();
        assert_eq!(reloaded.molecule, before);
        assert_eq!(reloaded.other_objects, doc.other_objects);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The assembly is part of a package document: changing it is an unsaved change, and
    /// saving saves it. A CDX/CDXML file does not hold it, so there it leaves the file up to
    /// date but is work still to be saved (as a package, or to an `.odasm` file of its own).
    #[test]
    fn an_assembly_change_is_unsaved_in_a_package_and_unheld_beside_a_chemdraw_file() {
        let dir = temp_dir("package-dirty");
        let mut doc = Document::new(&Config::default(), 1);
        assert_eq!(doc.format, Format::Package, "new documents are packages");
        doc.assembly.replace(small_design());
        assert!(doc.is_dirty());
        let path = dir.join("a.odchem");
        doc.save_as(&path, Format::Package).unwrap();
        assert!(!doc.is_dirty());
        doc.assembly.edit(|d| d.manual.pop());
        assert!(doc.is_dirty(), "removing a molecule is an edit");
        doc.assembly.undo();
        assert!(!doc.is_dirty(), "undone back to what was saved");
        doc.assembly.edit(|d| d.manual.pop());
        assert!(doc.save().unwrap().is_some());
        assert!(!doc.is_dirty());
        assert_eq!(package::load(&path).unwrap().assembly.manual.len(), 1);

        let cdxml = dir.join("b.cdxml");
        let mut doc = Document::new(&Config::default(), 2);
        doc.editor.molecule.add_atom("C".to_owned(), [0.0, 0.0], 0);
        doc.save_as(&cdxml, Format::Cdxml).unwrap();
        assert!(!doc.has_unsaved_work());
        doc.assembly.replace(small_design());
        assert!(!doc.is_dirty(), "a CDXML file does not hold the assembly");
        assert_eq!(doc.unheld_work(), vec![LeftOut::Assembly]);
        assert!(doc.has_unsaved_work(), "closing asks about it");
        // Saved to an `.odasm` file of its own, it is kept; edited again, it is not.
        doc.assembly_in_own_file();
        assert!(!doc.has_unsaved_work());
        doc.assembly.edit(|d| d.manual.pop());
        assert!(doc.has_unsaved_work());
        doc.assembly_in_own_file();
        // Saving the drawing again keeps the assembly's own file as it was.
        doc.save().unwrap();
        assert!(!doc.has_unsaved_work());
        doc.assembly.undo();
        assert_eq!(doc.unheld_work(), vec![LeftOut::Assembly]);
        // Saved as a package from then on, it holds the assembly.
        doc.save_as(&dir.join("b.odchem"), Format::Package).unwrap();
        assert!(!doc.has_unsaved_work());
        doc.assembly.edit(|d| d.manual.pop());
        assert!(doc.is_dirty());
        assert!(doc.unheld_work().is_empty(), "a package holds everything");
        // A package document's `.odasm` file is not its file: still to be saved.
        doc.assembly_in_own_file();
        assert!(doc.is_dirty());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A ChemDraw file opened and given a 3D model: the file is up to date, but the model is
    /// work it cannot hold, so closing asks about it. Saving the drawing to a ChemDraw file
    /// leaves it so; saving as a package keeps it, and a ChemDraw file saved after that does
    /// not hold it again.
    #[test]
    fn a_3d_model_beside_a_chemdraw_file_is_unsaved_until_saved_in_a_package() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/ReactionAnalysis.cdx");
        let loaded = io::load(&source).unwrap();
        let mut doc = Document::from_loaded(&Config::default(), &source, Format::Cdx, loaded);
        assert!(!doc.has_unsaved_work(), "opening is no change");

        let model = crate::conformer::tests::butane(crate::three_d::ForceField::Uff);
        doc.three_d = Job::with_model(model, &doc.editor.molecule);
        assert!(!doc.is_dirty(), "the file is up to date");
        assert_eq!(doc.unheld_work(), vec![LeftOut::Model3d]);
        assert!(doc.has_unsaved_work());

        let dir = temp_dir("chemdraw-3d-unheld");
        let cdx = dir.join("reaction.cdx");
        doc.editor.molecule.add_atom("C".to_owned(), [30.0, 0.0], 0);
        doc.save_as(&cdx, Format::Cdx).unwrap();
        assert!(!doc.is_dirty(), "the drawing is saved");
        assert_eq!(
            doc.unheld_work(),
            vec![LeftOut::Model3d],
            "the model is not"
        );

        let package = dir.join("reaction.odchem");
        doc.save_as(&package, Format::Package).unwrap();
        assert!(!doc.has_unsaved_work());
        assert!(reopened(&package).three_d.model().is_some());

        // Back to a ChemDraw file: the package's model is not in it.
        doc.save_as(&dir.join("again.cdxml"), Format::Cdxml)
            .unwrap();
        assert!(!doc.is_dirty());
        assert_eq!(doc.unheld_work(), vec![LeftOut::Model3d]);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A CDX document restored after a crash brings back its 3D model, assembly and results
    /// from the copy, as work its file does not hold: saving the drawing to it leaves them
    /// unsaved, saving as a package does not.
    #[test]
    fn a_restored_chemdraw_document_keeps_its_3d_work_unsaved_until_saved_in_a_package() {
        let mut doc = with_results();
        doc.assembly.replace(small_design());
        let (saving, _) = doc.to_package();
        let dir = temp_dir("chemdraw-restored");
        let copy = dir.join("copy.odchem");
        std::fs::write(&copy, package::encode(&saving).unwrap()).unwrap();
        let cdx = dir.join("butane.cdx");

        let mut restored = Document::recovered(
            &Config::default(),
            package::load(&copy).unwrap(),
            Some(cdx.clone()),
            Format::Cdx,
            false,
            0,
        );
        assert_eq!(restored.format, Format::Cdx);
        assert_eq!(restored.path.as_deref(), Some(cdx.as_path()));
        assert_eq!(restored.three_d.model(), doc.three_d.model());
        assert_eq!(restored.assembly.design, doc.assembly.design);
        assert!(restored.conformers.is_some() && restored.scan.is_some());
        let all = vec![
            LeftOut::Model3d,
            LeftOut::Assembly,
            LeftOut::Conformers,
            LeftOut::Scan,
        ];
        assert!(restored.is_dirty());
        assert_eq!(restored.unheld_work(), all);

        restored.save().unwrap().expect("saved to its own file");
        assert!(!restored.is_dirty());
        assert_eq!(restored.unheld_work(), all, "a CDX file holds none of it");
        restored
            .save_as(&dir.join("butane.odchem"), Format::Package)
            .unwrap();
        assert!(!restored.has_unsaved_work());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A save that fails leaves the file it would have replaced as it was, and the document
    /// unsaved.
    #[test]
    fn a_failed_save_keeps_the_file_and_the_unsaved_changes() {
        let dir = temp_dir("package-failed-save");
        let path = dir.join("kept.odchem");
        let mut doc = Document::new(&Config::default(), 1);
        doc.editor.molecule.add_atom("C".to_owned(), [0.0, 0.0], 0);
        doc.save_as(&path, Format::Package).unwrap();
        let before = std::fs::read(&path).unwrap();
        doc.editor.molecule.add_atom("O".to_owned(), [1.3, 0.0], 0);

        // Make the save fail: on Windows another program holds the file open without letting
        // it be replaced; elsewhere the folder cannot be written to.
        #[cfg(windows)]
        let _held = {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 1;
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&path)
                .unwrap()
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
            if std::fs::write(dir.join("probe"), b"").is_ok() {
                // Run as root: nothing can be made to fail this way.
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).ok();
                std::fs::remove_dir_all(&dir).ok();
                return;
            }
        }
        assert!(doc.save().is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(doc.is_dirty());
        assert_eq!(
            package::load(&path).unwrap().drawing.molecule.atoms.len(),
            1
        );
        #[cfg(windows)]
        drop(_held);
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(left.len(), 1, "no temporary file is left behind");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A 3D file is never written back: saving it goes to a new file, a package by default.
    #[test]
    fn a_3d_file_saves_to_a_new_package() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/ethanol.xyz");
        let opened = io::load_3d(&path).unwrap();
        let mut doc = Document::from_structure_3d(&Config::default(), &path, Format3d::Xyz, opened);
        assert_eq!(doc.format, Format::Package);
        assert!(doc.save().unwrap().is_none(), "asks for a file");
    }

    /// Ethanol and, apart from it, ammonia, drawn after an atom since deleted (so the ids do
    /// not start at 1, and reading the package's CDXML back numbers them afresh) and away
    /// from the page's corner (so reading it back moves the drawing): ethanol's C, C, O and
    /// the N.
    fn ethanol_and_ammonia(doc: &mut Document) -> [u32; 4] {
        let mol = &mut doc.editor.molecule;
        let gone = mol.add_atom("S".to_owned(), [40.0, 40.0], 0);
        let c1 = mol.add_atom("C".to_owned(), [10.25, 7.5], 0);
        let c2 = mol.add_atom("C".to_owned(), [11.55, 8.25], 0);
        let o = mol.add_atom("O".to_owned(), [12.85, 7.5], 0);
        mol.add_bond(c1, c2, chembuider_rs::BondOrder::Single);
        mol.add_bond(c2, o, chembuider_rs::BondOrder::Single);
        let n = mol.add_atom("N".to_owned(), [16.0, 7.5], 0);
        mol.remove_atom(gone);
        [c1, c2, o, n]
    }

    /// Generate the model of `scope` of the drawing (all of it for `None`), as 3D化 does.
    fn generate(doc: &mut Document, scope: Option<Vec<u32>>) {
        doc.three_d
            .generate_part(&doc.editor.molecule, scope, &Config::default());
        let message = loop {
            if let Some(message) = doc.three_d.poll() {
                break message;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert!(doc.three_d.model().is_some(), "{message}");
    }

    fn reopened(path: &Path) -> Document {
        Document::from_package(&Config::default(), path, package::load(path).unwrap())
    }

    /// A package with a part a later version wrote, opened, edited and saved again (as a
    /// CDXML file in between, which cannot hold it): the part is still in the package, byte
    /// for byte.
    #[test]
    fn a_package_saved_again_keeps_the_parts_a_later_version_wrote() {
        let dir = temp_dir("package-unknown-parts");
        let path = dir.join("later.odchem");
        let mut doc = Document::new(&Config::default(), 1);
        ethanol_and_ammonia(&mut doc);
        doc.save_as(&path, Format::Package).unwrap();
        // The same file with a part added, as a later version would have written it.
        let later: &[u8] = b"{\"from\": \"a later version\"}\r\n\x00";
        let mut writer = package::Writer::new();
        let mut reader = package::Reader::new(std::fs::read(&path).unwrap()).unwrap();
        for name in reader.manifest().parts.clone() {
            writer.add(&name, reader.part(&name).unwrap().unwrap());
        }
        writer.add("later/extra.json", later);
        std::fs::write(&path, writer.finish().unwrap()).unwrap();

        let mut doc = reopened(&path);
        let mol = &mut doc.editor.molecule;
        mol.add_atom("Cl".to_owned(), [20.0, 7.5], 0);
        doc.save_as(&dir.join("later.cdxml"), Format::Cdxml)
            .unwrap();
        doc.save_as(&path, Format::Package).unwrap();

        let mut reader = package::Reader::new(std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(reader.part("later/extra.json").unwrap().unwrap(), later);
        let saved = package::load(&path).unwrap();
        assert_eq!(saved.drawing.molecule.atoms.len(), 5, "the edit is saved");
        assert_eq!(saved.unknown_parts.len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A generated model with restraints, a fixed atom and its switches turned, saved in the
    /// 3D view: opening the package brings back the same model, current with the drawing
    /// (which the package's extended CDXML brings back with its ids), still knowing which
    /// drawing atom each of its atoms is, and shown in the 3D view from the camera it was
    /// saved with.
    #[test]
    fn a_package_brings_back_the_3d_model_its_restraints_and_its_camera() {
        let dir = temp_dir("package-3d");
        let mut doc = Document::new(&Config::default(), 1);
        let [c1, ..] = ethanol_and_ammonia(&mut doc);
        doc.three_d.force_field = crate::three_d::ForceField::Uff;
        generate(&mut doc, None);
        doc.three_d.force_field = crate::three_d::ForceField::Mmff94s;
        let edit = &mut doc.three_d.edit;
        edit.constrain(&[0, 1, 2], 109.5);
        edit.constrain(&[1, 2], 1.43);
        edit.constrain(&[4], 0.0);
        edit.anchor = Some(1);
        edit.use_constraints = false;
        edit.lock_on_set = false;
        doc.view = ViewMode::ThreeD;
        let camera = CameraState {
            center: [0.1, -0.2, 0.05],
            rotation: [0.5, 0.5, -0.5, 0.5],
            radius: 1.75,
        };
        doc.camera3d = Some(camera);
        assert!(doc.is_dirty(), "a new model is an unsaved change");

        let path = dir.join("ethanol.odchem");
        let saved = doc.save_as(&path, Format::Package).unwrap();
        assert_eq!(saved, Saved::default(), "nothing left out");
        assert_eq!(saved.note(), "");
        assert!(!doc.is_dirty());

        let opened = reopened(&path);
        // The drawing comes back as it was, ids and all, so the model names the atoms it
        // named before saving (`Saved3d::rebase` has nothing to re-point).
        assert_eq!(opened.editor.molecule, doc.editor.molecule);
        assert_eq!(opened.three_d.to_saved(), doc.three_d.to_saved());
        let (model, job) = (doc.three_d.model().unwrap(), &opened.three_d);
        assert_eq!(job.model(), Some(model), "the same model");
        assert_eq!(job.model().unwrap().energy, model.energy);
        assert_eq!(job.model().unwrap().force_field, model.force_field);
        assert_eq!(job.force_field, crate::three_d::ForceField::Mmff94s);
        assert_eq!(job.solvation, doc.three_d.solvation);
        assert_eq!(job.edit.constraints, doc.three_d.edit.constraints);
        assert_eq!(job.edit.anchor, Some(1));
        assert!(!job.edit.use_constraints && !job.edit.lock_on_set);
        assert!(!job.edit.can_undo(), "opening is not an undo step");
        assert!(!job.is_stale(&opened.editor.molecule), "current as saved");
        assert_eq!(
            crate::three_d::to_2d::availability(job, &opened.editor.molecule),
            Ok(()),
            "the reopened model can still be laid out in 2D keeping its conformation"
        );
        // The model's heavy atoms are the drawing's; its hydrogens none.
        let sources = job.drawing_atoms().expect("the drawing atoms are known");
        let model = job.model().unwrap();
        for (i, id) in sources.iter().enumerate() {
            match id {
                Some(id) => {
                    let atom = opened.editor.molecule.atom_by_id(*id).unwrap();
                    assert_eq!(atom.element, model.atoms[i].element);
                }
                None => assert_eq!(model.atoms[i].element, "H"),
            }
        }
        assert_eq!(sources.iter().flatten().count(), 4, "C, C, O and N");
        assert!(!opened.is_dirty());
        assert_eq!(opened.view, ViewMode::ThreeD);
        assert_eq!(opened.camera3d, Some(camera));
        assert!(opened.open_with_camera);

        // Editing the drawing makes the model stale, as before saving.
        let first = sources[0].unwrap();
        let mut opened = opened;
        assert_eq!(first, c1, "the drawing keeps its ids");
        let cl = opened
            .editor
            .molecule
            .add_atom("Cl".to_owned(), [0.0, 0.0], 0);
        opened
            .editor
            .molecule
            .add_bond(first, cl, chembuider_rs::BondOrder::Single);
        assert!(opened.three_d.is_stale(&opened.editor.molecule));

        // A restraint let go is an unsaved change; so is moving an atom.
        let mut opened = reopened(&path);
        opened.three_d.edit.constraints.pop();
        assert!(opened.is_dirty());
        let mut opened = reopened(&path);
        let model = opened.three_d.model_mut().unwrap();
        let mut coords = crate::three_d::edit::coords(model);
        coords[3][0] += 0.25;
        crate::three_d::edit::set_coords(model, &coords);
        assert!(opened.is_dirty());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A model of one molecule of the drawing is opened as the model of that molecule:
    /// editing the other leaves it current, editing its own makes it stale.
    #[test]
    fn a_package_keeps_the_part_of_the_drawing_a_model_is_of() {
        let dir = temp_dir("package-3d-part");
        let mut doc = Document::new(&Config::default(), 1);
        let [_, _, o, n] = ethanol_and_ammonia(&mut doc);
        doc.three_d.force_field = crate::three_d::ForceField::Uff;
        generate(&mut doc, Some(vec![n]));
        assert_eq!(doc.three_d.model().unwrap().formula, "H3N");
        assert_eq!(doc.three_d.scope(), Some(&[n][..]));
        let path = dir.join("part.odchem");
        doc.save_as(&path, Format::Package).unwrap();

        let mut opened = reopened(&path);
        assert_eq!(opened.three_d.to_saved(), doc.three_d.to_saved());
        let scope = opened.three_d.scope().expect("a part").to_vec();
        assert_eq!(scope, [n]);
        let drawing = &opened.editor.molecule;
        assert_eq!(drawing.atom_by_id(scope[0]).unwrap().element, "N");
        assert!(!opened.three_d.is_stale(drawing));
        // The ethanol is another molecule.
        let oxygen = drawing.atoms.iter().find(|a| a.element == "O").unwrap().id;
        assert_eq!(oxygen, o);
        let c = opened
            .editor
            .molecule
            .add_atom("C".to_owned(), [14.0, 6.0], 0);
        opened
            .editor
            .molecule
            .add_bond(oxygen, c, chembuider_rs::BondOrder::Single);
        assert!(!opened.three_d.is_stale(&opened.editor.molecule));
        let c = opened
            .editor
            .molecule
            .add_atom("C".to_owned(), [17.0, 6.0], 0);
        opened
            .editor
            .molecule
            .add_bond(scope[0], c, chembuider_rs::BondOrder::Single);
        assert!(opened.three_d.is_stale(&opened.editor.molecule));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A stale model is saved stale, and opens stale.
    #[test]
    fn a_stale_model_opens_stale() {
        let dir = temp_dir("package-3d-stale");
        let mut doc = Document::new(&Config::default(), 1);
        let [_, _, o, _] = ethanol_and_ammonia(&mut doc);
        doc.three_d.force_field = crate::three_d::ForceField::Uff;
        generate(&mut doc, None);
        let cl = doc
            .editor
            .molecule
            .add_atom("Cl".to_owned(), [14.0, 8.0], 0);
        doc.editor
            .molecule
            .add_bond(o, cl, chembuider_rs::BondOrder::Single);
        assert!(doc.three_d.is_stale(&doc.editor.molecule));
        let path = dir.join("stale.odchem");
        doc.save_as(&path, Format::Package).unwrap();
        let opened = reopened(&path);
        assert_eq!(opened.three_d.model(), doc.three_d.model());
        assert!(opened.three_d.is_stale(&opened.editor.molecule));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Saving while the 3D model is being made: a generation leaves the file without a model,
    /// an optimisation with the model as it was before; the status bar is told either way.
    #[test]
    fn saving_while_3d_work_runs_keeps_what_is_shown_and_says_so() {
        let dir = temp_dir("package-3d-running");
        let mut doc = Document::new(&Config::default(), 1);
        ethanol_and_ammonia(&mut doc);
        doc.three_d.force_field = crate::three_d::ForceField::Uff;
        generate(&mut doc, None);
        let before = doc.three_d.model().unwrap().clone();

        doc.three_d.optimize();
        assert!(doc.three_d.is_running());
        let path = dir.join("running.odchem");
        let saved = doc.save_as(&path, Format::Package).unwrap();
        assert_eq!(saved.running_3d, Some(Task::Optimize));
        assert_eq!(saved.note(), t!("io.package.saved_before_optimizing_3d"));
        assert_eq!(reopened(&path).three_d.model(), Some(&before));

        doc.three_d.poll();
        while doc.three_d.is_running() {
            std::thread::sleep(std::time::Duration::from_millis(10));
            doc.three_d.poll();
        }
        // Generating again: the model it is to replace is what the file keeps.
        let optimized = doc.three_d.model().unwrap().clone();
        doc.three_d
            .generate_part(&doc.editor.molecule, None, &Config::default());
        assert!(doc.three_d.is_running());
        let saved = doc.save_as(&path, Format::Package).unwrap();
        assert_eq!(saved.running_3d, Some(Task::Generate));
        assert_eq!(saved.note(), t!("io.package.saved_before_generating_3d"));
        assert_eq!(reopened(&path).three_d.model(), Some(&optimized));

        // The first generation of a document has nothing to keep.
        let mut fresh = Document::new(&Config::default(), 2);
        ethanol_and_ammonia(&mut fresh);
        fresh
            .three_d
            .generate_part(&fresh.editor.molecule, None, &Config::default());
        let path = dir.join("first.odchem");
        let saved = fresh.save_as(&path, Format::Package).unwrap();
        assert_eq!(saved.running_3d, Some(Task::Generate));
        assert_eq!(saved.note(), t!("io.package.saved_without_generating_3d"));
        assert_eq!(reopened(&path).three_d.model(), None);
        let parts = package::load(&path).unwrap().manifest.parts;
        assert!(
            !parts.iter().any(|p| p.starts_with("model3d/")),
            "{parts:?}"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A document with butane's 3D model, its conformers searched and its C–C–C–C dihedral
    /// scanned (relaxed), both finished.
    pub(crate) fn with_results() -> Document {
        use crate::three_d::ForceField;
        let mut doc = Document::new(&Config::default(), 1);
        let model = crate::conformer::tests::butane(ForceField::Uff);
        doc.three_d = Job::with_model(model.clone(), &doc.editor.molecule);
        let settings = crate::conformer::Settings {
            starts: 6,
            force_field: ForceField::Uff,
            ..Default::default()
        };
        let mut search = crate::conformer::Run::start(&model, settings, &[], &[]).unwrap();
        search.wait();
        assert!(search.conformers.len() >= 2, "anti and gauche");
        doc.conformers = Some(search);
        doc.scan = Some(crate::scan::saved::tests::relaxed_butane_scan(&model));
        doc
    }

    /// The last conformer search and scan are saved finished, and come back so: the windows'
    /// conformers, energies, settings, grid and relaxed structures as they were.
    #[test]
    fn a_package_brings_back_the_last_conformer_search_and_scan() {
        let dir = temp_dir("package-results");
        let mut doc = with_results();
        assert!(doc.is_dirty());
        let path = dir.join("butane.odchem");
        let saved = doc.save_as(&path, Format::Package).unwrap();
        assert_eq!(saved, Saved::default(), "nothing left out");
        assert_eq!(saved.note(), "");
        assert!(!doc.is_dirty());
        assert!(doc.left_out_of(Format::Package).is_empty());

        let opened = reopened(&path);
        assert!(!opened.is_dirty());
        let (search, scan) = (
            opened.conformers.as_ref().expect("the conformer search"),
            opened.scan.as_ref().expect("the scan"),
        );
        let (before_search, before_scan) =
            (doc.conformers.as_ref().unwrap(), doc.scan.as_ref().unwrap());
        assert!(!search.is_running() && !scan.is_running());
        assert_eq!(search.to_saved(), before_search.to_saved());
        assert_eq!(search.conformers, before_search.conformers);
        assert_eq!(search.settings, before_search.settings);
        assert_eq!(search.progress().elapsed, before_search.progress().elapsed);
        assert!(search.fits(opened.three_d.model().unwrap()));
        assert_eq!(scan.to_saved(), before_scan.to_saved());
        assert_eq!(scan.scan, before_scan.scan);
        assert!(scan.scan.relaxed);
        for i in 0..scan.scan.total() {
            assert!(scan.structure(i).is_some());
            assert_eq!(scan.structure(i), before_scan.structure(i));
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The last dimer search is saved finished and comes back so, its dimers still fitting
    /// the model; a search still running is left out, saying so.
    #[test]
    fn a_package_brings_back_the_last_dimer_search() {
        let dir = temp_dir("package-dimers");
        let path = dir.join("acetic.odchem");
        let mut doc = Document::new(&Config::default(), 1);
        let model = crate::dimer::tests::molecule("acetic_acid", crate::three_d::ForceField::Uff);
        doc.three_d = crate::three_d::Job::with_model(model.clone(), &doc.editor.molecule.clone());
        let settings = crate::dimer::Settings {
            trials: 3,
            hops: 2,
            force_field: crate::three_d::ForceField::Uff,
            ..Default::default()
        };
        let mut search = crate::dimer::Run::start(&model, settings, &[], &[]).unwrap();
        search.wait();
        assert!(!search.dimers.is_empty());
        doc.dimers = Some(search);
        let saved = doc.save_as(&path, Format::Package).unwrap();
        assert_eq!(saved, Saved::default(), "nothing left out");
        assert!(doc.left_out_of(Format::Package).is_empty());

        let opened = reopened(&path);
        assert!(!opened.is_dirty());
        let (search, before) = (
            opened.dimers.as_ref().unwrap(),
            doc.dimers.as_ref().unwrap(),
        );
        assert!(!search.is_running());
        assert_eq!(search.to_saved(), before.to_saved());
        assert_eq!(search.dimers, before.dimers);
        assert_eq!(search.settings, before.settings);
        assert!(search.fits(opened.three_d.model().unwrap()));

        let mut running = reopened(&path);
        running.dimers = Some(crate::dimer::Run::running_for_test());
        let saved = running.save_as(&path, Format::Package).unwrap();
        assert!(saved.note().contains("dimer search"), "{}", saved.note());
        assert!(reopened(&path).dimers.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// In a package document a conformer search or scan run since it was opened or saved is
    /// an unsaved change; saving saves it. A CDX/CDXML file cannot hold it, so there it is
    /// work still to be saved, as a package.
    #[test]
    fn a_new_search_or_scan_is_unsaved_in_a_package() {
        let dir = temp_dir("package-results-dirty");
        let path = dir.join("butane.odchem");
        let mut doc = with_results();
        doc.save_as(&path, Format::Package).unwrap();
        let mut opened = reopened(&path);
        assert!(!opened.is_dirty());

        let model = opened.three_d.model().unwrap().clone();
        let mut search = crate::conformer::Run::start(
            &model,
            opened.conformers.as_ref().unwrap().settings,
            &[],
            &[],
        )
        .unwrap();
        search.wait();
        opened.conformers = Some(search);
        assert!(opened.is_dirty(), "another search");
        opened.save().unwrap();
        assert!(!opened.is_dirty());

        opened.scan = Some(crate::scan::saved::tests::relaxed_butane_scan(&model));
        assert!(opened.is_dirty(), "another scan");
        opened.save().unwrap();
        assert!(!opened.is_dirty());
        let again = reopened(&path);
        assert_eq!(
            again.scan.as_ref().unwrap().to_saved(),
            opened.scan.as_ref().unwrap().to_saved()
        );

        let mut chemdraw = with_results();
        chemdraw
            .editor
            .molecule
            .add_atom("C".to_owned(), [0.0, 0.0], 0);
        chemdraw
            .save_as(&dir.join("butane.cdxml"), Format::Cdxml)
            .unwrap();
        chemdraw.scan = Some(crate::scan::saved::tests::relaxed_butane_scan(&model));
        assert!(!chemdraw.is_dirty(), "a CDXML file holds no scan");
        assert_eq!(
            chemdraw.unheld_work(),
            vec![LeftOut::Model3d, LeftOut::Conformers, LeftOut::Scan],
            "but the document has it, with the model and the search"
        );
        assert!(chemdraw.has_unsaved_work());
        // Nor a dimer search: closing asks, and the autosave keeps it.
        let settings = crate::dimer::Settings {
            trials: 2,
            hops: 1,
            force_field: crate::three_d::ForceField::Uff,
            ..Default::default()
        };
        chemdraw.dimers = Some(crate::dimer::tests::search(&model, settings));
        assert!(chemdraw.unheld_work().contains(&LeftOut::Dimers));
        assert!(chemdraw.has_unsaved_work());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Saving while a conformer search or a scan runs leaves it out of the file and says so;
    /// once it ends, it is an unsaved change.
    #[test]
    fn saving_while_a_search_or_scan_runs_leaves_it_out_and_says_so() {
        let dir = temp_dir("package-results-running");
        let path = dir.join("running.odchem");
        let mut doc = with_results();
        doc.save_as(&path, Format::Package).unwrap();
        doc.conformers = Some(crate::conformer::Run::running_for_test());
        doc.scan = Some(crate::scan::Run::running_for_test());
        assert!(
            doc.is_dirty(),
            "the results saved are gone from the document"
        );

        let saved = doc.save_as(&path, Format::Package).unwrap();
        assert!(saved.running_conformers && saved.running_scan);
        assert_eq!(saved.running_3d, None);
        assert_eq!(
            saved.note(),
            format!(
                "{}{}",
                t!("io.package.saved_without_running_conformers"),
                t!("io.package.saved_without_running_scan")
            )
        );
        let parts = package::load(&path).unwrap().manifest.parts;
        assert!(
            !parts
                .iter()
                .any(|p| p.starts_with("conformers/") || p.starts_with("scan/")),
            "{parts:?}"
        );
        let opened = reopened(&path);
        assert!(opened.conformers.is_none() && opened.scan.is_none());
        assert!(!doc.is_dirty(), "the file is what can be saved");

        // Cancelled, they end with what they had: a change to save, saved as the windows show
        // them. A run may finish before the cancel reaches it (the search is fast in an
        // optimised build): then it is saved finished, which is what its window shows too.
        let search = doc.conformers.as_mut().unwrap();
        search.cancel();
        search.wait();
        assert!(doc.is_dirty());
        let scan = doc.scan.as_mut().unwrap();
        scan.cancel();
        scan.wait();
        let saved = doc.save().unwrap().unwrap();
        assert_eq!(saved.note(), "");
        assert!(!doc.is_dirty());
        let opened = reopened(&path);
        assert_eq!(
            opened.conformers.as_ref().unwrap().was_cancelled(),
            doc.conformers.as_ref().unwrap().was_cancelled()
        );
        assert_eq!(
            opened.scan.as_ref().unwrap().was_cancelled(),
            doc.scan.as_ref().unwrap().was_cancelled()
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// One headless frame of `doc` on a canvas `width` × 600. egui debug-asserts that texture
    /// uploads are applied before a frame's output is dropped; there is no renderer here.
    fn frame(ctx: &egui::Context, doc: &mut Document, width: f32) {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 600.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            doc.show(ui);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn an_arrow_or_text_alone_makes_the_document_dirty() {
        let mut doc = Document::new(&Config::default(), 1);
        doc.editor.molecule.add_arrow(
            [0.0, 0.0],
            [4.5, 0.0],
            chembuider_rs::molecule::ArrowKind::Reaction,
        );
        assert!(doc.is_dirty());
        assert!(!doc.is_pristine());

        let mut doc = opened_reaction();
        assert!(!doc.is_dirty());
        if let Some(chembuider_rs::molecule::PageObject::Text(t)) = doc
            .editor
            .molecule
            .objects
            .iter_mut()
            .find(|o| o.as_text().is_some())
        {
            t.text = "(II)".to_owned();
        }
        assert!(doc.is_dirty(), "editing a caption is an edit");
    }

    fn embedded_3d_doc() -> (Document, Object3d) {
        let model = crate::ole_server::model3d::tests::ethanol();
        let look = Look3d {
            style: crate::ui::viewport3d::Style3d::Spheres,
            ..Look3d::default()
        };
        let object = Object3d::new(&model, look, None).unwrap();
        let embedded = Embedded {
            id: 9,
            container: "Word".into(),
            document: String::new(),
            model3d: None,
        };
        let (doc, error) = Document::embedded_3d(&Config::default(), Some(&object), embedded);
        assert_eq!(error, None);
        (doc, object)
    }

    #[test]
    fn an_embedded_3d_model_opens_as_the_documents_model_and_its_drawing() {
        let (doc, object) = embedded_3d_doc();
        let model = doc.three_d.model().expect("the model");
        assert_eq!(model.atoms.len(), 9);
        assert_eq!(doc.editor.molecule.atoms.len(), 3, "the heavy atoms drawn");
        assert!(!doc.three_d.is_stale(&doc.editor.molecule));
        assert!(!doc.is_dirty());
        let look = &doc
            .embedded
            .as_ref()
            .unwrap()
            .model3d
            .as_ref()
            .unwrap()
            .look;
        assert_eq!(*look, object.look);
        assert_eq!(doc.title(), "Embedded in Word");
    }

    /// An embedded model's segments go into its MOL2 as substructures and into its look with
    /// how each is shown; opened, the object brings them back from the look, or from the MOL2
    /// when the look has none (an object a program other than this one wrote). A look without
    /// segments writes nothing of them.
    #[test]
    fn an_embedded_model_keeps_its_segments() {
        use crate::three_d::segments::{SegmentColor, Segments};
        let model = crate::ole_server::model3d::tests::ethanol();
        let plain = serde_json::to_string(&Look3d::default()).unwrap();
        assert!(!plain.contains("segments"));
        let (mut segments, id) = Segments::default()
            .with_new(&[0, 1], model.atoms.len())
            .unwrap();
        let segment = segments.segment_mut(id).unwrap();
        segment.color = SegmentColor::Uniform;
        segment.name = "EtX".into();
        let look = Look3d {
            segments: segments.clone(),
            ..Look3d::default()
        };
        let object = Object3d::new(&model, look, None).unwrap();
        assert!(object.mol2.contains("@<TRIPOS>SUBSTRUCTURE"));
        let embedded = || Embedded {
            id: 9,
            container: "Word".into(),
            document: String::new(),
            model3d: None,
        };
        let (doc, _) = Document::embedded_3d(&Config::default(), Some(&object), embedded());
        assert_eq!(doc.three_d.edit.segments, segments);
        assert!(!doc.is_dirty());
        assert_eq!(
            doc.embedded
                .as_ref()
                .unwrap()
                .model3d
                .as_ref()
                .unwrap()
                .look
                .segments,
            segments
        );

        // Only the MOL2's substructures: the segments, following the view.
        let bare = Object3d {
            look: Look3d::default(),
            ..object.clone()
        };
        let (doc, _) = Document::embedded_3d(&Config::default(), Some(&bare), embedded());
        let read = &doc.three_d.edit.segments;
        assert_eq!(read.list.len(), 2, "the segment and the other atoms");
        let ext = read.list.iter().find(|s| s.name == "EtX").expect("EtX");
        assert_eq!(read.atoms_of(ext.id), [0, 1]);
        assert_eq!(ext.color, SegmentColor::FollowView);
    }

    #[test]
    fn editing_or_turning_an_embedded_model_is_an_edit_and_committing_saves_it() {
        let (mut doc, object) = embedded_3d_doc();
        // A view of another size is no edit.
        doc.embedded_3d_mut().unwrap().look.view_points = [999.0, 333.0];
        assert!(!doc.is_dirty());
        // A turned camera is.
        doc.embedded_3d_mut().unwrap().look.camera = Some(crate::ui::viewport3d::CameraState {
            center: [0.0; 3],
            rotation: [0.0, 1.0, 0.0, 0.0],
            radius: 2.0,
        });
        assert!(doc.is_dirty());
        let committed = doc.commit_embedded_3d(None).unwrap();
        assert!(!doc.is_dirty());
        assert_eq!(committed.mol2, object.mol2, "the same model");
        assert!(
            committed.png.is_empty(),
            "no picture drawn: the object keeps its own"
        );

        // Moving an atom is an edit too, and goes into the MOL2.
        let model = doc.three_d.model_mut().unwrap();
        let mut coords = crate::three_d::edit::coords(model);
        coords[0][0] += 0.5;
        crate::three_d::edit::set_coords(model, &coords);
        assert!(doc.is_dirty());
        let moved = doc.commit_embedded_3d(None).unwrap();
        assert!(!doc.is_dirty());
        assert_ne!(moved.mol2, object.mol2);
    }

    #[test]
    fn a_new_embedded_3d_object_has_nothing_to_commit_until_a_model_is_made() {
        let embedded = Embedded {
            id: 1,
            container: "PowerPoint".into(),
            document: String::new(),
            model3d: None,
        };
        let (mut doc, error) = Document::embedded_3d(&Config::default(), None, embedded);
        assert_eq!(error, None);
        assert!(doc.three_d.model().is_none());
        assert!(!doc.is_dirty());
        assert!(doc.commit_embedded_3d(None).is_err());
    }

    fn opened_reaction() -> Document {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/Reaction.cdx");
        let loaded = io::load(&path).unwrap();
        Document::from_loaded(&Config::default(), &path, Format::Cdx, loaded)
    }

    #[test]
    fn an_opened_drawing_follows_the_canvas_until_the_user_moves_the_view() {
        let ctx = egui::Context::default();
        let mut doc = opened_reaction();

        // The first pass is skipped; the drawing is fitted from the second on.
        for _ in 0..3 {
            frame(&ctx, &mut doc, 1200.0);
        }
        let wide = doc.editor.zoom;
        assert!(
            wide < 1.0,
            "a reaction this wide is shrunk to fit: zoom {wide}"
        );

        // The canvas narrows (the 3D view opens): the drawing is fitted again.
        for _ in 0..2 {
            frame(&ctx, &mut doc, 600.0);
        }
        assert!(doc.editor.zoom < wide, "refitted to the narrower canvas");

        // The user pans: a later resize leaves the view alone.
        doc.editor.pan += egui::vec2(30.0, 0.0);
        let panned = (doc.editor.zoom, doc.editor.pan);
        for _ in 0..2 {
            frame(&ctx, &mut doc, 1200.0);
        }
        assert_eq!((doc.editor.zoom, doc.editor.pan), panned);
    }

    /// An opened drawing saved as a package before its 2D view was shown (say from the 3D
    /// view) or while the view is still the automatic fit: opening the package fits the drawing
    /// again, rather than bringing back a zoom and pan that were never the user's.
    #[test]
    fn a_package_saved_with_the_automatic_fit_is_fitted_again_when_opened() {
        let dir = temp_dir("package-auto-fit");
        let ctx = egui::Context::default();
        for shown in [false, true] {
            let mut doc = opened_reaction();
            if shown {
                for _ in 0..3 {
                    frame(&ctx, &mut doc, 1200.0);
                }
            }
            let path = dir.join(format!("reaction-{shown}.odchem"));
            doc.save_as(&path, Format::Package).unwrap();
            let mut opened = reopened(&path);
            assert!(opened.auto_fit.is_some(), "shown {shown}");
            for _ in 0..3 {
                frame(&ctx, &mut opened, 1200.0);
            }
            let zoom = opened.editor.zoom;
            assert!(zoom < 1.0, "fitted on opening (shown {shown}): zoom {zoom}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// An edit made before the 2D view was first shown (from the 3D view: laying the model out
    /// in 2D) does not end the automatic fit: the drawing, edit and all, is fitted when the 2D
    /// view comes up. Once fitted, an edit ends it, as before.
    #[test]
    fn an_edit_before_the_drawing_is_first_shown_is_fitted_with_it() {
        let ctx = egui::Context::default();
        let mut doc = opened_reaction();
        let far = doc
            .editor
            .molecule
            .add_atom("C".to_owned(), [400.0, 0.0], 0);
        assert!(doc.editor.molecule.atom_by_id(far).is_some());
        for _ in 0..3 {
            frame(&ctx, &mut doc, 1200.0);
        }
        assert!(doc.auto_fit.is_some(), "still fitting");
        let zoom = doc.editor.zoom;
        assert!(zoom < 0.5, "the far atom is fitted in too: zoom {zoom}");

        doc.editor.molecule.add_atom("N".to_owned(), [0.0, 0.0], 0);
        frame(&ctx, &mut doc, 1200.0);
        assert!(
            doc.auto_fit.is_none(),
            "an edit after the fit is the user's"
        );
    }

    /// An opened drawing with curly arrows: as it was read until the user edits it, nothing
    /// selected, whatever the pointer does over it that is no edit (it moves over the arrows,
    /// or a button comes up there whose press went to the open dialog).
    #[test]
    fn an_opened_drawing_with_curly_arrows_is_neither_edited_nor_selected() {
        use chembuider_rs::molecule::{BondOrder, CurlyArrow, CurlyEnd, CurlyKind, Molecule};
        let mut m = Molecule::default();
        let c = m.add_atom("C".into(), [3.0, 3.0], 0);
        let o = m.add_atom("O".into(), [3.0, 1.5], 0);
        let co = m.add_bond(c, o, BondOrder::Double);
        let h = m.add_atom("H".into(), [5.0, 0.2], 0);
        let nu = m.add_atom("O".into(), [6.2, 5.2], -1);
        m.add_curly_arrow(CurlyArrow::new(
            CurlyEnd::Bond { bond: co, onto: o },
            CurlyEnd::Atom(h),
            CurlyKind::Pair,
        ));
        m.add_curly_arrow(CurlyArrow::new(
            CurlyEnd::Atom(nu),
            CurlyEnd::Atom(c),
            CurlyKind::Pair,
        ));
        let dir = std::env::temp_dir().join(format!("odc-curly-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mechanism.cdxml");
        std::fs::write(&path, chembuider_rs::molecule::cdx::molecule_to_cdxml(&m)).unwrap();
        let loaded = io::load(&path).unwrap();
        let mut doc = Document::from_loaded(&Config::default(), &path, Format::Cdxml, loaded);
        let ctx = egui::Context::default();
        for _ in 0..4 {
            frame(&ctx, &mut doc, 1200.0);
        }
        assert!(!doc.is_dirty(), "opening is no edit");
        assert!(doc.editor.selected_objects.is_empty());
        // The pointer sweeps the canvas, and a lone button release comes.
        for k in 0..40 {
            let p = egui::pos2(30.0 * k as f32, 15.0 * k as f32);
            let events = vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                },
            ];
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| {
                doc.show(ui);
            });
            output.textures_delta.clear();
        }
        assert!(!doc.is_dirty(), "hovering is no edit");
        assert!(doc.editor.selected_objects.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}
