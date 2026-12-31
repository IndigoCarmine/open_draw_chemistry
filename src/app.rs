//! The application: open documents, the window's panels, and the commands they issue.
//!
//! Panels (see [`crate::ui`]) only draw and report [`Command`]s; this module carries them out,
//! so the file dialogs, saving and closing logic live in one place.

use std::path::{Path, PathBuf};

use chembuider_rs::widget::analysis::AnalysisPanel;
use chembuider_rs::{Config, bond_menu};
use serde::{Deserialize, Serialize};

use crate::assembly::{self, AssemblyExport, Component};
use crate::document::Document;
use crate::fragments::{self, FragmentStore};
use crate::i18n::Lang;
use crate::io::{self, Export, Format, Kind};
use crate::softcore;
use crate::theme;
use crate::three_d::read::Format3d;
use crate::three_d::{self, Export3d};
use crate::ui::button::Button;
use crate::ui::fragments::{FragmentAction, FragmentManager, ManagerContext};
use crate::ui::{self, Command, ViewMode, menu::MenuState};
use crate::update::flow::{Event, UpdateFlow};
use crate::update::{self, http, install, signature::PublicKey};

#[cfg(test)]
mod eguitest_trial;
mod ole;
mod recovery;
mod view_save;
#[cfg(windows)]
mod window_size;

/// How many files "Open Recent" remembers.
const MAX_RECENT: usize = 10;

/// The UI scale on top of the OS's own (egui's zoom factor) until the user changes it with
/// Ctrl + / Ctrl - : slightly roomier than egui's default.
const DEFAULT_UI_ZOOM: f32 = 1.1;
/// The range a remembered UI scale is kept to, so a bad state file cannot make the UI unusable.
const UI_ZOOM_RANGE: std::ops::RangeInclusive<f32> = ui::UiZoom::RANGE;

/// `zoom` when it is usable as a UI scale, else the default.
/// The keyboard shortcuts and drawing style the user saved: `chembuilder_config.json` in
/// `user_dir` (the app's per-user directory, [`crate::user_dir`]). While that has none, the one
/// in the folder the app was started from, where versions before 1.0 read it, so a file put
/// there keeps working; without either, the defaults.
fn load_config(user_dir: Option<&std::path::Path>) -> Config {
    match user_dir {
        Some(dir) if Config::is_saved_in(dir) => Config::load_from(dir),
        _ => Config::load(),
    }
}

fn sanitized_ui_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(*UI_ZOOM_RANGE.start(), *UI_ZOOM_RANGE.end())
    } else {
        DEFAULT_UI_ZOOM
    }
}

/// Ctrl++ (or Ctrl+=) and Ctrl+- scale the whole UI, as egui's keyboard zoom did, taken at the
/// end of the frame like it so that whatever read them first keeps them. Ctrl+0 is not among
/// them: it fits the view (see [`OpenDrawApp::prepare_context`]).
fn ui_zoom_keys(ctx: &egui::Context) {
    let (larger, smaller) = crate::input::take_ui_zoom_keys(ctx);
    if larger {
        set_ui_zoom(ctx, ui::UiZoom::In);
    }
    if smaller {
        set_ui_zoom(ctx, ui::UiZoom::Out);
    }
}

/// Change the UI scale by `change`, from the next frame on (when [`OpenDrawApp::ui`] also
/// remembers it).
fn set_ui_zoom(ctx: &egui::Context, change: ui::UiZoom) {
    ctx.set_zoom_factor(change.after(ctx.zoom_factor()));
}

/// Scale the UI by `zoom` from the first frame on; only before that. A zoom factor multiplies
/// the OS's scale factor. (`set_pixels_per_point` would replace it instead, leaving the UI tiny
/// on a display scaled to 150% or 200%.)
///
/// Not by `set_zoom_factor`: that changes the zoom in the next pass, which egui then lays out for
/// the size of the pass before, rescaled, and not for the window's. Before the first pass that is
/// egui's placeholder of 10000 × 10000 points.
fn start_ui_zoom(ctx: &egui::Context, zoom: f32) {
    ctx.options_mut(|o| o.zoom_factor = zoom);
}

/// A request to close something that has unsaved changes, waiting on the user's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingClose {
    Tab(usize),
    Quit,
}

/// Persisted application state, plus the open documents (which are not persisted).
///
/// `#[serde(default)]` lets fields be added later without invalidating the state files already
/// on users' machines; what earlier versions saved differently is read as it was shown (see
/// [`OpenDrawApp::adopt_saved_background`]).
#[derive(Serialize, Deserialize)]
#[serde(default, remote = "Self")]
pub struct OpenDrawApp {
    recent: Vec<PathBuf>,
    show_properties: bool,
    view: ViewMode,
    /// The 3D panel's viewer and display options (the options, its background among them, are
    /// remembered).
    view3d: ui::view3d::View3d,
    /// The assembly view's viewer and display options (the options, its background among them,
    /// are remembered).
    assembly_view: ui::assembly::AssemblyView,
    /// The background the 3D and assembly viewers shared in earlier versions (straight RGB),
    /// which showed it in the standard look only: read, never written.
    #[serde(
        rename = "background_3d",
        skip_serializing,
        deserialize_with = "ui::viewport3d::deserialize_saved"
    )]
    saved_background: Option<[u8; 3]>,
    /// The toolbar's text format controls (書式): their recently used fonts are remembered.
    text_format: ui::text_format::TextFormatBar,
    /// The 書式 menu's colours (remembered) and the shadow it is editing.
    appearance: ui::appearance::Appearance,
    /// Which tab the right panel shows with the drawing: 解析 or デザイン.
    properties_tab: ui::properties::Tab,
    /// The UI language the user picked; `None` (until they pick one) follows the OS locale.
    #[serde(deserialize_with = "crate::i18n::deserialize_lenient")]
    language: Option<Lang>,
    /// Look for a newer release at startup.
    check_updates: bool,
    /// Send the structures analysed to NCI for their names ([`crate::online`]):
    /// `None` until the user has answered.
    online_lookup: Option<bool>,
    /// What long calculations may use, as [`crate::compute::devices`] has it.
    devices: crate::compute::Devices,
    /// Suggest the curly arrows of the reactions drawn (反応 > 巻き矢印を自動で提案).
    suggest_mechanism: bool,
    /// Which bond of each structure a clean-up makes level or upright (構造 menu).
    straighten: chembuider_rs::molecule::Straighten,
    /// How far from an arrow what is placed over or under it is, in points (反応 menu).
    arrow_gap: f32,
    /// The UI scale relative to the OS's scale factor (egui's zoom factor), as the user last
    /// left it.
    ui_zoom: f32,
    /// The language the fonts were last set up for (see [`crate::i18n::fonts`]).
    #[serde(skip)]
    fonts_for: Option<Lang>,

    #[serde(skip)]
    docs: Vec<Document>,
    #[serde(skip)]
    active: usize,
    /// Shortcuts and fragments handed to every new editor.
    #[serde(skip)]
    config: Config,
    #[serde(skip)]
    analysis: AnalysisPanel,
    /// The palette's "other element" field.
    #[serde(skip)]
    custom_element: String,
    #[serde(skip)]
    status: String,
    /// What was last said there of a structure's label: the document it was of, how that was then
    /// ([`change_mark`](chembuider_rs::ChemStructEditor::change_mark)), and the text.
    #[serde(skip)]
    told_of_labels: Option<(usize, (u64, usize, usize), String)>,
    /// Numbers the next untitled document.
    #[serde(skip)]
    untitled: usize,
    #[serde(skip)]
    pending_close: Option<PendingClose>,
    /// The user agreed to quit; let the next close request through.
    #[serde(skip)]
    quit_confirmed: bool,
    #[serde(skip)]
    show_about: bool,
    /// The third-party licenses window, opened from the About window.
    #[serde(skip)]
    show_licenses: bool,
    /// The window title last sent, so it is only sent when it changes.
    #[serde(skip)]
    window_title: String,
    /// The user's own fragments (see [`crate::fragments`]).
    #[serde(skip)]
    fragment_store: FragmentStore,
    /// Every fragment with its source, as the 断片の管理 window lists it.
    #[serde(skip)]
    fragment_entries: Vec<fragments::Entry>,
    #[serde(skip)]
    fragment_manager: FragmentManager,
    /// The atom the canvas was last right-clicked on, for the context menu's 3D化.
    #[serde(skip)]
    context_atom: Option<u32>,
    /// The undo step the 書式 popovers' gesture under way is making (see [`ui::live`]).
    #[serde(skip)]
    live_step: Option<ui::live::LiveStep>,
    /// Set when the process is the OLE server: the link to its COM objects (see [`ole`]).
    #[serde(skip)]
    ole: Option<crate::ole_server::AppBridge>,
    /// The panels of the searches on the 3D model: パラメータスキャン, 配座探索, ２量体探索 (tabs
    /// of the right panel).
    #[serde(skip)]
    searches: ui::Searches,
    /// The update found at startup, if any (see [`crate::update`]).
    #[serde(skip)]
    update: UpdateFlow,
    /// The view (3D or assembly) whose picture is to be written, and where, once that view
    /// has been drawn (see [`OpenDrawApp::write_view_image`]).
    #[serde(skip)]
    pending_image: Option<(ViewMode, PathBuf)>,
    /// The GPU, as of the last frame: pictures of a 3D model are drawn off screen with it (a
    /// copy of the 3D view, an embedded model written back).
    #[serde(skip)]
    render_state: Option<eframe::egui_wgpu::RenderState>,
    /// Autosave, and the copies found at start waiting for the user's answer (see
    /// [`crate::recovery`]); `None` in the OLE server, and when the recovery folder cannot be
    /// used.
    #[serde(skip)]
    autosave: Option<crate::recovery::Autosave>,
    /// The crash reports written since the last start, to tell the user about.
    #[serde(skip)]
    crash_reports: Vec<PathBuf>,
    /// The start-up recovery dialog is open (see [`OpenDrawApp::recovery_dialog`]).
    #[serde(skip)]
    show_recovery: bool,
}

impl Default for OpenDrawApp {
    fn default() -> Self {
        Self {
            recent: Vec::new(),
            show_properties: true,
            properties_tab: Default::default(),
            view: ViewMode::default(),
            view3d: Default::default(),
            assembly_view: Default::default(),
            saved_background: None,
            text_format: Default::default(),
            appearance: Default::default(),
            language: None,
            check_updates: true,
            online_lookup: None,
            devices: Default::default(),
            suggest_mechanism: true,
            straighten: Default::default(),
            arrow_gap: chembuider_rs::molecule::on_arrow::DEFAULT_ARROW_GAP,
            ui_zoom: DEFAULT_UI_ZOOM,
            fonts_for: None,
            docs: Vec::new(),
            active: 0,
            config: Config::default(),
            analysis: AnalysisPanel::default(),
            custom_element: String::new(),
            status: String::new(),
            told_of_labels: None,
            untitled: 0,
            pending_close: None,
            quit_confirmed: false,
            show_about: false,
            show_licenses: false,
            window_title: String::new(),
            fragment_store: FragmentStore::default(),
            fragment_entries: Vec::new(),
            fragment_manager: FragmentManager::default(),
            context_atom: None,
            live_step: None,
            ole: None,
            searches: Default::default(),
            update: UpdateFlow::default(),
            pending_image: None,
            render_state: None,
            autosave: None,
            crash_reports: Vec::new(),
            show_recovery: false,
        }
    }
}

impl Serialize for OpenDrawApp {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        OpenDrawApp::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for OpenDrawApp {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut app = OpenDrawApp::deserialize(deserializer)?;
        app.adopt_saved_background();
        Ok(app)
    }
}

impl OpenDrawApp {
    /// Settings saved by an earlier version: its one background for both viewers becomes the
    /// one the 3D and the assembly views share, as the 3D view showed it. It was shown in the
    /// standard look only, so in the standard look it is kept (unless it is the default, which
    /// is that look's own); another look showed the look's background, which it keeps showing.
    fn adopt_saved_background(&mut self) {
        let Some(saved) = self.saved_background.take() else {
            return;
        };
        let standard = self.view3d.look.kind == ui::viewport3d::LookKind::Standard;
        self.view3d.background = (standard && saved != theme::VIEWER_BACKGROUND).then_some(saved);
    }

    /// Builds the app, restoring persisted state, and opens `files` (or an empty document).
    pub fn new(cc: &eframe::CreationContext<'_>, files: Vec<PathBuf>) -> Self {
        theme::apply(&cc.egui_ctx);

        let mut app: Self = cc
            .storage
            .and_then(|storage| eframe::get_value(storage, eframe::APP_KEY))
            .unwrap_or_default();
        app.ui_zoom = sanitized_ui_zoom(app.ui_zoom);
        start_ui_zoom(&cc.egui_ctx, app.ui_zoom);
        crate::compute::ahead();
        crate::compute::set_devices(app.devices);
        crate::compute::gpu::note_in(crate::user_dir());
        let window = cc.wgpu_render_state.as_ref().map(|state| {
            let info = state.adapter.get_info();
            format!("{}, {} {}", info.name, info.driver, info.driver_info)
        });
        crate::compute::speeds::keep_in(crate::user_dir().as_deref(), window);
        app.prepare_context(&cc.egui_ctx);
        app.apply_language(app.language.unwrap_or_else(Lang::system));
        // The user's shortcuts and drawing style; fragments are the built-in ones plus the
        // user's, from their config directory.
        app.config = load_config(crate::user_dir().as_deref());
        // Embedded objects' pictures are drawn as the canvas draws.
        crate::ole_server::set_picture_style(app.config.style.clone());
        app.reload_fragments();
        for file in &files {
            app.open_path(file);
        }
        if app.docs.is_empty() {
            app.new_document();
        }
        app
    }

    /// What the app needs of egui's own settings: the UI scale changes only by the app's keys
    /// and menu items ([`ui_zoom_keys`]), not by egui's keyboard zoom, whose Ctrl+0 would reset
    /// it each time a view is fitted.
    fn prepare_context(&self, ctx: &egui::Context) {
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
    }

    /// Start compiling the shaders of the 3D view and the assembly view, off the UI thread, so
    /// that they are ready when either is first opened. Only a normal start does this: an OLE
    /// server may show nothing in 3D.
    pub fn with_shaders(mut self, cc: &eframe::CreationContext<'_>) -> Self {
        if let Some(render_state) = &cc.wgpu_render_state {
            let ctx = &cc.egui_ctx;
            self.view3d.compile_shaders(render_state, ctx);
            let look = self.view3d.display().look;
            self.assembly_view.compile_shaders(look, render_state, ctx);
        }
        self
    }

    /// Start this run's one update check, unless the user has turned it off. Only a normal start
    /// does this: an OLE server is not there to be asked anything.
    pub fn with_update_check(mut self) -> Self {
        if self.check_updates {
            self.update.start_check(
                http::system(),
                crate::APP_VERSION,
                || install::detect(&install::Environment::current()),
                PublicKey::embedded(),
            );
        }
        self
    }

    /// Show the UI in `lang`: the app's strings at once, the fonts from the next frame (see
    /// [`Self::ui`]) and the structure editor library's own panels.
    fn apply_language(&mut self, lang: Lang) {
        crate::i18n::set_language(lang);

        // ─── chembuider-rs language hook ─────────────────────────────────────────────
        // The one place the library's UI language (its analysis panel, bond menu, …) is set.
        // `Lang::code()` gives the same tags as the library's `Language::tag()`; its global
        // setting overrides the panel's old `ja` flag.
        if let Some(l) = chembuider_rs::i18n::Language::from_tag(lang.code()) {
            chembuider_rs::i18n::set_language(l);
        }
    }

    fn active_doc(&self) -> Option<&Document> {
        self.docs.get(self.active)
    }

    fn active_doc_mut(&mut self) -> Option<&mut Document> {
        self.docs.get_mut(self.active)
    }

    fn new_document(&mut self) {
        self.untitled += 1;
        self.docs.push(Document::new(&self.config, self.untitled));
        self.active = self.docs.len() - 1;
    }

    /// Open `path`, or switch to it when it is already open. An untouched untitled document in
    /// the active tab is replaced rather than left behind.
    fn open_path(&mut self, path: &Path) {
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
            Some(Kind::Structure3d(format)) => return self.open_3d(path, format),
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

    /// Open the package (`.odchem`) at `path`: the document as it was saved, shown in the view
    /// it was saved in when that view has something to show.
    fn open_package(&mut self, path: &Path) {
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
    fn open_3d(&mut self, path: &Path, format: Format3d) {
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
        let doc = Document::from_structure_3d(&self.config, path, format, opened);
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
    fn add_opened(&mut self, doc: Document, path: &Path) {
        if self.active_doc().is_some_and(Document::is_pristine) {
            self.docs[self.active] = doc;
        } else {
            self.docs.push(doc);
            self.active = self.docs.len() - 1;
        }
        self.remember(path);
    }

    fn remember(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(MAX_RECENT);
    }

    fn open_dialog(&mut self) {
        let chemdraw = Format::CHEMDRAW.map(Format::extension);
        let all: Vec<&str> = Format::ALL
            .map(Format::extension)
            .iter()
            .chain(Format3d::EXTENSIONS.iter())
            .copied()
            .collect();
        let mut dialog = rfd::FileDialog::new()
            .add_filter(t!("dialog.filter.all_supported"), &all)
            .add_filter(
                Format::Package.description(),
                &[Format::Package.extension()],
            )
            .add_filter("ChemDraw", &chemdraw)
            .add_filter(t!("dialog.filter.structure_3d"), &Format3d::EXTENSIONS);
        if let Some(dir) = self.recent.first().and_then(|p| p.parent()) {
            dialog = dialog.set_directory(dir);
        }
        for path in dialog.pick_files().unwrap_or_default() {
            self.open_path(&path);
        }
    }

    /// Save the document at `index` to its own file, asking for one when it has none. Returns
    /// whether it was saved.
    fn save_doc(&mut self, index: usize) -> bool {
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
    fn save_doc_as(&mut self, index: usize) -> bool {
        // The document's own format first, so the dialog offers it by default.
        let own = self.docs[index].format;
        let mut formats = vec![own];
        formats.extend(Format::ALL.into_iter().filter(|&f| f != own));
        self.save_doc_as_one_of(index, &formats)
    }

    /// Ask where to save the document at `index` as a package, which holds everything it has
    /// (see [`Document::unheld_work`]), then save it there. Returns whether it was saved.
    fn save_doc_as_package(&mut self, index: usize) -> bool {
        self.save_doc_as_one_of(index, &[Format::Package])
    }

    /// Ask where to save the document at `index` in one of `formats` (the first offered by
    /// default, and given to a file named with none of them), then save it there. Returns
    /// whether it was saved.
    fn save_doc_as_one_of(&mut self, index: usize, formats: &[Format]) -> bool {
        self.note_view(index);
        let doc = &self.docs[index];
        let stem = doc
            .path
            .as_deref()
            .and_then(Path::file_stem)
            .map_or_else(|| doc.title(), |s| s.to_string_lossy().into_owned());
        let first = formats[0];
        let mut dialog =
            rfd::FileDialog::new().set_file_name(format!("{stem}.{}", first.extension()));
        for format in formats {
            dialog = dialog.add_filter(format.description(), &[format.extension()]);
        }
        if let Some(dir) = doc.path.as_deref().and_then(Path::parent) {
            dialog = dialog.set_directory(dir);
        }
        let Some(mut path) = dialog.save_file() else {
            return false;
        };
        let format = Format::from_path(&path)
            .filter(|f| formats.contains(f))
            .unwrap_or_else(|| {
                path.set_extension(first.extension());
                first
            });
        self.save_doc_to(index, &path, format)
    }

    /// Save the document at `index` to `path` as `format`, and say so. Returns whether it was
    /// saved.
    fn save_doc_to(&mut self, index: usize, path: &Path, format: Format) -> bool {
        self.note_view(index);
        match self.docs[index].save_as(path, format) {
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

    /// Note in the document at `index`, when it is the active one, the view it is shown in,
    /// which a package saves.
    fn note_view(&mut self, index: usize) {
        if index == self.active
            && let Some(doc) = self.docs.get_mut(index)
        {
            doc.view = self.view;
        }
    }

    fn export(&mut self, export: Export) {
        let Some(doc) = self.active_doc() else { return };
        let bytes = match io::export(export, &doc.editor.molecule, &doc.editor.config) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.status = t!("app.status.export_failed", error = e);
                return;
            }
        };
        let stem = doc
            .path
            .as_deref()
            .and_then(Path::file_stem)
            .map_or_else(|| doc.title(), |s| s.to_string_lossy().into_owned());
        let Some(path) = rfd::FileDialog::new()
            .add_filter(export.description(), &[export.extension()])
            .set_file_name(format!("{stem}.{}", export.extension()))
            .save_file()
        else {
            return;
        };
        self.status = match std::fs::write(&path, bytes) {
            Ok(()) => t!("app.status.exported", path = path.display()),
            Err(e) => t!("app.status.export_failed", error = e),
        };
    }

    /// Write the active document's 3D model to a file the user picks.
    fn export_3d(&mut self, export: Export3d) {
        let Some(doc) = self.active_doc() else { return };
        if doc.three_d.model().is_none() {
            self.status = t!("app.status.no_3d_model_to_export").to_owned();
            return;
        }
        let stem = doc
            .path
            .as_deref()
            .and_then(Path::file_stem)
            .map_or_else(|| doc.title(), |s| s.to_string_lossy().into_owned());
        let Some(path) = rfd::FileDialog::new()
            .add_filter(export.description(), &[export.extension()])
            .set_file_name(format!("{stem}.{}", export.extension()))
            .save_file()
        else {
            return;
        };
        self.status = self.write_3d(export, &path).unwrap_or_else(|e| e);
    }

    /// Copy the 3D view as it is shown: the model, its style and camera, and its picture with a
    /// transparent background (see [`crate::ole::copy_3d`]).
    fn copy_3d(&mut self, ctx: &egui::Context) {
        let Some(model) = self.active_doc().and_then(|d| d.three_d.model()) else {
            self.status = t!("app.status.no_3d_model_to_export").to_owned();
            return;
        };
        let Some(render_state) = &self.render_state else {
            self.status = t!("three_d.error.no_gpu").to_owned();
            return;
        };
        let look = self.shown_look_3d();
        let copied = ui::viewport3d::Viewport3d::render_picture(render_state, model, &look)
            .and_then(|picture| {
                crate::ole_server::model3d::Object3d::new(model, look, Some(&picture))
                    .map_err(|e| e.to_string())
            })
            .and_then(|object| crate::ole::copy_3d(&object, ctx));
        self.status = match copied {
            Ok(message) => message.to_owned(),
            Err(e) => t!("app.status.copy_failed", error = e),
        };
    }

    /// Copy the assembly view as it was last drawn: its picture with a transparent background,
    /// the one 画像を保存 writes. (An assembly has no embedded-object form, as the 3D model's
    /// MOL2 object is: pasted, it is a picture.)
    fn copy_assembly(&mut self, ctx: &egui::Context) {
        let shown = self
            .active_doc_mut()
            .is_some_and(|doc| doc.assembly.built().is_ok_and(|b| !b.is_empty()));
        if !shown {
            self.status = t!("assembly.export.nothing").to_owned();
            return;
        }
        let Some(render_state) = &self.render_state else {
            self.status = t!("three_d.error.no_gpu").to_owned();
            return;
        };
        let picture = self.assembly_view.render_png(render_state).and_then(|png| {
            image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                .map(|image| image.to_rgba8())
                .map_err(|e| e.to_string())
        });
        self.status = match picture {
            Ok(rgba) => {
                let size = [rgba.width() as usize, rgba.height() as usize];
                ctx.copy_image(egui::ColorImage::from_rgba_unmultiplied(size, &rgba));
                t!("ole.clipboard.copied_assembly_image").to_owned()
            }
            Err(e) => t!("app.status.copy_failed", error = e),
        };
    }

    /// The look of the 3D view as it is shown: its style, outline and camera, and its size.
    fn shown_look_3d(&self) -> crate::ole_server::model3d::Look3d {
        // The camera only when the viewer is showing this model (it frames it otherwise).
        let (camera, points) = match self.view3d.camera() {
            Some((camera, points)) if self.view.is_3d() => (Some(camera), [points.x, points.y]),
            _ => (None, [0.0, 0.0]),
        };
        crate::ole_server::model3d::Look3d {
            look: self.view3d.look,
            light_background: self.light_3d_background(),
            segments: self
                .active_doc()
                .map(|d| d.three_d.edit.segments.clone())
                .unwrap_or_default(),
            ..crate::ole_server::model3d::Look3d::of_view(
                self.view3d.style,
                self.view3d.outlines.get(self.view3d.look.kind),
                camera,
                points,
            )
        }
    }

    /// Whether the 3D view shows its model on a light background (its look's, or the one
    /// picked): the standard renderer then takes the light background's atom colours.
    fn light_3d_background(&self) -> bool {
        let shown = self.view3d.look.screen_background(self.view3d.background);
        theme::is_light_ground(ui::background::color(shown))
    }

    /// The background the 3D and the assembly viewers show (straight RGB): they share it.
    fn viewer_background(&self) -> [u8; 3] {
        self.view3d.display().screen_background()
    }

    /// Ask where to save `view` (the 3D view or the assembly) as a transparent PNG. The
    /// picture is taken after that view is next drawn ([`OpenDrawApp::write_view_image`]), so
    /// it is switched to.
    fn export_view_image(&mut self, view: ViewMode) {
        let Some(doc) = self.active_doc_mut() else {
            return;
        };
        let (shown, suffix) = match view {
            ViewMode::ThreeD => (doc.three_d.shown_model().is_some(), "3d"),
            ViewMode::Assembly => (
                doc.assembly.built().is_ok_and(|b| !b.is_empty()),
                "assembly",
            ),
            ViewMode::TwoD => return,
        };
        if !shown {
            self.status = match view {
                ViewMode::ThreeD => t!("app.status.no_3d_model_to_export"),
                _ => t!("assembly.export.nothing"),
            }
            .to_owned();
            return;
        }
        let stem = doc
            .path
            .as_deref()
            .and_then(Path::file_stem)
            .map_or_else(|| doc.title(), |s| s.to_string_lossy().into_owned());
        let Some(path) = rfd::FileDialog::new()
            .add_filter(t!("io.export.png"), &["png"])
            .set_file_name(format!("{stem}_{suffix}.png"))
            .save_file()
        else {
            return;
        };
        self.pending_image = Some((view, path));
        self.view = view;
    }

    /// Write the picture [`OpenDrawApp::export_view_image`] asked for, if its view was the one
    /// drawn this frame (`shown`).
    fn write_view_image(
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
        let written = png.and_then(|png| std::fs::write(&path, png).map_err(|e| e.to_string()));
        self.status = match written {
            Ok(()) => t!("app.status.exported", path = path.display()),
            Err(e) => t!("app.status.export_failed", error = e),
        };
    }

    /// Close the tab at `index`, first asking about unsaved changes.
    fn close_tab(&mut self, index: usize) {
        if index >= self.docs.len() {
            return;
        }
        if self.docs[index].embedded.is_some() {
            return self.close_embedded(index);
        }
        if self.docs[index].has_unsaved_work() {
            self.pending_close = Some(PendingClose::Tab(index));
        } else {
            self.remove_tab(index);
        }
    }

    fn remove_tab(&mut self, index: usize) {
        // Saved or given up: its autosaved copy goes with it.
        self.forget_recovery(index);
        self.docs.remove(index);
        if self.active > index || self.active >= self.docs.len() {
            self.active = self.active.saturating_sub(1);
        }
    }

    /// Whether a job is running that quitting would end, however clean its document is.
    fn work_is_running(&self) -> bool {
        self.docs.iter().any(Document::has_running_work)
    }

    fn request_quit(&mut self, ctx: &egui::Context) {
        self.close_all_embedded();
        if self.docs.iter().any(Document::has_unsaved_work) {
            self.pending_close = Some(PendingClose::Quit);
        } else {
            self.quit_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn run(&mut self, ctx: &egui::Context, command: Command) {
        // The drawing's own commands do not reach a hidden drawing from the other views (a menu
        // item or a toolbar button of the drawing's that is still on screen).
        if !self.view.applies(&command) {
            return;
        }
        #[cfg(test)]
        eguitest_trial::coverage::ran(&command);
        // Anything but formatting ends an open text box the way a click elsewhere on the canvas
        // does, keeping what was typed: saving or closing includes it, and undo takes back
        // exactly that text (redo brings it back) rather than dropping it and an earlier step.
        // A press on the toolbar outside its format section has already committed it.
        let formats = matches!(
            command,
            Command::TextFormat(_)
                | Command::InsertLabel(_)
                | Command::FillRing(_)
                | Command::ClearRingFill
                | Command::LineColor(_)
                | Command::LineWidth(_)
                | Command::TextColor(_)
                | Command::Shadow(_)
                | Command::ApplyDesign(_)
                | Command::ApplyLineStyle(_)
                | Command::ApplyColorStyle(_)
                | Command::Design(_)
                | Command::Live(..)
        );
        if !formats && let Some(doc) = self.docs.get_mut(self.active) {
            doc.editor.commit_text_edit();
        }
        // A push gives way to anything else that changes the 3D model: what it has moved stays
        // as one undoable step, which undo then takes back.
        let replaces_model = matches!(
            command,
            Command::Generate3d
                | Command::Make3d(_)
                | Command::Optimize3d
                | Command::SoftCore3d
                | Command::StopPush
        ) || (self.view.is_3d()
            && matches!(command, Command::Undo | Command::Redo));
        if replaces_model
            && let Some(doc) = self.docs.get_mut(self.active)
            && let Some(message) = doc.finish_push()
        {
            self.status = message;
        }
        match command {
            Command::New => self.new_document(),
            Command::Open => self.open_dialog(),
            Command::OpenPath(path) => self.open_path(&path),
            // In the 3D and assembly views, Save also offers what the view shows as a 3D
            // structure file (see `view_save`).
            Command::Save | Command::SaveAs if !self.view.is_drawing() => {
                self.save_in_view(command == Command::SaveAs);
            }
            Command::Save => {
                if !self.docs.is_empty() {
                    self.save_doc(self.active);
                }
            }
            Command::SaveAs => {
                if !self.docs.is_empty() {
                    self.save_doc_as(self.active);
                }
            }
            Command::Export(export) => self.export(export),
            Command::CloseTab(index) => self.close_tab(index),
            Command::CloseActive => self.close_tab(self.active),
            Command::SelectTab(index) => {
                if index < self.docs.len() {
                    self.active = index;
                }
            }
            Command::Quit => self.request_quit(ctx),
            Command::ToggleProperties => self.show_properties = !self.show_properties,
            Command::ToggleUpdateCheck => self.check_updates = !self.check_updates,
            Command::ToggleOnlineLookup => {
                self.online_lookup = Some(self.online_lookup != Some(true));
            }
            Command::UiZoom(change) => set_ui_zoom(ctx, change),
            Command::SetView(view) => self.view = view,
            Command::SetLanguage(lang) => {
                self.language = Some(lang);
                self.apply_language(lang);
            }
            Command::About => self.show_about = true,
            Command::Generate3d => {
                if let Some(doc) = self.docs.get_mut(self.active) {
                    doc.three_d.generate(&doc.editor.molecule, &self.config);
                    if let (three_d::JobState::Running(_), Some(note)) = (
                        &doc.three_d.state,
                        three_d::molfile::polymer_note(&doc.editor.molecule),
                    ) {
                        self.status = note.to_owned();
                    }
                    self.view = ViewMode::ThreeD;
                }
            }
            Command::Make3d(scope) => self.make_3d(scope),
            Command::Segments(action) => {
                if let Some(doc) = self.docs.get_mut(self.active)
                    && let Some(message) =
                        doc.three_d
                            .act_on_segments(action, &doc.editor.molecule, &self.config)
                {
                    self.status = message;
                }
            }
            Command::ConformationTo2d => self.conformation_to_2d(),
            Command::Optimize3d => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.three_d.optimize();
                }
            }
            Command::Cancel3d => {
                if let Some(doc) = self.docs.get_mut(self.active)
                    && doc.three_d.cancel(&doc.editor.molecule)
                {
                    self.status = t!("three_d.job.cancelled").to_owned();
                }
            }
            Command::Export3d(export) => self.export_3d(export),
            Command::Export3dImage => self.export_view_image(ViewMode::ThreeD),
            Command::Copy3d => self.copy_3d(ctx),
            // In the 3D and assembly views, Copy (Edit > Copy, Ctrl+C) copies the view shown.
            Command::Copy if self.view.is_3d() => self.copy_3d(ctx),
            Command::Copy if self.view.is_assembly() => self.copy_assembly(ctx),
            Command::AssemblyImage => self.export_view_image(ViewMode::Assembly),
            Command::SoftCore3d => self.start_softcore(softcore::Target::Model),
            Command::StartPush => self.start_push(),
            // Done above.
            Command::StopPush => {}
            Command::SoftCoreAssembly => self.start_softcore(softcore::Target::Assembly),
            Command::CancelSoftCore => {
                if let Some(run) = self.active_doc_mut().and_then(|d| d.softcore.as_mut()) {
                    run.cancel();
                }
            }
            Command::SetForceField(ff) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.three_d.force_field = ff;
                }
            }
            Command::SetSolvation(solvation) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.three_d.solvation = solvation;
                }
            }
            Command::ManageFragments => {
                // Pick up files added to the folder by hand since the last look.
                self.reload_fragments();
                self.fragment_manager.open = true;
            }
            Command::ArrowTool(kind) => {
                if let Some(doc) = self.active_doc_mut() {
                    crate::ui::palette::select_arrow_tool(&mut doc.editor, kind);
                }
            }
            Command::TextTool => {
                if let Some(doc) = self.active_doc_mut()
                    && !doc.editor.edit_conditions_from_menu()
                {
                    crate::ui::palette::select_text_tool(&mut doc.editor);
                }
            }
            // The palette shows it, beside its 周期表… button, from the next frame on.
            Command::PeriodicTable => {
                egui::Popup::open_id(ctx, crate::ui::palette::periodic_table_popup());
            }
            Command::CurlyTool(kind) => {
                if let Some(doc) = self.active_doc_mut() {
                    crate::ui::palette::select_curly_tool(&mut doc.editor, kind);
                }
            }
            Command::ShapeTool(kind) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.canvas_tools.select(&mut doc.editor, None);
                    doc.editor.set_tool(chembuider_rs::Tool::Shape(kind));
                    self.status = ui::page_objects::drawing_hint(kind).to_owned();
                }
            }
            Command::Objects(change) => {
                if let Some(doc) = self.active_doc_mut() {
                    self.status = ui::page_objects::run(&mut doc.editor, change).to_owned();
                }
            }
            Command::ResetCurlyArrows => {
                let reset = self
                    .active_doc_mut()
                    .is_some_and(|doc| doc.editor.reset_selected_curly_shapes());
                if !reset {
                    self.status = t!("app.status.no_shaped_curly_arrow").to_string();
                }
            }
            Command::FlipCurlyArrows => {
                let flipped = self
                    .active_doc_mut()
                    .is_some_and(|doc| doc.editor.flip_selected_curly_arrows());
                if !flipped {
                    self.status = t!("app.status.no_curly_arrow_selected").to_string();
                }
            }
            Command::Straighten(way) => self.straighten = way,
            Command::ToggleMechanism => self.suggest_mechanism = !self.suggest_mechanism,
            Command::ApplyMechanism => {
                if let Some(doc) = self.active_doc_mut() {
                    self.status = match doc.mechanism.apply(&mut doc.editor) {
                        Ok(n) => tn!("mechanism.applied", n),
                        Err(why) => ui::mechanism_preview::refusal_text(why).to_owned(),
                    };
                }
            }
            Command::Rotate3dTool => {
                if let Some(doc) = self.active_doc_mut() {
                    crate::ui::palette::select_rotate_3d_tool(&mut doc.editor);
                }
            }
            Command::CopyIupacName | Command::InsertIupacName => {
                let config = &self.config;
                let Some(doc) = self.docs.get_mut(self.active) else {
                    return;
                };
                self.status = if command == Command::CopyIupacName {
                    crate::iupac::name(&doc.editor, config).map(|name| {
                        ctx.copy_text(name.clone());
                        t!("app.status.iupac_copied", name = name)
                    })
                } else {
                    crate::iupac::insert_name(&mut doc.editor, config)
                        .map(|name| t!("app.status.iupac_inserted", name = name))
                }
                .unwrap_or_else(|message| message);
            }
            Command::CreateAssembly => self.create_assembly(),
            Command::AssemblyAddFile => self.assembly_add_file(),
            Command::AssemblyExport(export) => self.export_assembly(export),
            Command::AssemblySave => self.save_assembly(),
            Command::AssemblyOpen => self.open_assembly(),
            Command::Undo | Command::Redo if self.view.is_assembly() => {
                let Some(doc) = self.active_doc_mut() else {
                    return;
                };
                let redo = command == Command::Redo;
                let done = if redo {
                    doc.assembly.redo()
                } else {
                    doc.assembly.undo()
                };
                self.status = match (done, redo) {
                    (true, false) => t!("app.status.assembly_undone"),
                    (true, true) => t!("app.status.assembly_redone"),
                    (false, false) => t!("app.status.nothing_to_undo"),
                    (false, true) => t!("app.status.nothing_to_redo"),
                }
                .to_owned();
            }
            // In the 3D view, undo and redo act on the model's hand edits, as Ctrl+Z there does.
            Command::Undo | Command::Redo if self.view.is_3d() => {
                let Some((model, edit3d)) = self
                    .docs
                    .get_mut(self.active)
                    .and_then(|d| d.three_d.model_and_edit())
                else {
                    return;
                };
                let report = ui::view3d::history(model, edit3d, command == Command::Redo);
                self.status = report;
            }
            // 全体表示 in the 3D and assembly views frames the whole model.
            Command::FitView if !self.view.is_drawing() => match self.view {
                ViewMode::Assembly => self.assembly_view.fit_view(),
                _ => self.view3d.fit_view(),
            },
            // The 3D and the assembly views share these, from either view.
            Command::SetStyle3d(style) => self.view3d.style = style,
            Command::SetLook3d(look) => self.view3d.look = look,
            Command::SetOutline(on) => self.view3d.outlines.set(self.view3d.look.kind, on),
            Command::SetBackground3d(rgb) => self.view3d.background = rgb,
            Command::OpenScan => self.open_search(ui::view3d::Tab3d::Scan),
            Command::OpenConformers => self.open_search(ui::view3d::Tab3d::Conformers),
            Command::ArrangeScheme => {
                if let Some(doc) = self.active_doc_mut() {
                    self.status = match crate::scheme::arrange(&mut doc.editor) {
                        Ok(n) => {
                            // As for the table alone, and all of it in sight.
                            doc.canvas_tools.select(&mut doc.editor, None);
                            doc.editor.set_tool(chembuider_rs::Tool::Select);
                            doc.editor.request_fit();
                            t!("scheme.arranged", n = n)
                        }
                        Err(refused) => refused.message().to_owned(),
                    };
                }
            }
            Command::AlignReactions => {
                if let Some(doc) = self.active_doc_mut() {
                    self.status = match doc.editor.align_reactions() {
                        None => t!("scheme.align_no_reaction").to_owned(),
                        // No turn makes a mirror image the same, so they are not alike.
                        Some(laid) if laid.unlike > 0 && laid.alike == 0 => {
                            t!("scheme.align_unlike", n = laid.unlike)
                        }
                        Some(laid) if laid.unlike > 0 => t!(
                            "scheme.aligned_but_unlike",
                            n = laid.alike,
                            unlike = laid.unlike
                        ),
                        Some(laid) if laid.alike == 0 => t!("scheme.align_too_little").to_owned(),
                        Some(laid) if !laid.changed => t!("scheme.align_already").to_owned(),
                        Some(laid) => t!("scheme.aligned", n = laid.alike),
                    };
                }
            }
            Command::NameStructure(atom) => {
                if let Some(doc) = self.docs.get_mut(self.active) {
                    doc.editor.name_structure(atom);
                }
            }
            Command::PlaceLabel(id, at) => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.editor.place_label(id, at);
                }
            }
            Command::InsertLabel(id) => {
                if let Some(doc) = self.docs.get_mut(self.active) {
                    doc.editor.insert_label(id);
                }
            }
            Command::LabelToStructure(atom) => {
                if let Some(doc) = self.active_doc_mut() {
                    let labels = doc.editor.labels_meant(atom);
                    doc.editor.labels_to_structures(&labels);
                }
            }
            Command::PlaceOnArrow(side) => {
                use chembuider_rs::widget::on_arrow::NotPlaced;
                if let Some(doc) = self.docs.get_mut(self.active) {
                    doc.editor.arrow_gap = self.arrow_gap;
                    self.status = match doc.editor.place_on_arrow(side) {
                        Ok(_) => t!("scheme.placed"),
                        Err(NotPlaced::Nothing) => t!("scheme.place_nothing"),
                        Err(NotPlaced::NoArrow) => t!("scheme.place_no_arrow"),
                    }
                    .to_owned();
                }
            }
            Command::TakeOffArrow => {
                if let Some(doc) = self.active_doc_mut()
                    && doc.editor.take_off_arrow()
                {
                    self.status = t!("scheme.taken_off").to_owned();
                }
            }
            Command::ArrowGap(points) => {
                self.arrow_gap = points;
                if let Some(doc) = self.active_doc_mut() {
                    doc.editor.set_arrow_gap(points);
                }
            }
            Command::InsertReactionTable => {
                if let Some(doc) = self.active_doc_mut() {
                    // They leave the Select tool on, to edit what they put in with a double-click.
                    doc.canvas_tools.select(&mut doc.editor, None);
                    self.status = crate::ui::palette::insert_reaction_table(&mut doc.editor);
                }
            }
            Command::RotateSelection => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.editor.open_rotate_input();
                }
            }
            Command::FlipSelection => {
                if let Some(doc) = self.active_doc_mut() {
                    doc.editor.flip_selection();
                }
            }
            Command::AddLayout(kind) => {
                if let Some(doc) = self.active_doc_mut() {
                    let added = doc.editor.add_layout(kind).is_some();
                    self.status = ui::layout_panel::added_message(kind, added);
                    if added {
                        self.properties_tab = ui::properties::Tab::Layout;
                    }
                }
            }
            Command::ReleaseLayout(id) => {
                if let Some(doc) = self.active_doc_mut()
                    && doc.editor.remove_layout(id)
                {
                    self.status = t!("layout_panel.status.released").to_owned();
                }
            }
            Command::LayoutTab => self.properties_tab = ui::properties::Tab::Layout,
            Command::Bracket(usage) => {
                if let Some(doc) = self.active_doc_mut() {
                    // They leave the Select tool on, to edit what they put in with a double-click.
                    doc.canvas_tools.select(&mut doc.editor, None);
                    self.status = crate::ui::palette::bracket_selection(&mut doc.editor, usage);
                }
            }
            Command::BracketShape(shape) => {
                if let Some(doc) = self.active_doc_mut() {
                    self.status = crate::ui::palette::bracket_shape(&mut doc.editor, shape);
                }
            }
            Command::FillRing(_)
            | Command::ClearRingFill
            | Command::LineColor(_)
            | Command::LineWidth(_)
            | Command::TextColor(_)
            | Command::Shadow(_)
            | Command::ApplyDesign(_)
            | Command::ApplyLineStyle(_)
            | Command::ApplyColorStyle(_)
            | Command::Design(_)
            | Command::Layout(..) => {
                if let Some(doc) = self.active_doc_mut()
                    && let Some(message) = ui::appearance::run(&mut doc.editor, &command)
                {
                    self.status = message.to_owned();
                }
            }
            Command::Live(gesture, command) => {
                if let Command::ArrowGap(points) = *command {
                    self.arrow_gap = points;
                }
                if let Some(doc) = self.docs.get_mut(self.active)
                    && let Some(message) =
                        ui::live::run(&mut doc.editor, &mut self.live_step, gesture, &command)
                {
                    self.status = message.to_owned();
                }
            }
            Command::TextFormat(change) => {
                if let Some(doc) = self.docs.get_mut(self.active) {
                    ui::text_format::apply(&mut doc.editor, &mut self.text_format, change);
                }
            }
            Command::Undo
            | Command::Redo
            | Command::Copy
            | Command::Cut
            | Command::Paste
            | Command::FitView
            | Command::ToggleCleanup => {
                let Some(doc) = self.active_doc_mut() else {
                    return;
                };
                if matches!(command, Command::Paste) && doc.paste_into_empty() {
                    self.status = t!("app.status.pasted").to_owned();
                    return;
                }
                let original = matches!(command, Command::Copy)
                    .then(|| doc.original().map(<[u8]>::to_vec))
                    .flatten();
                let pasted_text = matches!(command, Command::Paste)
                    .then(|| doc.take_pasted_text())
                    .flatten();
                let editor = &mut doc.editor;
                // A message of the paste's own: what it read, or why it could not.
                let mut of_paste = None;
                let message = match command {
                    Command::Undo => (!editor.undo()).then_some(t!("app.status.nothing_to_undo")),
                    Command::Redo => (!editor.redo()).then_some(t!("app.status.nothing_to_redo")),
                    Command::Copy => Some(if crate::ole::copy(editor, original.as_deref(), ctx) {
                        crate::ole::copied_message()
                    } else {
                        t!("app.status.nothing_to_copy")
                    }),
                    // The selection copied, then deleted (one undo step); nothing is cut without
                    // a selection.
                    Command::Cut => Some(if ui::appearance::nothing_selected(editor) {
                        t!("app.status.nothing_to_cut")
                    } else if crate::ole::copy(editor, original.as_deref(), ctx) {
                        editor.delete_copied();
                        t!("app.status.cut")
                    } else {
                        t!("app.status.nothing_to_copy")
                    }),
                    Command::Paste => {
                        if pasted_text.is_none() && crate::ole::text_comes_by_key() {
                            // The text comes next frame, if there is any, and says otherwise.
                            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                        }
                        match crate::ole::paste(editor, pasted_text) {
                            Ok(Some(pasted)) => of_paste = Some(pasted.message()),
                            Ok(None) => {}
                            Err(message) => of_paste = Some(message),
                        }
                        Some(t!("app.status.no_structure_on_clipboard"))
                    }
                    Command::FitView => {
                        editor.request_fit();
                        doc.fit_asked = true;
                        None
                    }
                    Command::ToggleCleanup => {
                        editor.toggle_cleanup();
                        None
                    }
                    _ => unreachable!("handled above"),
                };
                if let Some(message) = of_paste.or(message.map(str::to_owned)) {
                    self.status = message;
                }
            }
        }
    }

    /// 3D化: start generating the model of the molecules holding `scope`'s atoms (the whole
    /// drawing for `None`) and switch to the 3D view, which shows it once it is ready.
    fn make_3d(&mut self, scope: Option<Vec<u32>>) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        doc.three_d
            .generate_part(&doc.editor.molecule, scope, &self.config);
        self.status = match &doc.three_d.state {
            three_d::JobState::Failed(message) => message.clone(),
            three_d::JobState::Running(task) => {
                match three_d::molfile::polymer_note(&doc.editor.molecule) {
                    Some(note) => t!(
                        "app.status.running_with_note",
                        label = task.running_label(),
                        note = note
                    ),
                    None => task.running_label().to_owned(),
                }
            }
            _ => String::new(),
        };
        self.view = ViewMode::ThreeD;
    }

    /// 分子集合体を作成: give the active document's assembly its first monomer, the document's
    /// 3D model, and show the assembly view.
    fn create_assembly(&mut self) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        self.view = ViewMode::Assembly;
        if !doc.assembly.is_empty() {
            self.status = t!("app.status.assembly_shown").to_owned();
            return;
        }
        let Some(model) = doc.three_d.model() else {
            self.status = t!("app.status.no_model_for_monomer").to_owned();
            return;
        };
        let component = Component::with_segments(
            ui::assembly::model_name(doc),
            model,
            &doc.three_d.edit.segments,
        );
        self.status = tn!(
            "app.status.assembly_created",
            component.atoms.len(),
            name = component.name
        );
        // It follows the model from now on ([`ui::assembly::follow_model`]).
        doc.assembly.edit(|d| d.add_model_component(component));
        doc.follow_3d_model();
    }

    /// While the assembly is shown: bring its monomer that follows the active document's 3D
    /// model up to date ([`OpenDrawApp::follow_3d_model_now`]). Not while a pointer button is
    /// down, so never in the middle of a drag.
    fn follow_3d_model(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.pointer.any_down()) {
            self.follow_3d_model_now();
        }
    }

    /// Bring the active document's assembly monomer that follows its 3D model up to date, as
    /// one assembly undo step, saying so in the status bar (see [`ui::assembly::follow_model`]):
    /// before the assembly is shown, written out or saved.
    fn follow_3d_model_now(&mut self) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        if let Some(message) = ui::assembly::follow_model(doc, &mut self.assembly_view) {
            self.status = message;
        }
    }

    /// The file name (without extension) suggested when saving the active document's
    /// assembly or its exports.
    fn assembly_stem(doc: &Document) -> String {
        let stem = doc
            .path
            .as_deref()
            .and_then(Path::file_stem)
            .map_or_else(|| doc.title(), |s| s.to_string_lossy().into_owned());
        format!("{stem}_assembly")
    }

    fn assembly_add_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(t!("dialog.filter.structure_3d"), &Format3d::EXTENSIONS)
            .pick_file()
        else {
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
                self.status = message;
            }
            Err(e) => self.status = t!("app.status.load_failed", path = path.display(), error = e),
        }
    }

    fn export_assembly(&mut self, export: AssemblyExport) {
        self.follow_3d_model_now();
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let stem = Self::assembly_stem(doc);
        match doc.assembly.built() {
            Ok(built) if !built.is_empty() => {}
            Ok(_) => {
                self.status = t!("app.status.no_assembly_to_export").to_owned();
                return;
            }
            Err(e) => {
                self.status = t!("app.status.write_failed", error = e);
                return;
            }
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter(export.description(), &[export.extension()])
            .set_file_name(format!("{stem}.{}", export.extension()))
            .save_file()
        else {
            return;
        };
        self.status = self.write_assembly(export, &path).unwrap_or_else(|e| e);
    }

    /// 集合体を保存: ask where to save the active document's assembly, then save it there.
    fn save_assembly(&mut self) {
        self.follow_3d_model_now();
        let Some(doc) = self.active_doc() else { return };
        if doc.assembly.is_empty() {
            self.status = t!("app.status.no_assembly_to_save").to_owned();
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter(t!("dialog.filter.assembly"), &[assembly::file::EXTENSION])
            .set_file_name(format!(
                "{}.{}",
                Self::assembly_stem(doc),
                assembly::file::EXTENSION
            ))
            .save_file()
        else {
            return;
        };
        self.save_assembly_to(&path);
    }

    /// Save the active document's assembly as the `.odasm` file at `path`.
    fn save_assembly_to(&mut self, path: &Path) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        self.status = match assembly::file::save(path, &doc.assembly.design) {
            Ok(()) => {
                doc.assembly_in_own_file();
                t!("app.status.assembly_saved", path = path.display())
            }
            Err(e) => t!("app.status.assembly_save_failed", error = e),
        };
    }

    /// 配座を保ったまま2Dへ: the active document's 3D model, as the 3D view shows it, added to
    /// its drawing as a new structure beside the original (one undo step), and the drawing shown
    /// with it selected; or why not, in the status bar.
    fn conformation_to_2d(&mut self) {
        let axes = self.view3d.view_axes().unwrap_or_default();
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        match three_d::to_2d::apply(&mut doc.editor, &mut doc.three_d, &axes) {
            Ok(atoms) => {
                self.view = ViewMode::TwoD;
                self.status = t!("three_d.to_2d.done", atoms = atoms);
            }
            Err(why) => self.status = why.to_string(),
        }
    }

    fn open_assembly(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(t!("dialog.filter.assembly"), &[assembly::file::EXTENSION])
            .pick_file()
        else {
            return;
        };
        self.open_assembly_path(&path);
    }

    /// Open the `.odasm` file at `path` into the active document's assembly (as one undo step)
    /// and show it.
    fn open_assembly_path(&mut self, path: &Path) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        match assembly::file::open(path) {
            Ok(mut design) => {
                // Its monomers are this file's: none follows this document's 3D model.
                for c in &mut design.components {
                    c.from_document_model = false;
                }
                doc.assembly.replace(design);
                doc.assembly_in_own_file();
                self.view = ViewMode::Assembly;
                self.status = t!("app.status.assembly_opened", path = path.display());
            }
            Err(e) => self.status = t!("app.status.open_failed", path = path.display(), error = e),
        }
    }

    /// Whether the view shows something: the drawing of a document, its 3D model, or its
    /// assembly.
    fn view_has_content(&self) -> bool {
        self.active_doc().is_some_and(|doc| match self.view {
            ViewMode::TwoD => true,
            ViewMode::ThreeD => doc.three_d.shown_model().is_some(),
            ViewMode::Assembly => !doc.assembly.is_empty(),
        })
    }

    /// Ctrl+B and Ctrl+I in the drawing: what the bold and italic buttons do, for the same
    /// text and labels ([`ui::text_format::shortcut`]).
    fn format_shortcuts(&mut self, ctx: &egui::Context, out: &mut Vec<Command>) {
        if self.view.is_drawing()
            && let Some(doc) = self.active_doc()
            && let Some(change) = ui::text_format::shortcut(ctx, &doc.editor)
        {
            out.push(Command::TextFormat(change));
        }
        // Ctrl+L: the label button.
        let press = self
            .active_doc()
            .filter(|_| self.view.is_drawing())
            .and_then(|doc| ui::text_format::label_shortcut(ctx, &doc.editor));
        match press {
            Some(ui::text_format::LabelPress::Change(change)) => {
                out.push(Command::TextFormat(change))
            }
            Some(ui::text_format::LabelPress::List) => {
                if !ui::text_format::open_label_list(ctx) {
                    self.tell_of_labels(t!("text_format.label_needs").to_owned());
                }
            }
            Some(ui::text_format::LabelPress::Not(why)) => self.tell_of_labels(why.to_owned()),
            None => {}
        }
    }

    /// Say `what` of the labels in the status bar, until the next thing is done in the drawing.
    fn tell_of_labels(&mut self, what: String) {
        if let Some(doc) = self.docs.get(self.active) {
            self.told_of_labels = Some((self.active, doc.editor.change_mark(), what.clone()));
        }
        self.status = what;
    }

    fn menu_state(&self) -> MenuState<'_> {
        let editor = self.active_doc().map(|d| &d.editor);
        let job = self.active_doc().map(|d| &d.three_d);
        // A push moving the model counts as work on it: nothing else may change it meanwhile.
        let running = job.is_some_and(|j| j.is_running())
            || self.active_doc().is_some_and(Document::is_pushing);
        let has_model = job.is_some_and(|j| j.model().is_some());
        // In the assembly view, undo and redo act on the assembly; in the 3D view, on the
        // model's hand edits (not while it is being worked on).
        let (can_undo, can_redo) = match self.active_doc() {
            Some(doc) if self.view.is_assembly() => {
                (doc.assembly.can_undo(), doc.assembly.can_redo())
            }
            Some(doc) if self.view.is_3d() => {
                let edit = &doc.three_d.edit;
                let editable = doc.three_d.model().is_some();
                (editable && edit.can_undo(), editable && edit.can_redo())
            }
            _ => (
                editor.is_some_and(|e| !e.undo_stack.is_empty()),
                editor.is_some_and(|e| !e.redo_stack.is_empty()),
            ),
        };
        // In the 3D view the toolbar's undo and redo name the hand edit they act on.
        let edit3d = job.filter(|_| self.view.is_3d()).map(|j| &j.edit);
        let undo_tip = edit3d
            .and_then(|e| e.undo_label())
            .filter(|_| can_undo)
            .map(|label| t!("three_d.view.undo_tip", label = label));
        let redo_tip = edit3d
            .and_then(|e| e.redo_label())
            .filter(|_| can_redo)
            .map(|label| t!("three_d.view.redo_tip", label = label));
        MenuState {
            has_document: editor.is_some(),
            can_cut: self.view.is_drawing()
                && editor.is_some_and(|e| !ui::appearance::nothing_selected(e)),
            can_undo,
            can_redo,
            undo_tip,
            redo_tip,
            cleaning: editor.is_some_and(|e| e.is_cleaning()),
            can_rotate: editor.is_some_and(|e| e.can_rotate_selection()),
            can_flip: editor.is_some_and(|e| e.can_flip_selection()),
            editor,
            show_properties: self.show_properties,
            check_updates: self.check_updates,
            online_lookup: self.online_lookup == Some(true),
            suggest_mechanism: self.suggest_mechanism,
            straighten: self.straighten,
            can_place_on_arrow: editor.is_some_and(|e| {
                !e.selected_atoms.is_empty()
                    || !e.selected_bonds.is_empty()
                    || !e.selected_objects.is_empty()
            }),
            on_arrow: editor.is_some_and(|e| e.is_on_arrow()),
            // A drawing with something on its arrows has a gap of its own; what is set is for the others.
            arrow_gap: editor
                .and_then(|e| e.placed_arrow_gap())
                .unwrap_or(self.arrow_gap),
            view: self.view,
            recent: &self.recent,
            running_3d: job.and_then(|j| j.task()),
            can_generate_3d: job.is_some() && !running,
            can_optimize_3d: has_model && !running,
            optimize_constraints: job.map_or(0, |j| {
                j.model()
                    .map_or(0, |m| j.edit.active_constraints(m.atoms.len()).len())
            }),
            can_softcore_3d: !running
                && self.active_doc().is_some_and(|d| {
                    !d.softcore.as_ref().is_some_and(softcore::Run::is_running)
                        && d.three_d.model().is_some_and(|m| {
                            softcore::refusal(softcore::molecule_count(m)).is_none()
                        })
                }),
            can_export_3d: has_model,
            // Without a document there is no model, as the right panel says.
            to_2d_refusal: match self.active_doc() {
                Some(d) => three_d::to_2d::availability(&d.three_d, &d.editor.molecule).err(),
                None => Some(three_d::to_2d::Refusal::NoModel),
            },
            can_fit: self.view_has_content(),
            can_save_image: !self.view.is_drawing() && self.view_has_content(),
            style_3d: self.view3d.style,
            look_3d: self.view3d.look,
            outline_3d: self.view3d.display().outline(),
            can_save: self.active_doc().is_some(),
            can_create_assembly: editor.is_some(),
            language: crate::i18n::language(),
            selection: editor.map(ui::appearance::Selection::of),
            format: editor.map(ui::format_bar::FormatState::of),
        }
    }

    /// Collect finished 3D work, and keep frames coming while any is still running (the
    /// background thread cannot wake the UI itself).
    fn poll_3d(&mut self, ctx: &egui::Context) {
        let mut running = false;
        for (i, doc) in self.docs.iter_mut().enumerate() {
            if let Some(message) = doc.three_d.poll()
                && i == self.active
            {
                self.status = message;
            }
            running |= doc.three_d.is_running();
        }
        if running {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// 2D の変更を 3D に: while the 3D view is shown, regenerate the active document's model
    /// when its drawing has changed since it was made, as "Regenerate from 2D" does (see
    /// [`three_d::Job::regenerate_if_stale`]: not for a model read from a file, not once its
    /// part of the drawing is gone, not again for a drawing whose regeneration was undone).
    /// Nothing runs while another view is shown, nor while a push or a soft-core build works
    /// on the model.
    fn regenerate_shown_3d(&mut self, ctx: &egui::Context) {
        if !self.view.is_3d() {
            return;
        }
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        if doc.is_pushing() || doc.softcore.as_ref().is_some_and(softcore::Run::is_running) {
            return;
        }
        if !doc
            .three_d
            .regenerate_if_stale(&doc.editor.molecule, &self.config)
        {
            return;
        }
        if doc.three_d.is_running() {
            self.status = t!("three_d.job.auto_regenerating").to_owned();
        }
        // The next frame shows the progress, or why it could not start (see `poll_3d`).
        ctx.request_repaint();
    }

    /// Start a soft-core build of the active document's 3D model or assembly.
    fn start_softcore(&mut self, target: softcore::Target) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        if doc.softcore.as_ref().is_some_and(softcore::Run::is_running) {
            return;
        }
        let (force_field, solvation) = (doc.three_d.force_field, doc.three_d.solvation);
        let started = match target {
            softcore::Target::Model => {
                if doc.three_d.is_running() {
                    return;
                }
                let Some(model) = doc.three_d.model() else {
                    return;
                };
                let constraints = doc.three_d.edit.active_constraints(model.atoms.len());
                let terms = doc.three_d.edit.active_torsion_terms(model.atoms.len());
                softcore::Run::start_model(model, force_field, solvation, constraints, terms)
            }
            softcore::Target::Assembly => match doc.assembly.built() {
                Ok(built) => softcore::Run::start_assembly(&built, force_field, solvation),
                Err(e) => Err(e.to_string()),
            },
        };
        match started {
            Ok(run) => {
                doc.softcore = Some(run);
                self.status = t!("softcore.status.started").to_owned();
            }
            Err(e) => self.status = e,
        }
    }

    /// Start pushing the active document's 3D model as the 3D panel is set, aimed by the
    /// camera (外力最適化, see [`crate::push`]).
    fn start_push(&mut self) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        if doc.is_pushing() || doc.three_d.is_running() {
            return;
        }
        let (force_field, solvation) = (doc.three_d.force_field, doc.three_d.solvation);
        let job = &doc.three_d;
        let Some(model) = job.model() else {
            return;
        };
        let Some(basis) = self.view3d.screen_basis(model) else {
            self.status = t!("three_d.push.no_view").to_owned();
            return;
        };
        let selected: Vec<usize> = job.edit.selected.iter().copied().collect();
        let constraints = job.edit.active_constraints(model.atoms.len());
        let terms = job.edit.active_torsion_terms(model.atoms.len());
        let started = crate::push::Run::start(
            model,
            force_field,
            solvation,
            constraints,
            terms,
            &selected,
            &job.edit.picked,
            &self.view3d.push,
            &basis,
            doc.plate,
        );
        self.status = match started {
            Ok(run) => {
                let message = t!("three_d.push.status.started", kind = run.kind.label());
                // The plate the push drops onto is the one drawn.
                if let crate::three_d::push::Pull::Floor { plate } = run.params().pull {
                    doc.plate = Some(plate);
                }
                doc.push = Some(run);
                message
            }
            Err(e) => e,
        };
    }

    /// Put what the pushes have done into their models, each run one undoable step, and keep
    /// frames coming while any runs.
    fn poll_push(&mut self, ctx: &egui::Context) {
        let mut running = false;
        for (i, doc) in self.docs.iter_mut().enumerate() {
            let Some(run) = &mut doc.push else {
                continue;
            };
            let polled = run.poll();
            if let Some(coords) = polled.coords {
                doc.apply_push_frame(coords);
            }
            match polled.ended {
                None => running = true,
                Some(ended) => {
                    let message = match ended {
                        Ok(()) => t!("three_d.push.status.stopped").to_owned(),
                        Err(e) => t!("three_d.push.status.failed", error = e),
                    };
                    doc.push = None;
                    if i == self.active {
                        self.status = message;
                    }
                }
            }
        }
        if running {
            ctx.request_repaint();
        }
    }

    /// Collect finished soft-core builds: a model's replaces it (one undoable step), an
    /// assembly's opens as a new document. Keeps frames coming while any runs.
    fn poll_softcore(&mut self, ctx: &egui::Context) {
        let mut running = false;
        let mut opened = Vec::new();
        for (i, doc) in self.docs.iter_mut().enumerate() {
            let Some(run) = &mut doc.softcore else {
                continue;
            };
            let Some(outcome) = run.poll() else {
                running |= run.is_running();
                continue;
            };
            let message = match outcome {
                softcore::Outcome::Cancelled => t!("softcore.status.cancelled").to_owned(),
                softcore::Outcome::Failed(e) => t!("softcore.status.failed", error = e),
                softcore::Outcome::Built(model) => match run.target {
                    softcore::Target::Model => apply_softcore_model(doc, model),
                    softcore::Target::Assembly => {
                        let energy = format!("{:.1}", model.energy);
                        let unit = model.energy_unit.clone();
                        opened.push(model);
                        t!(
                            "softcore.status.assembly_built",
                            energy = energy,
                            unit = unit
                        )
                    }
                },
            };
            if i == self.active {
                self.status = message;
            }
        }
        for model in opened {
            match three_d::read::read(three_d::read::Format3d::Mol, &model.molfile) {
                Ok(mut structure) => {
                    // The model as built, its energy included (the file holds coordinates only).
                    structure.model = Some(model);
                    self.untitled += 1;
                    self.docs.push(Document::untitled_with_structure_3d(
                        &self.config,
                        self.untitled,
                        structure,
                    ));
                    self.active = self.docs.len() - 1;
                    self.view = ViewMode::ThreeD;
                }
                Err(e) => self.status = t!("softcore.status.failed", error = e),
            }
        }
        if running {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Follow the update: collect what its threads have finished and show its dialogs.
    fn update_update(&mut self, ctx: &egui::Context) {
        let polled = self.update.poll(self.work_is_running());
        self.run_update_event(ctx, polled);
        if self.update.is_quitting() && self.pending_close.is_none() && !self.quit_confirmed {
            self.update.quit_called_off();
        }
        let answered = ui::update::show(ctx, &mut self.update);
        self.run_update_event(ctx, answered);
        if self.update.is_busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn run_update_event(&mut self, ctx: &egui::Context, event: Option<Event>) {
        match event {
            None => {}
            Some(Event::OpenPage(page)) => update::open_page(&page),
            Some(Event::Failed {
                error,
                release_page,
            }) => {
                self.status = t!("update.failed", error = error);
                update::open_page(&release_page);
            }
            // With unsaved documents this asks first; see `quit_called_off` above.
            Some(Event::Quit) => self.request_quit(ctx),
        }
    }

    fn update_window_title(&mut self, ctx: &egui::Context) {
        let title = match self.active_doc() {
            Some(doc) if doc.has_unsaved_work() => {
                format!("{} ● — {}", doc.title(), crate::APP_NAME)
            }
            Some(doc) => format!("{} — {}", doc.title(), crate::APP_NAME),
            None => crate::APP_NAME.to_owned(),
        };
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }

    /// Ask about the unsaved changes of [`OpenDrawApp::pending_close`]. A CDX/CDXML document
    /// with work its file cannot hold ([`Document::unheld_work`]) is offered a package to save
    /// it in (and, when the drawing has changes too, saving only the drawing to its file).
    fn unsaved_changes_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending_close else {
            return;
        };
        enum Choice {
            Save,
            SavePackage,
            SaveDrawing,
            Discard,
            Cancel,
        }
        let mut choice = None;
        let modal = egui::Modal::new(egui::Id::unique("unsaved_changes")).show(ctx, |ui| {
            ui.set_width(400.0);
            // The work a tab's file cannot hold, and whether its file is out of date too.
            let mut tab_work = None;
            match pending {
                PendingClose::Tab(i) => {
                    let doc = &self.docs[i];
                    let work = doc.unheld_work();
                    ui.heading(t!("dialog.unsaved.tab_title"));
                    let name = doc.title();
                    if work.is_empty() {
                        ui.label(t!("dialog.unsaved.tab_message", name = name));
                    } else {
                        let items: Vec<String> =
                            work.iter().map(|part| part.label().to_owned()).collect();
                        let items = io::join_list(&items);
                        ui.label(if doc.is_dirty() {
                            t!(
                                "dialog.unsaved.changes_and_work_message",
                                name = name,
                                items = items
                            )
                        } else {
                            t!("dialog.unsaved.work_message", name = name, items = items)
                        });
                        tab_work = Some(doc.is_dirty());
                    }
                }
                PendingClose::Quit => {
                    let count = self.docs.iter().filter(|d| d.has_unsaved_work()).count();
                    ui.heading(t!("dialog.unsaved.quit_title"));
                    ui.label(tn!("dialog.unsaved.quit_message", count));
                    if self.docs.iter().any(|d| !d.unheld_work().is_empty()) {
                        ui.label(t!("dialog.unsaved.quit_work_note"));
                    }
                }
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                match tab_work {
                    None => {
                        if ui.add(Button::new(t!("dialog.unsaved.save"))).clicked() {
                            choice = Some(Choice::Save);
                        }
                    }
                    Some(drawing_changed) => {
                        if ui
                            .add(Button::new(t!("dialog.unsaved.save_package")))
                            .clicked()
                        {
                            choice = Some(Choice::SavePackage);
                        }
                        if drawing_changed
                            && ui
                                .add(Button::new(t!("dialog.unsaved.save_drawing")))
                                .clicked()
                        {
                            choice = Some(Choice::SaveDrawing);
                        }
                    }
                }
                if ui.add(Button::new(t!("dialog.unsaved.discard"))).clicked() {
                    choice = Some(Choice::Discard);
                }
                if ui.add(Button::new(t!("common.cancel"))).clicked() {
                    choice = Some(Choice::Cancel);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(Choice::Cancel);
        }
        let Some(choice) = choice else { return };
        self.pending_close = None;
        match (pending, choice) {
            (_, Choice::Cancel) => {}
            // Closed only once nothing is left unsaved: a package dialog answered with another
            // format, say, leaves the work where it was.
            (PendingClose::Tab(i), Choice::Save) => {
                if self.save_doc(i) && !self.docs[i].has_unsaved_work() {
                    self.remove_tab(i);
                }
            }
            (PendingClose::Tab(i), Choice::SavePackage) => {
                if self.save_doc_as_package(i) && !self.docs[i].has_unsaved_work() {
                    self.remove_tab(i);
                }
            }
            // The user gives up what the file cannot hold.
            (PendingClose::Tab(i), Choice::SaveDrawing) => {
                if self.save_doc(i) {
                    self.remove_tab(i);
                }
            }
            (PendingClose::Tab(i), Choice::Discard) => self.remove_tab(i),
            // Quitting offers Save only.
            (PendingClose::Quit, Choice::Save | Choice::SavePackage | Choice::SaveDrawing) => {
                if self.save_all_unsaved() {
                    self.quit_confirmed = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            (PendingClose::Quit, Choice::Discard) => {
                self.quit_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Save every document with unsaved work, for quitting: to its own file, or as a package
    /// when it has work its file cannot hold (see [`Document::unheld_work`]). Stops at the
    /// first one not saved (a cancelled dialog or an error): the user has changed their mind
    /// or needs to see what went wrong. Returns whether every one was saved.
    fn save_all_unsaved(&mut self) -> bool {
        let unsaved: Vec<usize> = (0..self.docs.len())
            .filter(|&i| self.docs[i].has_unsaved_work())
            .collect();
        unsaved.into_iter().all(|i| {
            let saved = if self.docs[i].unheld_work().is_empty() {
                self.save_doc(i)
            } else {
                self.save_doc_as_package(i)
            };
            saved && !self.docs[i].has_unsaved_work()
        })
    }

    /// Re-read the user's fragments and hand the merged list to the app's config and every open
    /// editor, so a change applies at once.
    fn reload_fragments(&mut self) {
        self.fragment_entries = self.fragment_store.entries();
        self.config.fragments = self
            .fragment_entries
            .iter()
            .map(|e| e.def.clone())
            .collect();
        for doc in &mut self.docs {
            doc.editor.config.fragments = self.config.fragments.clone();
        }
        // Formulas and weights read labels with the same names (and the formula-only ligands).
        fragments::install_formula_groups(&self.config.fragments);
    }

    fn fragment_window(&mut self, ctx: &egui::Context) {
        if !self.fragment_manager.open {
            return;
        }
        let cx = ManagerContext {
            entries: &self.fragment_entries,
            style: &self.config.style,
            selected: self.active_doc().map(|d| d.editor.selected_atoms.len()),
            dir: self.fragment_store.dir(),
        };
        let Some(action) = self.fragment_manager.show(ctx, &cx) else {
            return;
        };
        let store = &self.fragment_store;
        let result = match &action {
            FragmentAction::AddFromSelection(name) => self
                .active_doc()
                .ok_or_else(|| t!("app.status.no_document").to_owned())
                .and_then(|doc| fragments::selection_fragment(&doc.editor, name))
                .and_then(|def| {
                    store.save(&def)?;
                    Ok(tn!(
                        "app.status.fragment_added",
                        def.atoms.len(),
                        name = def.name
                    ))
                }),
            FragmentAction::Delete(name) => store
                .delete(name)
                .map(|()| t!("app.status.fragment_deleted", name = name)),
            FragmentAction::Rename { from, to } => store
                .rename(from, to)
                .map(|()| t!("app.status.fragment_renamed", from = from, to = to)),
            FragmentAction::SetNext { name, atom } => {
                store.set_next(name, *atom).map(|()| match atom {
                    Some(_) => t!("app.status.fragment_next_set", name = name),
                    None => t!("app.status.fragment_next_cleared", name = name),
                })
            }
            FragmentAction::OpenFolder => match store.dir() {
                Some(dir) => fragments::open_in_file_manager(dir).map(|()| String::new()),
                None => Err(t!("app.status.settings_folder_missing").to_owned()),
            },
        };
        if result.is_ok() && matches!(action, FragmentAction::AddFromSelection(_)) {
            self.fragment_manager.clear_new_name();
        }
        if action != FragmentAction::OpenFolder {
            self.reload_fragments();
        }
        match &result {
            // Opening the folder needs no message.
            Ok(message) if message.is_empty() => return,
            Ok(message) => self.status = message.clone(),
            Err(_) => {}
        }
        self.fragment_manager.set_result(result);
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_about;
        egui::Window::new(t!("dialog.about.title"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.heading(crate::APP_NAME);
                ui.label(t!("dialog.about.version", version = crate::APP_VERSION));
                ui.separator();
                ui.label(env!("CARGO_PKG_DESCRIPTION"));
                ui.label(t!(
                    "dialog.about.license",
                    license = env!("CARGO_PKG_LICENSE")
                ));
                ui.hyperlink(env!("CARGO_PKG_REPOSITORY"));
                if ui
                    .add(Button::new(t!("dialog.about.third_party")))
                    .clicked()
                {
                    self.show_licenses = true;
                }
            });
        self.show_about = open;
        self.licenses_window(ctx);
    }

    /// The third-party licenses ([`crate::THIRD_PARTY_LICENSES`]), as the text file reads.
    fn licenses_window(&mut self, ctx: &egui::Context) {
        if !self.show_licenses {
            return;
        }
        // Some ten thousand lines: only those in view are laid out.
        static LINES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
        let lines = LINES.get_or_init(|| crate::THIRD_PARTY_LICENSES.lines().collect());
        let mut open = true;
        egui::Window::new(t!("dialog.about.third_party"))
            .open(&mut open)
            // About 80 columns, the width the license texts are written to.
            .default_size([720.0, 480.0])
            .show(ctx, |ui| {
                let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
                egui::ScrollArea::both().auto_shrink(false).show_rows(
                    ui,
                    row_height,
                    lines.len(),
                    |ui, range| {
                        for line in &lines[range] {
                            ui.add(
                                egui::Label::new(egui::RichText::new(*line).monospace()).extend(),
                            );
                        }
                    },
                );
            });
        self.show_licenses = open;
    }
}

/// A monomer read from the 3D structure file at `path`, named after the file.
fn read_component(path: &Path) -> Result<Component, String> {
    let format = Format3d::from_path(path).ok_or_else(|| io::Error::UnknownFormat.to_string())?;
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let opened = three_d::read::read(format, &text).map_err(|e| e.to_string())?;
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

/// The status bar after `doc` was saved as `format`: that it was, and what the file leaves out
/// (see [`Document::left_out_of`]).
fn saved_status(doc: &Document, format: Format) -> String {
    let left_out: Vec<String> = doc
        .left_out_of(format)
        .into_iter()
        .map(|part| part.label().to_owned())
        .collect();
    if left_out.is_empty() {
        t!("app.status.saved", name = doc.title())
    } else {
        t!(
            "app.status.saved_left_out",
            name = doc.title(),
            items = io::join_list(&left_out)
        )
    }
}

/// What an open text box needs of the bars drawn before the canvas, after them: a press on the
/// toolbar's format section (`format`) is part of typing the text, not the press elsewhere that
/// commits it; and the Escape or Enter that closed a bar's popup this frame (one was open as the
/// frame began, `popup_was_open`, and none is now) was the popup's, not the box's to cancel or
/// commit it (the editor only sees that no popup is open).
fn after_bars(
    ctx: &egui::Context,
    editor: Option<&mut chembuider_rs::ChemStructEditor>,
    format: Option<egui::Rect>,
    popup_was_open: bool,
) {
    if let (Some(editor), Some(format)) = (editor, format)
        && editor.text_edit.is_some()
    {
        editor.keep_text_edit_open_over(format);
    }
    if popup_was_open && !egui::Popup::is_any_open(ctx) {
        ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
        });
    }
}

/// Before the central view: an Escape pressed while a popup had the keyboard (one was open as
/// the frame began, `popup_was_open`) is the popup's, to close it, not the view's to clear its
/// selection with. A popup the view draws itself (the canvas's or the 3D view's right-click
/// menu) would only see the key after the view, so it is closed here; one drawn earlier (a
/// menu, a list in a bar or a panel) has closed already.
fn escape_for_popups(ctx: &egui::Context, popup_was_open: bool) {
    if popup_was_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        egui::Popup::close_all(ctx);
    }
}

/// The analysis panel, labelled in Japanese like the rest of the window.
/// The canvas of the active document, with a menu on right-click: ChemDraw's bond menu on a
/// bond, 3D化 for the molecule clicked on (or the selected ones, or the whole drawing), and the
/// 書式 menu's items.
fn editor_canvas(
    ui: &mut egui::Ui,
    doc: &mut Document,
    context_atom: &mut Option<u32>,
    appearance: &mut ui::appearance::Appearance,
    out: &mut Vec<Command>,
) {
    let response = doc.show(ui).response;
    if doc.take_paste_request() {
        out.push(Command::Paste);
    }
    if doc.take_mechanism_request() {
        out.push(Command::ApplyMechanism);
    }
    match doc.take_clipboard_request() {
        Some(crate::ole::Clip::Copy) => out.push(Command::Copy),
        Some(crate::ole::Clip::Cut) => out.push(Command::Cut),
        None => {}
    }
    let editor = &mut doc.editor;
    if editor.take_clicked_layout().is_some() {
        out.push(Command::LayoutTab);
    }
    // The eyedropper takes the canvas's clicks while a colour is being picked.
    ui::eyedropper::canvas(ui, response.rect, editor, appearance, out);
    // The pointer is over the menu while it is open, so the atom under it is taken now, the
    // way the editor keeps the bond (see `context_bond`).
    let clicked_at = egui::Id::unique("canvas_clicked_at");
    if response.secondary_clicked() {
        *context_atom = response
            .interact_pointer_pos()
            .and_then(|pos| editor.hit_test_atom(pos, response.rect.center()));
        let at = response
            .interact_pointer_pos()
            .map(|pos| editor.screen_to_mol(pos, response.rect.center()));
        ui.data_mut(|d| d.insert_temp(clicked_at, at));
    }
    if let Some(tip) = editor
        .hovered_atom
        .and_then(|a| crate::compound::tip(editor, a))
        .or_else(|| crate::compound::text_tip(editor, editor.hovered_object?))
        && !egui::Popup::is_any_open(ui.ctx())
    {
        response.clone().on_hover_text_at_pointer(tip);
    }
    // The choice is applied after the menu closure lets go of the editor.
    let mut chosen = None;
    let mut make_3d = None;
    let menu = response.context_menu(|ui| {
        let bond = editor
            .context_bond()
            .and_then(|id| editor.molecule.bond_by_id(id));
        match bond {
            Some(bond) => chosen = bond_menu(ui, bond, true),
            None => {
                ui.weak(t!("app.canvas.bond_hint"));
            }
        }
        ui.separator();
        let clicked = context_atom.or(bond.map(|b| b.begin));
        let target = three_d::part::target(
            &editor.molecule,
            editor.selected_atoms.iter().copied(),
            clicked,
        );
        if ui
            .add_enabled(target.is_some(), Button::new(t!("app.canvas.make_3d")))
            .on_hover_text(make_3d_tip(editor, clicked))
            .on_disabled_hover_text(t!("app.canvas.drawing_empty"))
            .clicked()
        {
            make_3d = target;
            ui.close();
        }
        ui.separator();
        let at = ui
            .data(|d| d.get_temp::<Option<[f32; 2]>>(clicked_at))
            .flatten();
        crate::compound::Items::of(editor, clicked, at).show(ui, out);
        ui.separator();
        ui::layout_panel::context_items(ui, editor, out);
        ui.separator();
        ui::menu::on_arrow_items(ui, editor.can_add_layout(), editor.is_on_arrow(), out);
        ui.separator();
        let selection = ui::appearance::Selection::of(editor);
        ui::appearance::items(ui, appearance, Some(selection), out);
    });
    if menu.is_none() {
        editor.clear_context_bond();
        *context_atom = None;
    }
    if let (Some(action), Some(id)) = (chosen, editor.context_bond()) {
        editor.apply_bond_menu(id, action);
    }
    if let Some(scope) = make_3d {
        out.push(Command::Make3d(scope));
    }
}

/// What 3D化 in the canvas's menu turns into a model, for its tooltip.
fn make_3d_tip(editor: &chembuider_rs::ChemStructEditor, clicked: Option<u32>) -> &'static str {
    let exists = |id: &u32| editor.molecule.atom_by_id(*id).is_some();
    if editor.selected_atoms.iter().any(exists) {
        t!("app.canvas.make_3d_selection_tip")
    } else if clicked.as_ref().is_some_and(exists) {
        t!("app.canvas.make_3d_molecule_tip")
    } else {
        t!("app.canvas.make_3d_drawing_tip")
    }
}

/// Shown when every document is closed.
fn welcome(ui: &mut egui::Ui, out: &mut Vec<Command>) {
    ui.centered_and_justified(|ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() / 3.0);
            ui.heading(crate::APP_NAME);
            ui.add_space(12.0);
            if ui.add(Button::new(t!("app.welcome.new"))).clicked() {
                out.push(Command::New);
            }
            if ui.add(Button::new(t!("app.welcome.open"))).clicked() {
                out.push(Command::Open);
            }
            ui.add_space(8.0);
            ui.weak(t!("app.welcome.drop_hint"));
        });
    });
}

/// With the app gone there is no status bar to say this in. Most failures leave the app as it was
/// and the Release page says the rest, but only the user can sort out [`update::Error::Stranded`].
fn report_failed_install(error: &update::Error) {
    eprintln!("{error}");
    if matches!(error, update::Error::Stranded(_)) {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(t!("update.stranded_title"))
            .set_description(t!("update.failed", error = error))
            .show();
    }
}

impl OpenDrawApp {
    /// The expanded right panel of the active document in the current view: its title, then
    /// what the view keeps in sight, its tabs, the tab's contents (scrolling) and a footer if
    /// it has one, laid out alike in every view (see [`ui::panel`]). Returns `true` when its
    /// collapse button was clicked.
    fn right_panel(&mut self, ui: &mut egui::Ui, commands: &mut Vec<Command>) -> bool {
        let view = self.view;
        let Some(doc) = self.docs.get_mut(self.active) else {
            return false;
        };
        let mut message = None;
        let collapse = ui::panel::expanded(ui, ui::panel::title(view), |ui| match view {
            ViewMode::Assembly => {
                let mut display = self.view3d.display();
                message = ui::assembly::panel(
                    ui,
                    Some(doc),
                    &mut self.assembly_view,
                    &mut display,
                    &mut self.searches.scan,
                    commands,
                );
                self.view3d.set_display(display);
            }
            ViewMode::ThreeD => {
                message = ui::view3d::edit_panel(
                    ui,
                    Some(doc),
                    &mut self.view3d,
                    &mut self.searches,
                    commands,
                );
                self.devices = crate::compute::devices();
            }
            ViewMode::TwoD => {
                ui::properties::tabs(ui, &mut self.properties_tab);
                let tab = self.properties_tab;
                ui::panel::scroll(ui, tab, |ui| match tab {
                    // Of the selection only: nothing is analysed without one.
                    ui::properties::Tab::Analysis => ui::properties::analysis(
                        ui,
                        &mut self.analysis,
                        &doc.editor.molecule,
                        &doc.editor.selected_atoms,
                        &self.config,
                        &mut self.online_lookup,
                    ),
                    ui::properties::Tab::Design => {
                        ui::design_panel::panel(ui, &doc.editor, &mut self.appearance, commands);
                    }
                    ui::properties::Tab::Layout => {
                        ui::layout_panel::panel(ui, &doc.editor, commands);
                    }
                });
            }
        });
        if let Some(message) = message {
            self.status = message;
        }
        collapse
    }

    /// Show the search `tab` in the right panel, expanding it: the 3D panel's tab, or the
    /// assembly panel's スキャン tab when the scan is asked for in the assembly view (where it
    /// scans the design).
    fn open_search(&mut self, tab: ui::view3d::Tab3d) {
        if tab == ui::view3d::Tab3d::Scan && self.view.is_assembly() {
            self.assembly_view.tab = ui::assembly::PanelTab::Scan;
        } else {
            self.view = ViewMode::ThreeD;
            self.view3d.tab = tab;
        }
        self.show_properties = true;
    }

    /// Whether the right panel shows one of the searches, which needs it wider.
    fn wide_panel(&self) -> bool {
        match self.view {
            ViewMode::ThreeD => {
                let has_model = self
                    .docs
                    .get(self.active)
                    .is_some_and(|d| d.three_d.shown_model().is_some());
                self.view3d.tab.shown(has_model).is_search()
            }
            ViewMode::Assembly => self.assembly_view.tab == ui::assembly::PanelTab::Scan,
            ViewMode::TwoD => false,
        }
    }
}

impl eframe::App for OpenDrawApp {
    /// Called by eframe on a timer and at shutdown (needs the `persistence` feature).
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, self);
    }

    /// egui is only told of the focus when it changes, and misses the window getting it as it
    /// opens: until another window was switched to and back, the app would run as if it had none,
    /// and Ctrl+V (which asks for it) would do nothing. The window itself knows.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if raw.viewport().focused == Some(true) {
            raw.focused = true;
        }
    }

    /// The last thing the app does: the installer needs it gone.
    fn on_exit(&mut self) {
        crate::compute::gpu::closing();
        self.finish_recovery();
        self.update.cancel();
        if self.quit_confirmed
            && let Some((prepared, release_page)) = self.update.take_for_exit()
            && let Err(error) = prepared.apply(&release_page)
        {
            report_failed_install(&error);
            update::open_page(&release_page);
        }
    }

    /// Runs every frame, also while the window is hidden: the OLE server's messages.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_ole(ctx);
        self.autosave_tick(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // Cloning a Context is cheap (it is an Arc) and frees up `ui` for the panels below.
        let ctx = ui.ctx().clone();
        self.render_state = frame.wgpu_render_state().cloned();
        // The window must not grow past what the GPU can draw (see `window_size`).
        #[cfg(windows)]
        if let Some(render_state) = &self.render_state {
            window_size::limit(frame, render_state.device.limits().max_texture_dimension_2d);
        }
        // Remember the UI scale the user set with Ctrl + / Ctrl - for the next launch. (Read
        // here, inside a pass: before the first one it is still what egui itself remembered.)
        self.ui_zoom = ctx.zoom_factor();
        let mut commands = Vec::new();

        crate::i18n::keys::set_os(ctx.os());
        let lang = crate::i18n::language();
        if self.fonts_for != Some(lang) {
            crate::i18n::fonts::install(&ctx, lang);
            self.fonts_for = Some(lang);
        }
        crate::input::take_app_keys(&ctx, self.view, &mut commands);
        self.format_shortcuts(&ctx, &mut commands);
        // Ctrl+C (and Ctrl+X) in the 3D and assembly views copies the view, as Edit > Copy
        // does (the drawing's canvas takes its own).
        if !self.view.is_drawing()
            && !self.docs.is_empty()
            && crate::ole::take_view_copy_shortcut(&ctx)
        {
            commands.push(Command::Copy);
        }
        ctx.input(|i| {
            for file in &i.raw.dropped_files {
                commands.push(Command::OpenPath(file.path().to_owned()));
            }
        });
        if ctx.input(|i| i.viewport().close_requested()) {
            // Embedded objects are written back into their documents rather than asked about.
            self.close_all_embedded();
        }
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quit_confirmed
            && self.docs.iter().any(Document::has_unsaved_work)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending_close = Some(PendingClose::Quit);
        }

        self.poll_3d(&ctx);
        ui::scan::poll(&ctx, &mut self.docs);
        ui::conformer::poll(&ctx, &mut self.docs);
        ui::dimer::poll(&ctx, &mut self.docs);
        self.poll_softcore(&ctx);
        self.poll_push(&ctx);
        // A gesture on the assembly (dragging a value) is one undo step, closed on release.
        if !ctx.input(|i| i.pointer.any_down())
            && let Some(doc) = self.docs.get_mut(self.active)
        {
            doc.assembly.settle();
        }
        // The assembly takes in the changes of the 3D model it was made from when it is shown.
        if self.view.is_assembly() {
            self.follow_3d_model(&ctx);
        }
        // Escape gives up picking a colour from the canvas before a popover or the drawing
        // sees it.
        self.appearance.begin_frame(&ctx);
        // Whether a popup (a menu, a toolbar list) had the keyboard as the frame began.
        let popup_was_open = egui::Popup::is_any_open(&ctx);
        // The menu bar and the toolbar edit the 書式 colours and the text format controls while
        // `state` holds on to the app.
        let mut appearance = std::mem::take(&mut self.appearance);
        let mut text_format = std::mem::take(&mut self.text_format);
        let state = self.menu_state();
        let visuals = ui.visuals().clone();
        let dark = visuals.dark_mode;
        // Bars as in the design: the menu and status bars on the lightest surface, the toolbar
        // and side panels on the panel colour, each separated by a hairline.
        let bar = |fill: egui::Color32, x: i8, y: i8| {
            egui::Frame::new()
                .fill(fill)
                .inner_margin(egui::Margin::symmetric(x, y))
                .stroke(visuals.widgets.noninteractive.bg_stroke)
        };
        let surface = if dark {
            visuals.panel_fill
        } else {
            egui::Color32::WHITE
        };
        egui::Panel::top("menu_bar")
            .frame(bar(surface, 8, 2))
            .show(ui, |ui| {
                ui::menu::menu_bar(ui, &state, &mut appearance, &mut commands)
            });
        let format = egui::Panel::top("toolbar")
            .frame(bar(visuals.panel_fill, 10, 6))
            .show(ui, |ui| {
                ui::menu::toolbar(ui, &state, &mut text_format, &mut appearance, &mut commands)
            })
            .inner;
        self.appearance = appearance;
        self.text_format = text_format;
        after_bars(
            &ctx,
            self.docs.get_mut(self.active).map(|d| &mut d.editor),
            format,
            popup_was_open,
        );
        egui::Panel::bottom("status_bar")
            .frame(bar(surface, 12, 4))
            .show(ui, |ui| {
                ui::status::status_bar(ui, self.docs.get(self.active), &self.status)
            });

        let view = self.view;
        if let Some(doc) = self.docs.get_mut(self.active) {
            // The drawing tools only act on the canvas, which the other views replace.
            if view.is_drawing() {
                egui::Panel::left("palette")
                    .frame(bar(visuals.panel_fill, 0, 0).inner_margin(ui::palette::PALETTE_MARGIN))
                    .resizable(false)
                    .exact_size(ui::palette::PALETTE_WIDTH)
                    .show(ui, |ui| {
                        ui::palette::palette(
                            ui,
                            &mut doc.editor,
                            &mut doc.canvas_tools,
                            &mut self.custom_element,
                            &mut commands,
                        )
                    });
            }
        }
        if self.docs.get(self.active).is_some() {
            // The right panel follows the view: the drawing's, 3D 編集 of the model, or the
            // 集合体 panel, each laid out alike (see `ui::panel`).
            let title = ui::panel::title(view);
            if self.show_properties {
                // A search's plots and lists need more room than the other tabs.
                let sizes = if self.wide_panel() {
                    ui::panel::WIDE_SIZES
                } else {
                    ui::panel::SIZES
                };
                egui::Panel::right("properties")
                    .frame(bar(visuals.panel_fill, 14, 12))
                    .resizable(true)
                    .default_size(280.0)
                    .size_range(sizes)
                    .show(ui, |ui| {
                        if self.right_panel(ui, &mut commands) {
                            commands.push(Command::ToggleProperties);
                        }
                    });
            } else {
                // Collapsed: a narrow strip that expands the panel back to its last width.
                egui::Panel::right("properties_collapsed")
                    .frame(bar(visuals.panel_fill, 4, 10))
                    .resizable(false)
                    .exact_size(ui::panel::COLLAPSED_WIDTH)
                    .show(ui, |ui| {
                        if ui::panel::collapsed(ui, title) {
                            commands.push(Command::ToggleProperties);
                        }
                    });
            }
        }
        if !self.docs.is_empty() {
            egui::Panel::top("tabs")
                .frame(
                    bar(theme::canvas_back(dark), 10, 0).inner_margin(egui::Margin {
                        left: 10,
                        right: 10,
                        top: 6,
                        bottom: 0,
                    }),
                )
                .show(ui, |ui| {
                    ui::tabs::tab_strip(ui, &self.docs, self.active, &mut commands)
                });
        }
        escape_for_popups(&ctx, popup_was_open);
        let title = self.active_doc().map(Document::title).unwrap_or_default();
        let render_state = frame.wgpu_render_state();
        if view.is_3d() {
            self.prefer_document_camera();
        }
        // The central area shows one view: the drawing, or the 3D model or the assembly (on
        // its look's background or the one the user picked for it, in both themes).
        let central = if !view.is_drawing() && !self.docs.is_empty() {
            egui::Frame::new().fill(ui::background::color(self.viewer_background()))
        } else {
            egui::Frame::new()
                .fill(theme::canvas_back(dark))
                .inner_margin(egui::Margin::same(18))
        };
        egui::CentralPanel::default().frame(central).show(ui, |ui| {
            match self.docs.get_mut(self.active) {
                Some(doc) if view.is_3d() => ui::view3d::viewer_area(
                    ui,
                    &title,
                    Some(doc),
                    &mut self.view3d,
                    render_state,
                    &mut commands,
                ),
                Some(doc) if view.is_assembly() => ui::assembly::viewer_area(
                    ui,
                    &title,
                    Some(doc),
                    &mut self.assembly_view,
                    &self.view3d.display(),
                    render_state,
                ),
                Some(doc) => {
                    doc.suggest_mechanism = self.suggest_mechanism;
                    doc.editor.straighten = self.straighten;
                    doc.editor.arrow_gap = self.arrow_gap;
                    editor_canvas(
                        ui,
                        doc,
                        &mut self.context_atom,
                        &mut self.appearance,
                        &mut commands,
                    )
                }
                None => welcome(ui, &mut commands),
            }
        });
        self.track_3d_look();

        // `x` leaves a label that stands for no structure, or not with its bonds or charge; say so.
        if let Some(doc) = self.docs.get_mut(self.active) {
            doc.editor.unexpanded_label = None;
            let left = std::mem::take(&mut doc.editor.unexpanded_labels);
            if let Some(message) = fragments::unexpanded_message(&left) {
                self.tell_of_labels(message);
            }
        }
        for command in commands {
            self.run(&ctx, command);
        }
        // What became of a label, or why it was left as it is.
        if let Some(doc) = self.docs.get_mut(self.active)
            && !doc.editor.compound_notices.is_empty()
        {
            let notices = std::mem::take(&mut doc.editor.compound_notices);
            let mut told: Vec<String> = notices.iter().map(crate::compound::message).collect();
            told.dedup();
            self.tell_of_labels(told.join(" "));
        } else if let Some((active, mark, told)) = &self.told_of_labels {
            // It is over with the next thing that is done, be that an undo.
            let same = |doc: &Document| doc.editor.change_mark() == *mark;
            if *active != self.active || !self.docs.get(self.active).is_some_and(same) {
                if self.status == *told {
                    self.status.clear();
                }
                self.told_of_labels = None;
            }
        }
        // After the commands: one may have just switched to the 3D view, or opened a document
        // in it.
        self.regenerate_shown_3d(&ctx);
        // The active document remembers the view it is shown in, for when it is saved later
        // as a package (from another tab, or on quitting).
        self.note_view(self.active);
        // After the commands: one may have just asked for the picture of the view drawn above.
        let shown = (!view.is_drawing() && self.docs.get(self.active).is_some()).then_some(view);
        self.write_view_image(shown, frame.wgpu_render_state());
        self.unsaved_changes_dialog(&ctx);
        self.about_window(&ctx);
        self.recovery_dialog(&ctx);
        self.fragment_window(&ctx);
        // The work lost last time comes first: the update's prompt waits for that answer.
        if !self.show_recovery {
            self.update_update(&ctx);
        }
        self.update_window_title(&ctx);
        ui_zoom_keys(&ctx);
    }
}

/// Put a soft-core build's `model` into `doc`'s 3D model, as one undoable step, when the model
/// is still the structure built. The status message.
fn apply_softcore_model(doc: &mut Document, model: three_d::Model3d) -> String {
    let fits = doc
        .three_d
        .model()
        .is_some_and(|m| doc.softcore.as_ref().is_some_and(|run| run.fits(m)));
    let Some(current) = doc.three_d.model_mut().filter(|_| fits) else {
        return t!("softcore.status.model_changed").to_owned();
    };
    let before = std::mem::replace(current, model);
    let message = t!(
        "softcore.status.model_built",
        energy = format!("{:.1}", current.energy),
        unit = current.energy_unit
    );
    let next = current.clone();
    doc.three_d
        .edit
        .record_replacement(&before, &next, t!("softcore.undo_label"));
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::viewport3d::{LookKind, OutlineMode, Outlines, ViewLook};

    /// eframe's storage holding one saved state, as `app.ron` would.
    struct SavedState(String);

    impl eframe::Storage for SavedState {
        fn get_string(&self, key: &str) -> Option<String> {
            (key == eframe::APP_KEY).then(|| self.0.clone())
        }
        fn set_string(&mut self, _key: &str, value: String) {
            self.0 = value;
        }
        fn remove_string(&mut self, _key: &str) {
            self.0.clear();
        }
        fn flush(&mut self) {}
    }

    /// Settings a later version saved with values this one does not have still load: the right
    /// panel's tab and the push's kind as their defaults, the rest as saved, rather than every
    /// setting going back to its default. Settings this version saves still load as saved.
    #[test]
    fn settings_of_a_later_version_load_with_their_unknown_values_as_defaults() {
        use crate::three_d::push::PushKind;
        let storage = SavedState(
            "(show_properties: false, properties_tab: Reactions, \
             view3d: (numbers: true, push: (kind: Magnet, angle: 30.0)), check_updates: false)"
                .to_owned(),
        );
        let app: OpenDrawApp =
            eframe::get_value(&storage, eframe::APP_KEY).expect("the saved state did not load");
        assert_eq!(app.properties_tab, ui::properties::Tab::default());
        assert_eq!(app.view3d.push.kind, PushKind::default());
        assert_eq!(app.view3d.push.angle, 30.0);
        assert!(app.view3d.numbers);
        assert!(!app.show_properties && !app.check_updates);

        let mut storage = SavedState(String::new());
        let mut app = OpenDrawApp {
            properties_tab: ui::properties::Tab::Design,
            ..Default::default()
        };
        app.view3d.push.kind = PushKind::Spin;
        eframe::set_value(&mut storage, eframe::APP_KEY, &app);
        let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(back.properties_tab, ui::properties::Tab::Design);
        assert_eq!(back.view3d.push.kind, PushKind::Spin);
    }

    /// The push's strengths read however many kinds were saved: as 0.16 saved them (and this
    /// version does), with a kind a later version added after them, as a list, with fewer, or
    /// by kind with one this version does not know. The other settings load as saved.
    #[test]
    fn the_push_strengths_of_any_version_load_with_the_other_settings() {
        use crate::three_d::push::PushKind;
        let defaults = crate::push::Settings::default().strengths;
        for (strengths, expected) in [
            ("(6.0, 3.0, 7.0)", [6.0, 3.0, 7.0]),
            ("(6.0, 3.0, 7.0, 4.0)", [6.0, 3.0, 7.0]),
            ("[6.0, 3.0, 7.0, 4.0, 1.0]", [6.0, 3.0, 7.0]),
            ("(6.0,)", [6.0, defaults[1], defaults[2]]),
            (
                "{Floor: 7.0, Magnet: 4.0, Dryer: 6.0}",
                [6.0, defaults[1], 7.0],
            ),
        ] {
            let storage = SavedState(format!(
                "(recent: [\"a.cdxml\"], show_properties: false, \
                 view3d: (numbers: true, push: (kind: Spin, strengths: {strengths}, angle: 30.0)), \
                 check_updates: false)"
            ));
            let app: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY)
                .unwrap_or_else(|| panic!("{strengths}: the saved state did not load"));
            let push = app.view3d.push;
            assert_eq!(push.strengths, expected, "{strengths}");
            assert_eq!(
                (push.kind, push.angle),
                (PushKind::Spin, 30.0),
                "{strengths}"
            );
            assert!(app.view3d.numbers && !app.show_properties && !app.check_updates);
            assert_eq!(app.recent, [PathBuf::from("a.cdxml")], "{strengths}");
        }

        // Written as 0.16 wrote them, one for each kind in order, and read back.
        let mut storage = SavedState(String::new());
        let mut app = OpenDrawApp::default();
        app.view3d.push.strengths = [6.0, 3.0, 7.0];
        eframe::set_value(&mut storage, eframe::APP_KEY, &app);
        assert!(
            storage.0.contains("strengths:(6.0,3.0,7.0)"),
            "{}",
            storage.0
        );
        let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(back.view3d.push.strengths, [6.0, 3.0, 7.0]);
    }

    /// The 3D panel's tab is remembered with the settings; one a later version added, or none
    /// saved (an earlier version's settings), reads as the default, 編集, the rest as saved.
    #[test]
    fn the_3d_panels_tab_is_remembered() {
        use ui::view3d::Tab3d;
        assert_eq!(Tab3d::default(), Tab3d::Edit);
        for tab in Tab3d::ALL {
            let mut storage = SavedState(String::new());
            let mut app = OpenDrawApp::default();
            app.view3d.tab = tab;
            eframe::set_value(&mut storage, eframe::APP_KEY, &app);
            let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
            assert_eq!(back.view3d.tab, tab);
        }
        for saved in ["(tab: Lighting, numbers: true)", "(numbers: true)"] {
            let storage = SavedState(format!("(show_properties: false, view3d: {saved})"));
            let app: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY)
                .unwrap_or_else(|| panic!("{saved}: the saved state did not load"));
            assert_eq!(app.view3d.tab, Tab3d::default(), "{saved}");
            assert!(app.view3d.numbers && !app.show_properties, "{saved}");
        }
    }

    /// The right panel reads alike in every view: its title, then the tabs, drawn by the same
    /// strip, then the contents. The title is the collapsed strip's too.
    #[test]
    fn every_views_panel_has_its_title_over_the_shared_tabs() {
        let mut app = app_with_one_untitled();
        let mut h = ui::appearance::tests::Harness::new();
        let tab = |label: &str, current: bool, enabled: bool| (label.to_owned(), current, enabled);
        let expected = [
            (
                ViewMode::TwoD,
                vec![
                    tab(t!("properties.title.analysis"), true, true),
                    tab(t!("design_panel.title"), false, true),
                    tab(t!("layout_panel.title"), false, true),
                ],
            ),
            (
                ViewMode::ThreeD,
                vec![
                    tab(t!("three_d.view.section_display"), false, true),
                    // No model yet: its tab, and those that need one greyed out.
                    tab(t!("three_d.view.section_model"), true, true),
                    tab(t!("three_d.view.section_edit"), false, false),
                    tab(t!("three_d.push.tab"), false, false),
                    tab(t!("three_d.view.tab_scan"), false, false),
                    tab(t!("three_d.view.tab_conformers"), false, false),
                ],
            ),
            (
                ViewMode::Assembly,
                vec![
                    tab(t!("assembly.view.tab_build"), true, true),
                    tab(t!("assembly.view.tab_display"), false, true),
                    tab(t!("assembly.view.tab_scan"), false, true),
                ],
            ),
        ];
        for (view, tabs) in expected {
            app.view = view;
            let mut commands = Vec::new();
            h.frame(Vec::new(), |ui| {
                assert!(!app.right_panel(ui, &mut commands));
            });
            assert_eq!(h.tabs(), tabs, "{view:?}");
            let title = ui::panel::title(view);
            assert!(
                h.text_pos(title).y < h.pos(&tabs[0].0).y,
                "{view:?}: the title is not above the tabs"
            );
            assert!(commands.is_empty(), "{view:?}");
        }
    }

    /// The 3D panel's tabs: 編集, 外力 and the searches act on the model, so without one they are greyed out
    /// (the strip keeps its tabs) and モデル is shown instead of the tab chosen, which comes back
    /// once there is a model. With one the default is 編集. What the picked atoms measure stays
    /// in sight above the tabs, whichever is open.
    #[test]
    fn the_3d_panels_tabs_need_a_model_to_edit_or_push_it() {
        use ui::view3d::Tab3d;
        let mut app = app_with_one_untitled();
        app.view = ViewMode::ThreeD;
        let mut h = ui::appearance::tests::Harness::new();
        let mut commands = Vec::new();
        let (display, model, edit, push) = (
            t!("three_d.view.section_display"),
            t!("three_d.view.section_model"),
            t!("three_d.view.section_edit"),
            t!("three_d.push.tab"),
        );
        let searches = [
            t!("three_d.view.tab_scan"),
            t!("three_d.view.tab_conformers"),
        ];
        let current = |h: &ui::appearance::tests::Harness| {
            h.tabs()
                .into_iter()
                .find(|(_, current, _)| *current)
                .map(|(label, _, _)| label)
        };
        let enabled = |h: &ui::appearance::tests::Harness| {
            h.tabs()
                .into_iter()
                .filter(|(_, _, enabled)| *enabled)
                .map(|(label, _, _)| label)
                .collect::<Vec<_>>()
        };

        // No model: a click on 編集 does nothing. (In a block: `show` borrows `app`.)
        {
            let mut show = |ui: &mut egui::Ui| {
                app.right_panel(ui, &mut commands);
            };
            h.frame(Vec::new(), &mut show);
            assert_eq!(current(&h).as_deref(), Some(model));
            assert_eq!(enabled(&h), [display, model]);
            h.click(edit, &mut show);
            h.click(display, &mut show);
            assert_eq!(current(&h).as_deref(), Some(display));
        }
        assert_eq!(app.view3d.tab, Tab3d::Display);

        // A model: every tab can be opened, and the default is 編集.
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        app.view3d.tab = Tab3d::default();
        {
            let mut show = |ui: &mut egui::Ui| {
                app.right_panel(ui, &mut commands);
            };
            h.frame(Vec::new(), &mut show);
            assert_eq!(
                enabled(&h),
                [[display, model, edit, push].as_slice(), &searches].concat()
            );
            assert_eq!(current(&h).as_deref(), Some(edit));
            h.click(push, &mut show);
            assert_eq!(current(&h).as_deref(), Some(push));
        }
        assert_eq!(app.view3d.tab, Tab3d::Push);

        // The O–H bond picked: its length shows above the tabs on any tab.
        app.docs[0].three_d.edit.picked = vec![0, 1];
        for tab in Tab3d::ALL {
            app.view3d.tab = tab;
            h.frame(Vec::new(), |ui| {
                app.right_panel(ui, &mut commands);
            });
            let bond = t!("three_d.view.bond_length");
            assert!(h.labels().iter().any(|l| l == bond), "{tab:?}");
            assert!(
                h.text_pos(bond).y < h.pos(display).y,
                "{tab:?}: the measurement is not above the tabs"
            );
        }

        // The model gone: モデル is shown, and the tab chosen kept for the next one.
        app.view3d.tab = Tab3d::Push;
        app.docs[0].three_d = three_d::Job::default();
        h.frame(Vec::new(), |ui| {
            app.right_panel(ui, &mut commands);
        });
        assert_eq!(current(&h).as_deref(), Some(model));
        assert_eq!(app.view3d.tab, Tab3d::Push);
        assert_eq!(Tab3d::Push.shown(false), Tab3d::Model);
        assert_eq!(Tab3d::Display.shown(false), Tab3d::Display);
        assert_eq!(Tab3d::Push.shown(true), Tab3d::Push);
        assert!(commands.is_empty());
    }

    /// Putting structures in a frame and clicking a frame's border show the 配置 tab, without
    /// opening a collapsed panel. A frame is cut whole, and released by itself.
    #[test]
    fn layout_frames_show_their_tab() {
        use chembuider_rs::molecule::LayoutKind;
        use ui::properties::Tab;
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        app.show_properties = false;
        app.run(&ctx, Command::AddLayout(LayoutKind::Row));
        assert_eq!(app.status, t!("layout_panel.status.nothing"));
        assert_eq!(app.properties_tab, Tab::Analysis);

        ui::layout_panel::tests::chains(&mut app.docs[0].editor, 3);
        let ids: Vec<u32> = app.docs[0]
            .editor
            .molecule
            .atoms
            .iter()
            .map(|a| a.id)
            .collect();
        app.docs[0].editor.selected_atoms.extend(ids);
        app.run(&ctx, Command::AddLayout(LayoutKind::Row));
        assert_eq!(app.properties_tab, Tab::Layout);
        assert!(!app.show_properties);
        let id = app.docs[0].editor.selected_layout().unwrap().id;
        assert!(app.menu_state().can_cut, "a frame is cut whole");

        // A setting tried and undone: the frame stays selected, and its tab has its settings.
        let gap = ui::layout_panel::LayoutChange::Gap(5.0);
        app.run(&ctx, Command::Layout(id, gap));
        for back in [Command::Undo, Command::Redo, Command::Undo] {
            app.run(&ctx, back);
            let selected = app.docs[0].editor.selected_layout();
            assert_eq!(selected.map(|f| f.id), Some(id));
            assert_eq!(app.properties_tab, Tab::Layout);
        }

        // Another tab, then a click on the border.
        app.properties_tab = Tab::Design;
        let mut h = crate::ui::appearance::tests::Harness::new();
        let mut appearance = ui::appearance::Appearance::default();
        let mut commands = Vec::new();
        let mut center = egui::Pos2::ZERO;
        let mut canvas = |ui: &mut egui::Ui| {
            center = ui.max_rect().center();
            editor_canvas(
                ui,
                &mut app.docs[0],
                &mut None,
                &mut appearance,
                &mut commands,
            );
        };
        h.frame(Vec::new(), &mut canvas);
        h.frame(Vec::new(), &mut canvas);
        let edge = app.docs[0]
            .editor
            .layout_rect(id, center)
            .unwrap()
            .left_center();
        h.click_at(edge, egui::PointerButton::Primary, |ui| {
            editor_canvas(
                ui,
                &mut app.docs[0],
                &mut None,
                &mut appearance,
                &mut commands,
            );
        });
        assert_eq!(commands, [Command::LayoutTab]);
        app.run(&ctx, commands.remove(0));
        assert_eq!(app.properties_tab, Tab::Layout);
        assert!(!app.show_properties);

        let before = app.docs[0].editor.molecule.clone();
        app.run(&ctx, Command::ReleaseLayout(id));
        assert_eq!(app.status, t!("layout_panel.status.released"));
        let editor = &mut app.docs[0].editor;
        assert_eq!(editor.molecule.atoms, before.atoms);
        assert!(editor.molecule.layouts.is_empty());
        assert!(editor.undo());
        assert_eq!(editor.molecule, before);
        assert!(editor.select_layout(id));
        assert!(editor.delete_copied(), "what a cut takes away");
        assert!(editor.molecule.is_blank());
    }

    /// The searches are tabs of the right panel: asking for one (from the menu, the toolbar or
    /// a button) shows its tab in the 3D view, expanding the panel, and the scan asked for in
    /// the assembly view is the assembly panel's. The panel is wider while a search is shown
    /// (with a model: without one モデル is shown instead).
    #[test]
    fn the_searches_open_as_tabs_of_a_wider_right_panel() {
        use ui::view3d::Tab3d;
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        app.show_properties = false;
        app.run(&ctx, Command::OpenConformers);
        assert_eq!(
            (app.view, app.view3d.tab),
            (ViewMode::ThreeD, Tab3d::Conformers)
        );
        assert!(app.show_properties);
        assert!(!app.wide_panel(), "no model: モデル is shown");
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        assert!(app.wide_panel());
        app.view3d.tab = Tab3d::Edit;
        assert!(!app.wide_panel());

        app.view = ViewMode::Assembly;
        app.run(&ctx, Command::OpenScan);
        assert_eq!(app.view, ViewMode::Assembly);
        assert_eq!(app.assembly_view.tab, ui::assembly::PanelTab::Scan);
        assert_eq!(app.view3d.tab, Tab3d::Edit);
        assert!(app.wide_panel());
    }

    /// What a force field leaves out or is not made for is said beside the model's energy and
    /// where a search or a scan under that force field is set up, the assembly's scan included.
    #[test]
    fn the_panels_say_what_to_know_about_a_force_field() {
        use ui::view3d::Tab3d;
        let gaff = three_d::ForceField::Gaff;
        let said = t!("three_d.caveat.gaff_water", force_field = gaff);
        // The search of two molecules is the dimer search.
        for (force_field, two) in [
            (gaff, false),
            (gaff, true),
            (three_d::ForceField::Mmff94, false),
        ] {
            let mut app = app_with_one_untitled();
            let drawing = app.docs[0].editor.molecule.clone();
            let mut model = water_model();
            if two {
                for i in 0..3 {
                    let mut atom = model.atoms[i].clone();
                    atom.pos[2] += 3.0;
                    model.atoms.push(atom);
                }
                for mut bond in model.bonds.clone() {
                    bond.begin += 3;
                    bond.end += 3;
                    model.bonds.push(bond);
                }
            }
            model.molfile = crate::scan::energy::molfile(&model.atoms, &model.bonds);
            model.force_field = force_field;
            app.docs[0].assembly.design.components =
                vec![crate::assembly::Component::from_model("water", &model); 2];
            app.docs[0].three_d = three_d::Job::with_model(model, &drawing);
            app.docs[0].three_d.force_field = force_field;
            app.assembly_view.tab = ui::assembly::PanelTab::Scan;
            for (view, tab) in [
                (ViewMode::ThreeD, Tab3d::Model),
                (ViewMode::ThreeD, Tab3d::Conformers),
                (ViewMode::ThreeD, Tab3d::Scan),
                (ViewMode::Assembly, Tab3d::Model),
            ] {
                app.view = view;
                app.view3d.tab = tab;
                let mut h = ui::appearance::tests::Harness::new();
                let mut commands = Vec::new();
                h.frame(Vec::new(), &mut |ui: &mut egui::Ui| {
                    app.right_panel(ui, &mut commands);
                });
                let shown = h.labels().contains(&said);
                assert_eq!(
                    shown,
                    force_field == gaff,
                    "{force_field}: {view:?} {tab:?}"
                );
            }
        }
    }

    /// The 表示 tab's Segments section stays out of the way: collapsed at the end of the tab,
    /// and opened without segments only a line and the buttons that make them. A button makes
    /// segments in one undoable step with a message in the status bar; a segment's row shows it
    /// and selects its atoms when clicked, opens to its settings, and its eye hides it.
    #[test]
    fn the_display_tabs_segments_stay_out_of_the_way_until_used() {
        use crate::three_d::segments::Action;
        use ui::view3d::Tab3d;
        let mut app = app_with_one_untitled();
        app.view = ViewMode::ThreeD;
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        app.view3d.tab = Tab3d::Display;
        let mut h = ui::appearance::tests::Harness::new();
        let mut commands = Vec::new();
        let header = t!("three_d.segments.header");
        let hint = t!("three_d.segments.hint");
        let by_molecule = t!("three_d.segments.by_molecule");
        let from_selection = t!("three_d.segments.from_selection");

        // In blocks: `show` borrows `app` and `commands`.
        {
            let mut show = |ui: &mut egui::Ui| {
                app.right_panel(ui, &mut commands);
            };
            h.frame(Vec::new(), &mut show);
            let labels = h.labels();
            assert!(labels.iter().any(|l| l == header), "{labels:?}");
            assert!(!labels.iter().any(|l| l == hint), "collapsed");
            h.click(header, &mut show);
            // Past the section's opening animation.
            for _ in 0..30 {
                h.frame(Vec::new(), &mut show);
            }
            assert!(h.labels().iter().any(|l| l == hint));
            assert!(!h.enabled(from_selection), "nothing selected");
            assert!(
                h.labels()
                    .iter()
                    .all(|l| l != t!("three_d.segments.release_all"))
            );
            h.click(by_molecule, &mut show);
        }
        assert_eq!(commands, [Command::Segments(Action::ByMolecule)]);
        let ctx = egui::Context::default();
        for command in std::mem::take(&mut commands) {
            app.run(&ctx, command);
        }
        assert_eq!(app.status, tn!("three_d.segments.by_molecule_done", 1));
        assert_eq!(app.docs[0].three_d.edit.segments.list.len(), 1);

        // Its row: clicking it selects its atoms; the eye hides it (an undoable step).
        let row = format!("1 UNL A · {}", tn!("three_d.segments.atoms", 3));
        {
            let mut show = |ui: &mut egui::Ui| {
                app.right_panel(ui, &mut commands);
            };
            h.frame(Vec::new(), &mut show);
            assert!(
                h.labels()
                    .iter()
                    .any(|l| l == &t!("three_d.segments.header_count", count = 1))
            );
            h.click(&row, &mut show);
            h.click(t!("three_d.segments.hide"), &mut show);
            h.click(t!("three_d.segments.open_row"), &mut show);
            assert!(h.labels().iter().any(|l| l == t!("three_d.segments.chain")));
        }
        let edit = &app.docs[0].three_d.edit;
        assert_eq!(edit.selected, [0, 1, 2].into());
        assert!(!edit.segments.list[0].visible);
        assert_eq!(
            edit.undo_label(),
            Some(t!("three_d.segments.undo_settings"))
        );
        assert!(commands.is_empty());

        app.run(&ctx, Command::Segments(Action::ReleaseAll));
        assert!(app.docs[0].three_d.edit.segments.is_empty());
        app.run(&ctx, Command::Undo);
        assert_eq!(app.docs[0].three_d.edit.segments.list.len(), 1);
    }

    /// Every 3D style name saved by an earlier version loads as the style that draws it now:
    /// the old light style (ball-and-stick with small atoms) and ball-and-stick as
    /// ball-and-stick, the sphere styles as spheres, an unknown name as the default. The state
    /// around them loads as saved.
    #[test]
    fn a_saved_3d_style_loads_as_the_style_that_draws_it() {
        use crate::ui::viewport3d::Style3d;
        for (saved, expected) in [
            ("Light", Style3d::BallAndStick),
            ("BallStick", Style3d::BallAndStick),
            ("BallAndStick", Style3d::BallAndStick),
            ("Spheres", Style3d::Spheres),
            ("SpaceFilling", Style3d::Spheres),
            ("Wireframe", Style3d::Wireframe),
            ("SomethingNewer", Style3d::default()),
        ] {
            let storage = SavedState(format!(
                "(show_properties: false, view3d: (style: {saved}, numbers: true))"
            ));
            let app: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY)
                .unwrap_or_else(|| panic!("{saved}: the saved state did not load"));
            assert_eq!(app.view3d.style, expected, "{saved}");
            assert!(app.view3d.numbers, "{saved}");
            // Saved before the outline existed: each look's checkbox as it is designed (off in
            // the standard look), as it was.
            assert_eq!(app.view3d.outlines, Outlines::designed(), "{saved}");
            assert!(!app.show_properties, "{saved}");
            // Saved before the background could be picked: the look's own, dark, as it was.
            assert_eq!(app.view3d.background, None, "{saved}");
            assert_eq!(app.viewer_background(), theme::VIEWER_BACKGROUND);
            // Saved before looks existed: the standard renderer in both views.
            assert_eq!(app.view3d.look, ViewLook::STANDARD, "{saved}");
        }
        // The default looks as it did before: ball-and-stick.
        assert_eq!(Style3d::default(), Style3d::BallAndStick);
    }

    /// Each look, with the schematic's and the sketch's options, is saved and restored as
    /// chosen; the toolbar's command sets the one the 3D and the assembly views share, from
    /// either of them.
    #[test]
    fn the_3d_look_round_trips() {
        use crate::ui::viewport3d::{LookKind, RingStyle, SchematicColors, SketchMedium};
        for kind in LookKind::ALL {
            let look = ViewLook {
                kind,
                rings: RingStyle::Loop,
                palette: SchematicColors::WarmGraphite,
                sketch: SketchMedium::ColoredPencil,
            };
            let mut storage = SavedState(String::new());
            let mut app = OpenDrawApp::default();
            app.view3d.look = look;
            eframe::set_value(&mut storage, eframe::APP_KEY, &app);
            let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
            assert_eq!(back.view3d.look, look);
        }
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let schematic = ViewLook {
            kind: LookKind::Schematic,
            ..ViewLook::STANDARD
        };
        app.view = ViewMode::Assembly;
        app.run(&ctx, Command::SetLook3d(schematic));
        assert_eq!(app.view3d.look, schematic, "the 3D view's too");
        app.view = ViewMode::ThreeD;
        app.run(&ctx, Command::SetLook3d(ViewLook::STANDARD));
        assert_eq!(app.view3d.display().look, ViewLook::STANDARD);
    }

    /// Each 3D style and each look's 輪郭線 checkbox, which the 3D view and the assembly view
    /// share, is saved and restored as chosen.
    #[test]
    fn the_3d_style_round_trips() {
        use crate::ui::viewport3d::Style3d;
        let patterns = [
            Outlines::designed(),
            Outlines::from_fn(|kind| !kind.designed_outline()),
            Outlines::from_fn(|_| true),
            Outlines::from_fn(|_| false),
        ];
        for style in Style3d::ALL {
            for outlines in patterns {
                let mut storage = SavedState(String::new());
                let mut app = OpenDrawApp::default();
                app.view3d.style = style;
                app.view3d.outlines = outlines;
                eframe::set_value(&mut storage, eframe::APP_KEY, &app);
                assert!(!storage.0.contains("outline_mode"), "{}", storage.0);
                let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
                assert_eq!(back.view3d.style, style);
                assert_eq!(back.view3d.outlines, outlines);
            }
        }
    }

    /// The viewers' background is one for both: picked in the 3D view or the assembly view for
    /// both, put back to the look's own with `None`, ignored in the drawing, and remembered. A
    /// colour picked is shown in any look.
    #[test]
    fn the_viewer_background_is_shared_by_both_views_and_remembered() {
        use crate::ui::viewport3d::LookKind;
        let ctx = egui::Context::default();
        let mut app = OpenDrawApp::default();
        assert_eq!(app.view3d.background, None);
        app.view = ViewMode::ThreeD;
        app.run(&ctx, Command::SetBackground3d(Some([255, 255, 255])));
        assert_eq!(app.view3d.display().background, Some([255, 255, 255]));
        app.view = ViewMode::Assembly;
        app.run(&ctx, Command::SetBackground3d(Some([10, 20, 30])));
        assert_eq!(app.view3d.display().background, Some([10, 20, 30]));
        app.view = ViewMode::TwoD;
        app.run(&ctx, Command::SetBackground3d(None));
        assert_eq!(
            app.view3d.background,
            Some([10, 20, 30]),
            "not from the drawing"
        );

        // In any look.
        app.view3d.look.kind = LookKind::Sketch;
        assert_eq!(app.viewer_background(), [10, 20, 30]);

        let mut storage = SavedState(String::new());
        eframe::set_value(&mut storage, eframe::APP_KEY, &app);
        let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(back.view3d.background, Some([10, 20, 30]));

        app.view = ViewMode::Assembly;
        app.run(&ctx, Command::SetBackground3d(None));
        assert_eq!(app.view3d.background, None);
        assert_eq!(app.viewer_background(), app.view3d.look.own_background());
        app.view3d.look.kind = LookKind::Standard;
        assert_eq!(
            app.viewer_background(),
            theme::VIEWER_BACKGROUND,
            "the standard look's own"
        );
    }

    /// Settings saved by the versions with one background for both viewers and a 輪郭線
    /// checkbox load as they were shown. The background was shown in the standard look only:
    /// a view in that look keeps it, a view in another look keeps showing the look's own. The
    /// checkbox rimmed the standard renderer and the schematic and nothing else; it loads as
    /// the checkboxes that draw the same in every look, as the list after it read it (see
    /// `Outlines::saved`).
    #[test]
    fn settings_of_earlier_versions_load_as_they_were_shown() {
        let load = |text: String| -> OpenDrawApp {
            let storage = SavedState(text);
            eframe::get_value(&storage, eframe::APP_KEY).unwrap_or_else(|| panic!("{}", storage.0))
        };
        for kind in LookKind::ALL {
            for on in [false, true] {
                let app = load(format!(
                    "(background_3d: (10, 20, 30), \
                     view3d: (look: (kind: {kind:?}), outline: {on}), \
                     assembly_view: (look: (kind: {kind:?}), outline: {on}))"
                ));
                let standard = kind == LookKind::Standard;
                let display = app.view3d.display();
                assert_eq!(display.look.kind, kind);
                assert_eq!(
                    display.background,
                    standard.then_some([10, 20, 30]),
                    "{kind:?}"
                );
                assert_eq!(
                    display.outlines,
                    OutlineMode::from_checkbox(on, kind).outlines(),
                    "{kind:?} {on}"
                );
                // Saved again, the earlier keys are gone and the checkboxes stay.
                let mut storage = SavedState(String::new());
                eframe::set_value(&mut storage, eframe::APP_KEY, &app);
                assert!(!storage.0.contains("background_3d"), "{}", storage.0);
                assert!(!storage.0.contains("outline:"), "{}", storage.0);
                let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
                assert_eq!(back.view3d.display(), app.view3d.display());
            }
        }
        // The default dark background is the standard look's own.
        let [r, g, b] = crate::theme::VIEWER_BACKGROUND;
        let app = load(format!("(background_3d: ({r}, {g}, {b}))"));
        assert_eq!(app.view3d.background, None);
        // The same in JSON.
        let app: OpenDrawApp = serde_json::from_str(
            r#"{"background_3d": [1, 2, 3], "view3d": {"outline": true},
                "assembly_view": {"look": {"kind": "Paper"}}}"#,
        )
        .unwrap();
        assert_eq!(app.view3d.background, Some([1, 2, 3]));
        assert_eq!(app.view3d.outlines, Outlines::from_fn(|_| true));
        assert_eq!(
            app.view3d.look.kind,
            LookKind::Standard,
            "the 3D view's look"
        );
    }

    /// Settings saved by the version with the 輪郭線 list (one setting for every look: the
    /// look's own lines, on or off) load as the checkboxes that draw the same in every look:
    /// the look's own as each look's designed value, on and off as on and off. The list wins
    /// over the older checkbox; saved again, only the checkboxes are written.
    #[test]
    fn settings_of_the_outline_list_load_as_they_were_shown() {
        let load = |text: String| -> OpenDrawApp {
            let storage = SavedState(text);
            eframe::get_value(&storage, eframe::APP_KEY).unwrap_or_else(|| panic!("{}", storage.0))
        };
        for kind in LookKind::ALL {
            for (mode, other) in [
                (OutlineMode::LookDefault, OutlineMode::On),
                (OutlineMode::On, OutlineMode::Off),
                (OutlineMode::Off, OutlineMode::LookDefault),
            ] {
                let app = load(format!(
                    "(view3d: (look: (kind: {kind:?}), outline_mode: {mode:?}), \
                     assembly_view: (look: (kind: {kind:?}), outline_mode: {other:?}, \
                     outline: true))"
                ));
                // The 3D view's, which both views now share.
                assert_eq!(
                    app.view3d.outlines,
                    mode.outlines(),
                    "{kind:?} {mode:?} {other:?}"
                );
                // The look shown draws what it drew.
                assert_eq!(app.view3d.outlines.get(kind), mode.draws(kind));
                let mut storage = SavedState(String::new());
                eframe::set_value(&mut storage, eframe::APP_KEY, &app);
                assert!(!storage.0.contains("outline_mode"), "{}", storage.0);
                let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
                assert_eq!(back.view3d.outlines, app.view3d.outlines);
            }
        }
        // The same in JSON.
        let app: OpenDrawApp = serde_json::from_str(
            r#"{"view3d": {"look": {"kind": "Paper"}, "outline_mode": "Off"},
                "assembly_view": {"outline_mode": "LookDefault"}}"#,
        )
        .unwrap();
        assert_eq!(app.view3d.outlines, Outlines::from_fn(|_| false));
    }

    #[test]
    fn scans_and_3d_jobs_count_as_running_work_whatever_the_document_says() {
        let mut app = app_with_one_clean_document();
        assert!(!app.work_is_running());

        app.docs[0].scan = Some(crate::scan::Run::running_for_test());
        assert!(!app.docs[0].is_dirty());
        assert!(app.work_is_running());
        app.docs[0].scan.as_mut().unwrap().cancel();
        app.docs[0].scan.as_mut().unwrap().wait();
        assert!(!app.work_is_running());

        app.docs[0].three_d.state = three_d::JobState::Running(three_d::Task::Optimize);
        assert!(app.work_is_running());
    }

    #[test]
    fn a_soft_core_build_counts_as_running_work_and_its_model_is_undoable() {
        let mut app = app_with_one_clean_document();
        let start = crate::softcore::tests::overlapping_butanes();
        app.docs[0].three_d = three_d::Job::with_model(start.clone(), &Default::default());
        app.docs[0].three_d.force_field = three_d::ForceField::Uff;
        app.start_softcore(softcore::Target::Model);
        assert!(app.work_is_running());
        let ctx = egui::Context::default();
        while app.work_is_running() {
            app.poll_softcore(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let model = app.docs[0].three_d.model().unwrap();
        assert_ne!(model.atoms, start.atoms);
        assert!(model.energy.is_finite());
        assert!(app.docs[0].three_d.edit.can_undo());
        assert_eq!(app.docs.len(), 1);
    }

    /// A push moves the model as it goes, greys out the work that would replace the model,
    /// and stops on Stop with the shape it reached as one undoable step, which undo takes
    /// back. The start needs the viewer's camera: without one it is refused.
    #[test]
    fn a_push_moves_the_model_live_and_is_one_undoable_step() {
        let mut app = app_with_one_clean_document();
        let start = three_d::generate_from_molfile(
            include_str!("../tests/data/drawn/pentane.mol"),
            three_d::ForceField::Uff,
            three_d::Solvation::default(),
        )
        .unwrap();
        app.docs[0].three_d = three_d::Job::with_model(start.clone(), &Default::default());
        app.docs[0].three_d.force_field = three_d::ForceField::Uff;
        app.view = ViewMode::ThreeD;
        app.view3d.push.kind = three_d::push::PushKind::Spin;
        app.run(&egui::Context::default(), Command::StartPush);
        assert!(app.docs[0].push.is_none(), "no camera yet");
        assert_eq!(app.status, t!("three_d.push.no_view"));

        let front = crate::assembly::place::ScreenBasis {
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            toward_viewer: [0.0, 0.0, 1.0],
            angstrom_per_point: 0.05,
        };
        let run = crate::push::Run::start(
            &start,
            three_d::ForceField::Uff,
            three_d::Solvation::default(),
            Vec::new(),
            Vec::new(),
            &[],
            &[],
            &app.view3d.push,
            &front,
            None,
        )
        .unwrap();
        app.docs[0].push = Some(run);
        assert!(!app.menu_state().can_optimize_3d && !app.menu_state().can_generate_3d);
        let ctx = egui::Context::default();
        let began = std::time::Instant::now();
        while app.docs[0].three_d.model().unwrap().atoms == start.atoms
            && began.elapsed() < std::time::Duration::from_secs(10)
        {
            app.poll_push(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_ne!(app.docs[0].three_d.model().unwrap().atoms, start.atoms);
        // A few frames more, still one step.
        for _ in 0..5 {
            std::thread::sleep(std::time::Duration::from_millis(40));
            app.poll_push(&ctx);
        }
        app.run(&ctx, Command::StopPush);
        assert!(app.docs[0].push.is_none());
        assert!(app.menu_state().can_optimize_3d);
        let pushed = app.docs[0].three_d.model().unwrap().clone();
        assert_ne!(pushed.atoms, start.atoms);
        assert_eq!(
            app.docs[0].three_d.edit.undo_label(),
            Some(three_d::push::PushKind::Spin.undo_label())
        );
        app.run(&ctx, Command::Undo);
        assert_eq!(app.docs[0].three_d.model().unwrap().atoms, start.atoms);
        assert!(!app.docs[0].three_d.edit.can_undo());
    }

    #[test]
    fn a_built_assembly_opens_as_a_new_document() {
        let mut app = app_with_one_clean_document();
        let start = crate::softcore::tests::overlapping_butanes();
        let built = crate::assembly::build::Built {
            atoms: start.atoms.clone(),
            bonds: start.bonds.clone(),
            molecule_of_atom: (0..start.atoms.len())
                .map(|i| i / (start.atoms.len() / 2))
                .collect(),
            molecule_start: vec![0, start.atoms.len() / 2, start.atoms.len()],
            component_of_molecule: vec![0, 0],
            ..Default::default()
        };
        let run = softcore::Run::start_assembly(
            &built,
            three_d::ForceField::Uff,
            three_d::Solvation::default(),
        )
        .unwrap();
        app.docs[0].softcore = Some(run);
        let ctx = egui::Context::default();
        while app.work_is_running() {
            app.poll_softcore(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.docs.len(), 2);
        assert_eq!(app.active, 1);
        let model = app.docs[1].three_d.model().expect("a model");
        assert_eq!(model.atoms.len(), start.atoms.len());
        assert!(!app.docs[1].is_dirty());
        assert!(!app.docs[1].editor.molecule.is_blank());
        assert_eq!(app.view, ViewMode::ThreeD);
    }

    #[test]
    fn a_conformer_search_counts_as_running_work() {
        let mut app = app_with_one_clean_document();
        app.docs[0].conformers = Some(crate::conformer::Run::running_for_test());
        assert!(!app.docs[0].is_dirty());
        assert!(app.work_is_running());
        app.docs[0].conformers.as_mut().unwrap().cancel();
        app.docs[0].conformers.as_mut().unwrap().wait();
        assert!(!app.work_is_running());
    }

    #[test]
    fn a_dimer_search_counts_as_running_work() {
        let mut app = app_with_one_clean_document();
        app.docs[0].dimers = Some(crate::dimer::Run::running_for_test());
        assert!(!app.docs[0].is_dirty());
        assert!(app.work_is_running());
        app.docs[0].dimers.as_mut().unwrap().cancel();
        app.docs[0].dimers.as_mut().unwrap().wait();
        assert!(!app.work_is_running());
    }

    /// A download ending must not take a running scan down with it.
    #[test]
    fn a_finished_download_does_not_quit_during_a_scan() {
        let mut app = app_with_one_clean_document();
        app.docs[0].scan = Some(crate::scan::Run::running_for_test());
        app.update = UpdateFlow::downloaded(update::install::Prepared::for_test());

        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            app.update_update(&ui.ctx().clone());
        });
        output.textures_delta.clear();
        assert_eq!(app.update.view(), update::flow::View::Ready);
        assert!(!app.quit_confirmed);
        app.docs[0].scan.as_mut().unwrap().cancel();
        app.docs[0].scan.as_mut().unwrap().wait();
    }

    #[test]
    fn a_finished_download_quits_when_nothing_is_running() {
        let mut app = app_with_one_clean_document();
        app.update = UpdateFlow::downloaded(update::install::Prepared::for_test());
        app.update_update(&egui::Context::default());
        assert!(app.quit_confirmed);
        assert!(app.update.is_quitting());
    }

    fn app_with_one_clean_document() -> OpenDrawApp {
        let mut app = OpenDrawApp::default();
        let config = Config::default();
        app.docs = vec![Document::new(&config, 1)];
        app
    }

    /// The shortcuts and drawing style saved in the user's directory win; without them, the
    /// defaults (or a file in the folder the app was started from).
    #[test]
    fn the_shortcuts_come_from_the_user_directory_when_it_has_them() {
        let dir = std::env::temp_dir().join(format!("odc-app-config-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let default_width = Config::default().style.bond_width;

        // An empty user directory: the defaults (the tests start in the repository, which has
        // no `chembuilder_config.json`).
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load_config(Some(&dir)).style.bond_width, default_width);
        assert_eq!(load_config(None).style.bond_width, default_width);

        let mut saved = Config::default();
        saved.style.bond_width = default_width * 2.0;
        saved.save_to(&dir).unwrap();
        assert_eq!(
            load_config(Some(&dir)).style.bond_width,
            default_width * 2.0
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The update check is on unless the user turned it off, including for the state files of
    /// versions from before there was one.
    #[test]
    fn the_update_check_setting_defaults_on_and_round_trips() {
        let older = SavedState("(show_properties: false)".to_owned());
        let app: OpenDrawApp = eframe::get_value(&older, eframe::APP_KEY).unwrap();
        assert!(app.check_updates);

        for check_updates in [false, true] {
            let mut storage = SavedState(String::new());
            let app = OpenDrawApp {
                check_updates,
                ..Default::default()
            };
            eframe::set_value(&mut storage, eframe::APP_KEY, &app);
            let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
            assert_eq!(back.check_updates, check_updates);
        }
    }

    /// Nothing is sent to NCI unless the user said yes, in the panel or in the 構造 menu.
    #[test]
    fn the_online_lookup_is_undecided_until_the_user_says_so() {
        let older = SavedState("(show_properties: false)".to_owned());
        let mut app: OpenDrawApp = eframe::get_value(&older, eframe::APP_KEY).unwrap();
        assert_eq!(app.online_lookup, None);
        for expected in [true, false] {
            app.run(&egui::Context::default(), Command::ToggleOnlineLookup);
            let mut storage = SavedState(String::new());
            eframe::set_value(&mut storage, eframe::APP_KEY, &app);
            app = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
            assert_eq!(app.online_lookup, Some(expected));
        }
    }

    /// Curly arrows are suggested unless the user turned that off in the 反応 menu.
    #[test]
    fn the_mechanism_setting_defaults_on_and_round_trips() {
        let older = SavedState("(show_properties: false)".to_owned());
        let mut app: OpenDrawApp = eframe::get_value(&older, eframe::APP_KEY).unwrap();
        assert!(app.suggest_mechanism);
        for expected in [false, true] {
            app.run(&egui::Context::default(), Command::ToggleMechanism);
            let mut storage = SavedState(String::new());
            eframe::set_value(&mut storage, eframe::APP_KEY, &app);
            app = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
            assert_eq!(app.suggest_mechanism, expected);
        }
    }

    /// The most level bond is put straight unless the user chose otherwise in the 構造 menu; what a
    /// later version may add reads as that.
    #[test]
    fn the_straighten_setting_round_trips() {
        use chembuider_rs::molecule::Straighten;
        for saved in ["(show_properties: false)", "(straighten: Slanted)"] {
            let saved = SavedState(saved.to_owned());
            let app: OpenDrawApp = eframe::get_value(&saved, eframe::APP_KEY).unwrap();
            assert_eq!(app.straighten, Straighten::Level);
        }
        let mut app = OpenDrawApp::default();
        for way in [Straighten::Upright, Straighten::Off, Straighten::Level] {
            app.run(&egui::Context::default(), Command::Straighten(way));
            let mut storage = SavedState(String::new());
            eframe::set_value(&mut storage, eframe::APP_KEY, &app);
            app = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
            assert_eq!(app.straighten, way);
        }
    }

    /// The gap between an arrow and what is placed on it is remembered; settings saved before there was one
    /// have the usual.
    #[test]
    fn the_arrow_gap_round_trips() {
        use chembuider_rs::molecule::on_arrow::DEFAULT_ARROW_GAP;
        let saved = SavedState("(show_properties: false)".to_owned());
        let mut app: OpenDrawApp = eframe::get_value(&saved, eframe::APP_KEY).unwrap();
        assert_eq!(app.arrow_gap, DEFAULT_ARROW_GAP);
        app.run(&egui::Context::default(), Command::ArrowGap(8.5));
        let mut storage = SavedState(String::new());
        eframe::set_value(&mut storage, eframe::APP_KEY, &app);
        app = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(app.arrow_gap, 8.5);
    }

    /// A file holding one carbon atom, in a fresh directory.
    fn one_atom_file(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("odc-app-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let mut mol = chembuider_rs::Molecule::default();
        mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        io::save(&path, Format::from_path(&path).unwrap(), &mol, None).unwrap();
        (dir, path)
    }

    fn app_with_one_untitled() -> OpenDrawApp {
        let mut app = OpenDrawApp::default();
        app.new_document();
        app
    }

    #[test]
    fn opening_a_file_replaces_an_untouched_untitled_document() {
        let (dir, path) = one_atom_file("a.cdx");
        let mut app = app_with_one_untitled();
        app.open_path(&path);
        assert_eq!(app.docs.len(), 1);
        assert_eq!(app.docs[0].title(), "a.cdx");
        assert_eq!(app.recent, vec![path]);
        std::fs::remove_dir_all(dir).ok();
    }

    /// The installer's file association starts the app with `"%1"`, and `main` hands each
    /// argument on as a `PathBuf`, unchanged: a package at a path with spaces and characters
    /// outside ASCII opens as given.
    #[test]
    fn a_package_opens_from_a_path_with_spaces_and_non_ascii_characters() {
        let dir = std::env::temp_dir().join(format!("odc app test {} 化学 ü", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ベンゼン 1.odchem");
        let mut app = app_with_one_untitled();
        let mol = &mut app.docs[0].editor.molecule;
        mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        app.docs[0].save_as(&path, Format::Package).unwrap();

        let mut reopened = app_with_one_untitled();
        reopened.open_path(&path);
        assert_eq!(reopened.docs.len(), 1, "{}", reopened.status);
        assert_eq!(reopened.docs[0].title(), "ベンゼン 1.odchem");
        assert_eq!(reopened.docs[0].editor.molecule.atoms.len(), 1);
        assert_eq!(reopened.recent, vec![path]);
        std::fs::remove_dir_all(dir).ok();
    }

    /// A file saved here and changed in another program since opens as a standard file, and
    /// the status bar says the extra data saved with it was not used; opened unchanged, it says
    /// nothing of it.
    #[test]
    fn opening_a_file_changed_elsewhere_says_its_extra_data_was_not_used() {
        use chembuider_rs::molecule::cdx::{
            cdxml_document, cdxml_of_document, document_tag, set_document_tag,
        };
        const TAG: &str = "ODC/Molecule";
        let (dir, path) = one_atom_file("saved.cdxml");
        let mut app = app_with_one_untitled();
        app.open_path(&path);
        assert_eq!(app.status, "Opened saved.cdxml");
        // As another program leaves it once the drawing is edited: the tag no longer describes
        // the drawing.
        let mut doc = cdxml_document(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let tag = document_tag(&doc, TAG).unwrap();
        let mut stale: serde_json::Value = serde_json::from_str(&tag).unwrap();
        stale["fingerprint"] = "0".into();
        stale["outline"]["atoms"] = serde_json::json!([]);
        set_document_tag(&mut doc, TAG, &stale.to_string());
        let edited = dir.join("edited.cdxml");
        std::fs::write(&edited, cdxml_of_document(&doc)).unwrap();
        app.open_path(&edited);
        assert_eq!(app.docs.len(), 2);
        assert_eq!(
            app.status,
            format!("Opened edited.cdxml{}", t!("io.summary.extended_changed"))
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn opening_an_open_file_switches_to_its_tab() {
        let (dir, path) = one_atom_file("b.cdxml");
        let mut app = app_with_one_untitled();
        app.open_path(&path);
        app.new_document();
        assert_eq!(app.active, 1);
        app.open_path(&path);
        assert_eq!(app.docs.len(), 2);
        assert_eq!(app.active, 0);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_unreadable_file_leaves_the_documents_alone() {
        let mut app = app_with_one_untitled();
        app.open_path(Path::new("does/not/exist.cdx"));
        app.open_path(Path::new("picture.png"));
        assert_eq!(app.docs.len(), 1);
        assert!(app.recent.is_empty());
        assert!(app.status.contains("picture.png"));
    }

    #[test]
    fn opening_a_3d_file_shows_its_model_and_saves_elsewhere() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/ethanol.xyz");
        let mut app = app_with_one_untitled();
        app.view = ViewMode::TwoD;
        app.open_path(&path);
        assert_eq!(
            app.docs.len(),
            1,
            "replaces the untouched untitled document"
        );
        let doc = &app.docs[0];
        assert_eq!(doc.title(), "ethanol.xyz");
        assert!(doc.three_d.model().is_some(), "{}", app.status);
        assert_eq!(doc.editor.molecule.atoms.len(), 3);
        assert_eq!(app.view, ViewMode::ThreeD, "the 3D view is shown");
        assert_eq!(app.recent, vec![path.clone()]);
        assert!(app.status.contains("Save as…"), "{}", app.status);
        // Opening it again switches to it rather than reading it twice.
        app.new_document();
        app.open_path(&path);
        assert_eq!((app.docs.len(), app.active), (2, 0));
    }

    #[test]
    fn recent_files_are_newest_first_and_capped() {
        let mut app = OpenDrawApp::default();
        for i in 0..MAX_RECENT + 3 {
            app.remember(Path::new(&format!("{i}.cdx")));
        }
        app.remember(Path::new("5.cdx"));
        assert_eq!(app.recent.len(), MAX_RECENT);
        assert_eq!(app.recent[0], PathBuf::from("5.cdx"));
        assert_eq!(
            app.recent
                .iter()
                .filter(|p| p.as_path() == Path::new("5.cdx"))
                .count(),
            1
        );
    }

    #[test]
    fn closing_asks_only_when_there_are_unsaved_changes() {
        let mut app = app_with_one_untitled();
        app.new_document();
        app.docs[1]
            .editor
            .molecule
            .add_atom("C".to_owned(), [0.0, 0.0], 0);

        app.close_tab(1);
        assert_eq!(app.pending_close, Some(PendingClose::Tab(1)));
        assert_eq!(app.docs.len(), 2);

        app.pending_close = None;
        app.close_tab(0);
        assert_eq!(app.docs.len(), 1);
        assert_eq!(app.active, 0);
        assert!(app.docs[0].is_dirty());
    }

    /// A ChemDraw document whose file is up to date but whose 3D model is not in it: closing
    /// the tab or quitting asks, and the window title marks it unsaved.
    #[test]
    fn closing_asks_about_3d_work_a_chemdraw_file_cannot_hold() {
        let ctx = egui::Context::default();
        let dir = std::env::temp_dir().join(format!("odc-close-3d-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        app.docs[0]
            .save_as(&dir.join("drawn.cdx"), Format::Cdx)
            .unwrap();
        app.close_tab(0);
        assert_eq!(app.docs.len(), 0, "a saved drawing closes at once");

        app.new_document();
        draw_two_molecules(&mut app);
        app.docs[0]
            .save_as(&dir.join("drawn.cdx"), Format::Cdx)
            .unwrap();
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        assert!(!app.docs[0].is_dirty());
        app.close_tab(0);
        assert_eq!(app.pending_close, Some(PendingClose::Tab(0)));
        assert_eq!(app.docs.len(), 1);
        app.pending_close = None;
        app.request_quit(&ctx);
        assert_eq!(app.pending_close, Some(PendingClose::Quit));
        assert!(!app.quit_confirmed);
        app.update_window_title(&ctx);
        assert!(app.window_title.contains('●'), "{}", app.window_title);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn removing_a_tab_keeps_the_active_document() {
        let mut app = app_with_one_untitled();
        app.new_document();
        app.new_document();
        app.active = 2;
        app.remove_tab(0);
        assert_eq!(app.docs[app.active].title(), "Untitled 3");
        app.remove_tab(1);
        assert_eq!(app.active, 0);
        app.remove_tab(0);
        assert!(app.docs.is_empty());
        assert_eq!(app.active, 0);
    }

    #[test]
    fn reloading_fragments_reaches_every_open_editor() {
        let dir = std::env::temp_dir().join(format!("odc-app-frag-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut app = app_with_one_untitled();
        app.fragment_store = FragmentStore::at(&dir);
        app.new_document();

        let editor = &mut app.docs[0].editor;
        let a = editor.molecule.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let b = editor.molecule.add_atom("N".to_owned(), [1.5, 0.0], 0);
        editor
            .molecule
            .add_bond(a, b, chembuider_rs::BondOrder::Triple);
        editor.selected_atoms.extend([a, b]);
        let def = fragments::selection_fragment(editor, "MyCN").unwrap();
        app.fragment_store.save(&def).unwrap();
        app.reload_fragments();

        assert!(app.config.resolve_fragment("MyCN").is_some());
        for doc in &app.docs {
            assert!(doc.editor.config.resolve_fragment("MyCN").is_some());
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Guards the persistence contract: state must survive a serialize round-trip, which is
    /// what eframe does between launches.
    #[test]
    fn state_survives_a_serde_round_trip() {
        let mut app = OpenDrawApp::default();
        app.remember(Path::new("x.cdxml"));
        app.show_properties = false;
        app.view3d.background = Some([0xFA, 0xF0, 0xE6]);
        app.view3d.outlines.set(LookKind::Paper, true);
        app.assembly_view.color = ui::assembly::ColorMode::Component;
        app.new_document();

        let json = serde_json::to_string(&app).expect("serialize");
        let restored: OpenDrawApp = serde_json::from_str(&json).expect("deserialize");

        assert_eq!(restored.recent, vec![PathBuf::from("x.cdxml")]);
        assert!(!restored.show_properties);
        assert_eq!(restored.view3d.background, Some([0xFA, 0xF0, 0xE6]));
        assert!(restored.view3d.outlines.get(LookKind::Paper));
        assert_eq!(
            restored.assembly_view.color,
            ui::assembly::ColorMode::Component
        );
        assert!(restored.docs.is_empty(), "documents are not persisted");
    }

    /// The first frame is laid out for the window, not for egui's placeholder of 10000 points:
    /// a 3D view that wide is more than the GPU can draw.
    #[test]
    fn the_first_frame_is_laid_out_for_the_window() {
        let ctx = egui::Context::default();
        start_ui_zoom(&ctx, DEFAULT_UI_ZOOM);
        // As egui-winit gives the window's size: in points at the zoom in effect.
        let window = egui::vec2(1280.0, 820.0) / ctx.zoom_factor();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, window)),
            ..Default::default()
        };
        let mut seen = None;
        let mut output = ctx.run_ui(raw, |ui| {
            seen = Some((ui.ctx().viewport_rect().size(), ui.ctx().pixels_per_point()));
        });
        output.textures_delta.clear();
        let (size, ppp) = seen.unwrap();
        assert!((size - window).length() < 0.1, "{size:?}");
        assert_eq!(ppp, DEFAULT_UI_ZOOM);
    }

    /// The UI scale is relative to the OS's: remembered, defaulted for older state files and
    /// kept usable whatever a state file says.
    #[test]
    fn the_ui_zoom_is_remembered_and_kept_sane() {
        let app = OpenDrawApp {
            ui_zoom: 1.5,
            ..Default::default()
        };
        let json = serde_json::to_string(&app).expect("serialize");
        let restored: OpenDrawApp = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(restored.ui_zoom, 1.5);

        let old: OpenDrawApp = serde_json::from_str("{}").expect("deserialize");
        assert_eq!(old.ui_zoom, DEFAULT_UI_ZOOM);

        assert_eq!(sanitized_ui_zoom(0.0), 0.5);
        assert_eq!(sanitized_ui_zoom(100.0), 4.0);
        assert_eq!(sanitized_ui_zoom(f32::NAN), DEFAULT_UI_ZOOM);
        assert_eq!(sanitized_ui_zoom(1.25), 1.25);
    }

    /// The solvent chosen in the 3D panel is the one the next generation runs in, and the
    /// model says so.
    #[test]
    fn the_solvent_chosen_is_the_one_generated_in() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let mol = &mut app.docs[0].editor.molecule;
        let c = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let o = mol.add_atom("O".to_owned(), [1.5, 0.0], 0);
        mol.add_bond(c, o, chembuider_rs::BondOrder::Single);
        let water = three_d::Solvation {
            solvent: three_d::Solvent::Water,
            distance_dependent: true,
        };
        app.run(&ctx, Command::SetSolvation(water));
        assert_eq!(app.docs[0].three_d.solvation, water);
        app.run(&ctx, Command::Generate3d);
        while app.docs[0].three_d.is_running() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.poll_3d(&ctx);
        }
        let model = app.docs[0].three_d.model().expect(&app.status);
        assert_eq!(model.force_field, three_d::ForceField::Mmff94);
        assert_eq!(model.solvation, water);
    }

    /// 配座を保ったまま2Dへ from the 3D menu: offered once the model is generated (and after an
    /// optimisation), it adds the conformation to the drawing as a new structure beside the
    /// original (one undo step), shows the drawing with the new structure selected, and says
    /// so; the original is untouched and the model stays current. Not offered once the
    /// original changes.
    #[test]
    fn the_conformation_goes_back_into_the_drawing() {
        let _lang = crate::i18n::ScopedLanguage::new(Lang::En);
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let mol = &mut app.docs[0].editor.molecule;
        let ids: Vec<u32> = (0..4)
            .map(|k| mol.add_atom("C".to_owned(), [k as f32 * 1.3, (k % 2) as f32 * 0.75], 0))
            .collect();
        for w in ids.windows(2) {
            mol.add_bond(w[0], w[1], chembuider_rs::BondOrder::Single);
        }
        let drawn = app.docs[0].editor.molecule.clone();
        assert!(!app.menu_state().can_conformation_to_2d(), "no model yet");
        app.run(&ctx, Command::Generate3d);
        while app.docs[0].three_d.is_running() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.poll_3d(&ctx);
        }
        assert!(app.menu_state().can_conformation_to_2d(), "{}", app.status);
        let undo = app.docs[0].editor.undo_stack.len();
        app.run(&ctx, Command::ConformationTo2d);
        assert_eq!(app.view, ViewMode::TwoD);
        assert!(
            app.status.starts_with("The 3D conformation (4 atoms)"),
            "{}",
            app.status
        );
        let doc = &app.docs[0];
        assert_eq!(doc.editor.undo_stack.len(), undo + 1);
        for atom in &drawn.atoms {
            assert_eq!(doc.editor.molecule.atom_by_id(atom.id), Some(atom));
        }
        let new: Vec<u32> = doc
            .editor
            .molecule
            .atoms
            .iter()
            .filter(|a| drawn.atom_by_id(a.id).is_none())
            .inspect(|a| assert!(a.z.is_some() && a.element == "C"))
            .map(|a| a.id)
            .collect();
        assert_eq!(new.len(), 4);
        assert_eq!(doc.editor.molecule.bonds.len(), 2 * drawn.bonds.len());
        assert_eq!(doc.editor.selected_atoms, new.iter().copied().collect());
        assert!(!doc.three_d.is_stale(&doc.editor.molecule));
        assert!(app.menu_state().can_conformation_to_2d());

        let n = app.docs[0]
            .editor
            .molecule
            .add_atom("N".to_owned(), [9.0, 9.0], 0);
        app.docs[0]
            .editor
            .molecule
            .add_bond(ids[3], n, chembuider_rs::BondOrder::Single);
        assert!(
            !app.menu_state().can_conformation_to_2d(),
            "the drawing changed"
        );
        app.run(&ctx, Command::ConformationTo2d);
        assert!(app.status.contains("has changed"), "{}", app.status);
    }

    /// The 3D menu's generate → (poll) → optimise path, and the panel drawing the result.
    #[test]
    fn the_3d_menu_generates_and_optimises_in_the_background() {
        // The 3D job's messages, checked in Japanese.
        let _lang = crate::i18n::ScopedLanguage::new(Lang::Ja);
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let mol = &mut app.docs[0].editor.molecule;
        let c = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let o = mol.add_atom("O".to_owned(), [1.5, 0.0], 0);
        mol.add_bond(c, o, chembuider_rs::BondOrder::Single);
        assert!(app.menu_state().can_generate_3d);
        assert!(!app.menu_state().can_export_3d);

        let finish = |app: &mut OpenDrawApp| {
            while app.docs[0].three_d.is_running() {
                std::thread::sleep(std::time::Duration::from_millis(20));
                app.poll_3d(&ctx);
            }
        };
        app.run(&ctx, Command::SetForceField(three_d::ForceField::Uff));
        app.run(&ctx, Command::Generate3d);
        finish(&mut app);
        let model = app.docs[0].three_d.model().expect(&app.status);
        assert_eq!(model.force_field, three_d::ForceField::Uff);
        assert!(app.status.contains("生成しました"), "{}", app.status);
        assert!(app.menu_state().can_optimize_3d && app.menu_state().can_export_3d);

        app.run(&ctx, Command::Optimize3d);
        finish(&mut app);
        assert!(app.docs[0].three_d.model().is_some(), "{}", app.status);
        assert!(app.status.contains("最適化しました"), "{}", app.status);

        // One headless frame of the viewer and the panel with the model in it.
        let mut commands = Vec::new();
        let mut view = ui::view3d::View3d::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let searches = &mut ui::Searches::default();
            ui::view3d::edit_panel(ui, app.docs.first_mut(), &mut view, searches, &mut commands);
            ui::view3d::viewer_area(
                ui,
                "test",
                app.docs.first_mut(),
                &mut view,
                None,
                &mut commands,
            );
        });
        output.textures_delta.clear();
        assert!(commands.is_empty());
    }

    /// The 2D＋3D split view is gone: a saved state in it opens in 2D, the rest as saved.
    #[test]
    fn a_saved_split_view_opens_in_2d() {
        for (saved, expected) in [
            ("Split", ViewMode::TwoD),
            ("TwoD", ViewMode::TwoD),
            ("ThreeD", ViewMode::ThreeD),
            ("SomethingNewer", ViewMode::TwoD),
        ] {
            let storage = SavedState(format!(
                "(show_properties: false, view: {saved}, view3d: (numbers: true))"
            ));
            let app: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY)
                .unwrap_or_else(|| panic!("{saved}: the saved state did not load"));
            assert_eq!(app.view, expected, "{saved}");
            assert!(!app.show_properties && app.view3d.numbers, "{saved}");
        }
    }

    /// Two molecules drawn: ethanol (C–C–O) and, apart from it, methylamine (C–N). Returns
    /// the ids [c1, c2, o, c3, n].
    fn draw_two_molecules(app: &mut OpenDrawApp) -> [u32; 5] {
        use chembuider_rs::BondOrder;
        let mol = &mut app.docs[app.active].editor.molecule;
        let c1 = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let c2 = mol.add_atom("C".to_owned(), [1.3, 0.0], 0);
        let o = mol.add_atom("O".to_owned(), [2.0, 1.0], 0);
        mol.add_bond(c1, c2, BondOrder::Single);
        mol.add_bond(c2, o, BondOrder::Single);
        let c3 = mol.add_atom("C".to_owned(), [10.0, 0.0], 0);
        let n = mol.add_atom("N".to_owned(), [11.3, 0.0], 0);
        mol.add_bond(c3, n, BondOrder::Single);
        [c1, c2, o, c3, n]
    }

    /// Phenol and a text beside it, with methylamine apart from them when `apart`, and its model
    /// generated: of the phenol only (3D化 on it) when `part`, else of the whole drawing.
    /// Returns the phenol's ring, its oxygen and the text.
    fn phenol_in_3d(ctx: &egui::Context, part: bool) -> (OpenDrawApp, Vec<u32>, u32, u32) {
        let mut app = app_with_one_untitled();
        let (ring, o, text) = crate::ui::appearance::tests::phenol(&mut app.docs[0].editor);
        if part {
            let mol = &mut app.docs[0].editor.molecule;
            let c = mol.add_atom("C".to_owned(), [10.0, 0.0], 0);
            let n = mol.add_atom("N".to_owned(), [11.3, 0.0], 0);
            mol.add_bond(c, n, chembuider_rs::BondOrder::Single);
            let scope = three_d::part::target(&app.docs[0].editor.molecule, [], Some(ring[0]))
                .expect("something is drawn");
            assert!(scope.is_some(), "a part of the drawing");
            app.run(ctx, Command::Make3d(scope));
        } else {
            app.run(ctx, Command::Generate3d);
        }
        while app.docs[0].three_d.is_running() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.poll_3d(ctx);
        }
        assert!(app.menu_state().can_conformation_to_2d(), "{}", app.status);
        (app, ring, o, text)
    }

    /// Restyling the drawing — line colour and width (also live, from a 書式 popover), text
    /// colour, a shadow, ring shading, bold and italic on a text — changes how it looks, not what its model is of: the model stays
    /// current, 配座を保ったまま2Dへ stays offered, and the structure it adds keeps every
    /// style. For a model of the whole drawing and of one molecule of it alike.
    #[test]
    fn restyling_the_drawing_keeps_its_3d_model_current() {
        use chembuider_rs::widget::text_format::FormatChange;
        let ctx = egui::Context::default();
        for part in [false, true] {
            let (mut app, ring, o, text) = phenol_in_3d(&ctx, part);
            // A drag in the 書式 popovers: its changes reach the drawing as they are made.
            let drag = ui::live::Gesture::of_field(egui::Id::unique("restyle"), 0.0);
            let live = |command| Command::Live(drag, Box::new(command));
            let restyles = [
                live(Command::LineWidth(Some(1.2))),
                live(Command::LineWidth(Some(1.6))),
                Command::LineColor(Some([200, 0, 0, 255])),
                Command::LineWidth(Some(2.0)),
                Command::TextColor(Some([0, 0, 200, 255])),
                Command::Shadow(Some(chembuider_rs::Shadow::default())),
                Command::FillRing([255, 230, 0, 255]),
                Command::ClearRingFill,
                Command::FillRing([0, 200, 255, 255]),
                Command::TextFormat(FormatChange::Bold(true)),
                Command::TextFormat(FormatChange::Italic(true)),
            ];
            for command in restyles {
                app.view = ViewMode::TwoD;
                let editor = &mut app.docs[0].editor;
                editor.selected_atoms = ring.iter().copied().chain([o]).collect();
                editor.selected_objects = [text].into();
                let before = editor.molecule.clone();
                let name = format!("{command:?} (part: {part})");
                app.run(&ctx, command);
                let doc = &app.docs[0];
                assert_ne!(doc.editor.molecule, before, "{name} changed nothing");
                assert!(!doc.three_d.is_stale(&doc.editor.molecule), "{name}");
                app.view = ViewMode::ThreeD;
                assert!(app.menu_state().can_conformation_to_2d(), "{name}");
            }

            let styled = app.docs[0].editor.molecule.clone();
            app.run(&ctx, Command::ConformationTo2d);
            assert_eq!(app.view, ViewMode::TwoD, "{}", app.status);
            let mol = &app.docs[0].editor.molecule;
            // The drawing as styled is left as it was, and the conformation is added beside it.
            for atom in &styled.atoms {
                assert_eq!(mol.atom_by_id(atom.id), Some(atom), "part: {part}");
            }
            for bond in &styled.bonds {
                assert!(mol.bonds.contains(bond), "part: {part}");
            }
            let added: Vec<_> = (mol.atoms.iter())
                .filter(|a| styled.atom_by_id(a.id).is_none())
                .collect();
            assert!(!added.is_empty(), "part: {part}");
            assert!(added.iter().all(|a| a.z.is_some()), "part: {part}");
            // The added structure keeps every style.
            assert!(
                (mol.bonds.iter())
                    .filter(|b| !styled.bonds.iter().any(|s| s.id == b.id))
                    .any(|b| b.color == Some([200, 0, 0, 255]) && b.width == Some(2.0)),
                "part: {part}"
            );
            let oxygen = added.iter().find(|a| a.element == "O").unwrap();
            assert_eq!(oxygen.color, Some([0, 0, 200, 255]));
            assert!(oxygen.shadow.is_some());
            assert_eq!(mol.ring_fills.len(), 2);
            assert!(!app.docs[0].three_d.is_stale(mol));
        }
    }

    /// Any change to what the model is built from makes it stale: an atom moved, an element,
    /// a charge, a bond's order or stereo changed, a bond added, an atom deleted. Undoing the
    /// change makes it current again.
    #[test]
    fn editing_the_structure_makes_its_3d_model_stale() {
        use chembuider_rs::{BondOrder, BondStereo};
        type Edit = fn(&mut chembuider_rs::Molecule, &[u32], u32);
        let edits: [(&str, Edit); 8] = [
            ("move an atom", |m, ring, _| {
                m.atom_by_id_mut(ring[2]).unwrap().pos[0] += 0.3
            }),
            ("change an element", |m, ring, _| {
                m.atom_by_id_mut(ring[3]).unwrap().element = "N".to_owned()
            }),
            ("charge an atom", |m, _, o| {
                m.atom_by_id_mut(o).unwrap().charge = -1
            }),
            ("change a bond's order", |m, ring, _| {
                let b = m.bonds.iter_mut().find(|b| b.begin == ring[0]).unwrap();
                b.order = BondOrder::Single;
            }),
            ("wedge a bond", |m, _, o| {
                let b = m.bonds.iter_mut().find(|b| b.end == o).unwrap();
                b.stereo = BondStereo::WedgeUp;
            }),
            ("add a bond", |m, ring, _| {
                m.add_bond(ring[1], ring[4], BondOrder::Single);
            }),
            ("add an atom", |m, _, o| {
                let n = m.add_atom("N".to_owned(), [4.5, 0.0], 0);
                m.add_bond(o, n, BondOrder::Single);
            }),
            ("delete an atom", |m, _, o| {
                m.remove_atom(o);
            }),
        ];
        let ctx = egui::Context::default();
        for part in [false, true] {
            let (mut app, ring, o, _) = phenol_in_3d(&ctx, part);
            let drawn = app.docs[0].editor.molecule.clone();
            for (name, edit) in edits {
                let mut edited = drawn.clone();
                edit(&mut edited, &ring, o);
                app.docs[0].editor.molecule = edited;
                let doc = &app.docs[0];
                assert!(
                    doc.three_d.is_stale(&doc.editor.molecule),
                    "{name} (part: {part})"
                );
                assert!(!app.menu_state().can_conformation_to_2d(), "{name}");
                app.docs[0].editor.molecule = drawn.clone();
                assert!(app.menu_state().can_conformation_to_2d(), "{name} undone");
            }
        }
    }

    /// 3D化 on one molecule of the drawing: the view switches to 3D, and the model is of that
    /// molecule only. Editing the other molecule leaves the model current; editing its own makes
    /// it stale.
    #[test]
    fn make_3d_shows_the_molecule_clicked_on_in_the_3d_view() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let [_, _, o, c3, n] = draw_two_molecules(&mut app);
        assert_eq!(app.view, ViewMode::TwoD);
        let editor = &app.docs[0].editor;
        let scope =
            three_d::part::target(&editor.molecule, [], Some(c3)).expect("something is drawn");
        app.run(&ctx, Command::Make3d(scope));
        assert_eq!(app.view, ViewMode::ThreeD);

        assert!(app.docs[0].three_d.is_running());
        while app.docs[0].three_d.is_running() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.poll_3d(&ctx);
        }
        let model = app.docs[0].three_d.model().expect(&app.status);
        // Methylamine, CH3NH2: the ethanol is not part of it.
        assert_eq!(model.atoms.len(), 7, "{}", model.formula);
        assert!(!app.docs[0].three_d.is_stale(&app.docs[0].editor.molecule));
        let mol = &mut app.docs[0].editor.molecule;
        let cl = mol.add_atom("Cl".to_owned(), [3.0, 1.0], 0);
        mol.add_bond(o, cl, chembuider_rs::BondOrder::Single);
        assert!(
            !app.docs[0].three_d.is_stale(&app.docs[0].editor.molecule),
            "the other molecule was edited"
        );
        let mol = &mut app.docs[0].editor.molecule;
        mol.atom_by_id_mut(n).unwrap().element = "O".to_owned();
        assert!(app.docs[0].three_d.is_stale(&app.docs[0].editor.molecule));

        // A headless frame of the 3D view's two parts: 3D 編集 for the right panel and the
        // viewer (no renderer here, so it shows the summary).
        let mut commands = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let (docs, view, searches) = (&mut app.docs, &mut app.view3d, &mut app.searches);
            ui::view3d::edit_panel(ui, docs.first_mut(), view, searches, &mut commands);
            ui::view3d::viewer_area(
                ui,
                "test",
                app.docs.first_mut(),
                &mut app.view3d,
                None,
                &mut commands,
            );
        });
        output.textures_delta.clear();
        assert!(commands.is_empty());
    }

    /// A hand-built water model, so the assembly tests need no 3D generation.
    fn water_model() -> three_d::Model3d {
        use three_d::{Atom3d, Bond3d};
        let atom = |element: &str, pos| Atom3d {
            element: element.to_owned(),
            pos,
        };
        three_d::Model3d {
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
                },
                Bond3d {
                    begin: 0,
                    end: 2,
                    order: 1,
                },
            ],
            force_field: three_d::ForceField::Uff,
            solvation: crate::three_d::Solvation::default(),
            energy: 0.0,
            energy_unit: String::new(),
            formula: "H2O".to_owned(),
            molfile: [
                "water",
                "  test",
                "",
                "  3  2  0  0  0  0  0  0  0  0999 V2000",
                "    0.0000    0.0000    0.0000 O   0  0  0  0  0  0  0  0  0  0  0  0",
                "    0.9600    0.0000    0.0000 H   0  0  0  0  0  0  0  0  0  0  0  0",
                "   -0.2400    0.9300    0.0000 H   0  0  0  0  0  0  0  0  0  0  0  0",
                "  1  2  1  0",
                "  1  3  1  0",
                "M  END",
                "",
            ]
            .join("\n"),
        }
    }

    /// 分子集合体を作成: without a 3D model it says how to make one; with one it becomes the
    /// first monomer (once), the assembly view is shown, and the edit menu's undo acts on the
    /// assembly there. The panel and viewer draw headless.
    #[test]
    fn create_assembly_starts_from_the_3d_model_in_the_assembly_view() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        app.run(&ctx, Command::SetView(ViewMode::Assembly));
        assert_eq!(app.view, ViewMode::Assembly);
        app.run(&ctx, Command::SetView(ViewMode::TwoD));

        app.run(&ctx, Command::CreateAssembly);
        assert_eq!(app.view, ViewMode::Assembly);
        assert!(app.status.contains("Generate 3D from 2D"), "{}", app.status);
        assert!(app.docs[0].assembly.is_empty());

        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        app.view = ViewMode::ThreeD;
        assert!(app.menu_state().can_create_assembly);
        app.run(&ctx, Command::CreateAssembly);
        assert_eq!(app.view, ViewMode::Assembly);
        let design = &app.docs[0].assembly.design;
        assert_eq!(design.components.len(), 1);
        assert_eq!(design.components[0].name, "H2O");
        assert_eq!(design.components[0].atoms.len(), 3);
        app.run(&ctx, Command::CreateAssembly);
        assert_eq!(
            app.docs[0].assembly.design.components.len(),
            1,
            "added once"
        );

        // Undo from the menu undoes the assembly, not the drawing.
        assert!(app.menu_state().can_undo);
        app.run(&ctx, Command::Undo);
        assert!(app.docs[0].assembly.is_empty());
        app.run(&ctx, Command::Redo);
        assert_eq!(app.docs[0].assembly.design.components.len(), 1);

        app.docs[0]
            .assembly
            .edit(|d| d.steps.push(assembly::Step::new_ring()));
        let mut commands = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui::assembly::panel(
                ui,
                app.docs.first_mut(),
                &mut app.assembly_view,
                &mut ui::viewport3d::Display3d::default(),
                &mut app.searches.scan,
                &mut commands,
            );
            ui::assembly::viewer_area(
                ui,
                "test",
                app.docs.first_mut(),
                &mut app.assembly_view,
                &ui::viewport3d::Display3d::default(),
                None,
            );
        });
        output.textures_delta.clear();
        assert!(commands.is_empty());
        assert_eq!(app.docs[0].assembly.built().unwrap().atoms.len(), 18);
    }

    /// A saved `.odasm` opens into the active document's assembly, as one undo step.
    #[test]
    fn an_assembly_file_opens_into_the_active_document() {
        let ctx = egui::Context::default();
        let dir = std::env::temp_dir().join(format!("odc-app-asm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rosette.odasm");
        let design = assembly::Design {
            components: vec![assembly::Component::from_model("water", &water_model())],
            steps: vec![assembly::Step::new_ring(), assembly::Step::new_stack()],
            ..Default::default()
        };
        assembly::file::save(&path, &design).unwrap();

        let mut app = app_with_one_untitled();
        app.open_assembly_path(&path);
        assert_eq!(app.view, ViewMode::Assembly);
        assert_eq!(app.docs[0].assembly.design, design);
        assert_eq!(app.docs[0].assembly.built().unwrap().molecule_count(), 60);
        app.run(&ctx, Command::Undo);
        assert!(app.docs[0].assembly.is_empty());

        app.open_assembly_path(&dir.join("missing.odasm"));
        assert!(app.status.contains("Could not open"), "{}", app.status);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Later changes of the 3D model an assembly was made from — a hand edit, an optimisation,
    /// segments made, a model with other atoms — flow into its monomer when the assembly is
    /// shown, each one assembly undo step that keeps the steps; what no longer fits is reset
    /// and the status bar says so. A monomer read from a file is never touched, nor is one of
    /// an opened `.odasm`.
    #[test]
    fn the_assembly_follows_the_3d_models_changes() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        app.run(&ctx, Command::CreateAssembly);
        assert!(app.docs[0].assembly.design.components[0].from_document_model);
        app.docs[0].assembly.edit(|d| {
            d.steps.push(assembly::Step::new_ring());
            d.components[0].orient = Some([1, 0, 2]);
            d.components
                .push(Component::from_model("file", &water_model()));
        });
        let file = app.docs[0].assembly.design.components[1].clone();
        let follow = |app: &mut OpenDrawApp| {
            app.status.clear();
            app.follow_3d_model(&ctx);
            app.status.clone()
        };
        assert_eq!(follow(&mut app), "", "nothing changed");

        // A hand edit in the 3D view.
        {
            let (model, edit) = app.docs[0].three_d.model_and_edit().unwrap();
            let mut coords: Vec<_> = model.atoms.iter().map(|a| a.pos).collect();
            coords[1][0] = 1.2;
            edit.apply(model, coords, "move");
        }
        assert!(follow(&mut app).contains("updated from the 3D model"));
        let design = &app.docs[0].assembly.design;
        assert_eq!(design.components[0].atoms[1].pos[0], 1.2);
        assert_eq!(design.components[0].orient, Some([1, 0, 2]));
        assert_eq!(design.steps.len(), 1);
        assert_eq!(design.components[1], file);

        // An optimisation: the model replaced by one of the same atoms.
        {
            let (model, edit) = app.docs[0].three_d.model_and_edit().unwrap();
            let before = model.clone();
            let mut next = model.clone();
            next.atoms[2].pos[1] = 1.1;
            edit.record_replacement(&before, &next, "optimise");
            *model = next;
        }
        assert!(!follow(&mut app).is_empty());
        assert_eq!(
            app.docs[0].assembly.design.components[0].atoms[2].pos[1],
            1.1
        );

        // Segments made in the 3D view.
        {
            let (model, edit) = app.docs[0].three_d.model_and_edit().unwrap();
            let (segments, _) = edit.segments.with_new(&[0], 3).unwrap();
            edit.set_segments(model, segments, "segment");
        }
        assert!(!follow(&mut app).is_empty());
        assert_eq!(
            app.docs[0].assembly.design.components[0].segments,
            app.docs[0].three_d.edit.segments
        );

        // Undo in the assembly takes it back, and it is not taken again.
        app.view = ViewMode::Assembly;
        app.run(&ctx, Command::Undo);
        assert!(
            app.docs[0].assembly.design.components[0]
                .segments
                .is_empty()
        );
        assert_eq!(follow(&mut app), "");
        assert!(
            app.docs[0].assembly.design.components[0]
                .segments
                .is_empty()
        );

        // Other atoms (a hydrogen taken out): the orientation named it, so it is reset.
        {
            let (model, edit) = app.docs[0].three_d.model_and_edit().unwrap();
            let mut next = model.clone();
            next.atoms.pop();
            next.bonds.pop();
            edit.restructure(model, next, &[Some(0), Some(1), None], "delete");
        }
        let status = follow(&mut app);
        assert!(status.contains("orientation was reset"), "{status}");
        let design = &app.docs[0].assembly.design;
        assert_eq!(design.components[0].atoms.len(), 2);
        assert_eq!(design.components[0].orient, None);
        assert_eq!(design.components[1], file, "the file's monomer stays");
        assert!(app.docs[0].assembly.built().is_ok());

        // An .odasm opened over it: its monomers follow nothing.
        let dir = std::env::temp_dir().join(format!("odc-follow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.odasm");
        assembly::file::save(&path, &app.docs[0].assembly.design).unwrap();
        app.open_assembly_path(&path);
        assert!(
            app.docs[0]
                .assembly
                .design
                .components
                .iter()
                .all(|c| !c.from_document_model)
        );
        {
            let (model, edit) = app.docs[0].three_d.model_and_edit().unwrap();
            let coords: Vec<_> = model
                .atoms
                .iter()
                .map(|a| [a.pos[0] + 1.0, 0.0, 0.0])
                .collect();
            edit.apply(model, coords, "move");
        }
        let before = app.docs[0].assembly.design.clone();
        assert_eq!(follow(&mut app), "");
        assert_eq!(app.docs[0].assembly.design, before);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A saved assembly view (and its display options) loads as saved; the style, look,
    /// outlines and background an earlier version saved for it apart from the 3D view's give
    /// way to the 3D view's, which both views now share.
    #[test]
    fn the_assembly_view_and_its_options_are_remembered() {
        use crate::ui::viewport3d::Style3d;
        let storage = SavedState(
            "(view: Assembly, view3d: (style: Spheres, background: Some((1, 2, 3))), \
             assembly_view: (style: Wireframe, look: (kind: Sketch), background: Some((9, 9, 9)), \
             outlines: (standard: true), color: Molecule))"
                .to_owned(),
        );
        let app: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(app.view, ViewMode::Assembly);
        assert_eq!(app.assembly_view.color, ui::assembly::ColorMode::Molecule);
        let display = app.view3d.display();
        assert_eq!(display.style, Style3d::Spheres, "the 3D view's");
        assert_eq!(display.look, ViewLook::STANDARD);
        assert_eq!(display.background, Some([1, 2, 3]));
        assert_eq!(display.outlines, Outlines::designed());
        // Saved again, the assembly view's own are gone.
        let mut storage = SavedState(String::new());
        eframe::set_value(&mut storage, eframe::APP_KEY, &app);
        let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(back.view3d.display(), display);
        assert_eq!(back.assembly_view.color, ui::assembly::ColorMode::Molecule);
        // Without the 3D view's saved, the defaults: still not the assembly view's.
        let storage = SavedState("(assembly_view: (style: Wireframe))".to_owned());
        let app: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(app.view3d.style, Style3d::default());
    }

    /// The canvas's 3D化 is disabled with nothing drawn.
    #[test]
    fn make_3d_needs_a_drawing() {
        let app = app_with_one_untitled();
        let editor = &app.docs[0].editor;
        assert_eq!(three_d::part::target(&editor.molecule, [], None), None);
    }

    /// The language list (behind the toolbar's globe button and in the View menu) offers every
    /// language; choosing one switches the UI to it, and the choice is saved.
    #[test]
    fn choosing_a_language_switches_the_ui_and_is_remembered() {
        let ctx = egui::Context::default();
        let mut app = OpenDrawApp::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let input = |events: Vec<egui::Event>| egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };

        // A headless frame of the toolbar (with its globe button) and of the language list,
        // whose rows are the languages in order.
        let mut out = Vec::new();
        let mut list = egui::Rect::NOTHING;
        let frame = |events, out: &mut Vec<Command>, list: &mut egui::Rect| {
            let state = app.menu_state();
            let mut output = ctx.run_ui(input(events), |ui| {
                ui::menu::toolbar(
                    ui,
                    &state,
                    &mut Default::default(),
                    &mut Default::default(),
                    out,
                );
                let top = ui.next_widget_position();
                ui.vertical(|ui| ui::menu::language_list(ui, state.language, out));
                *list = egui::Rect::from_min_max(top, ui.min_rect().max);
            });
            output.textures_delta.clear();
        };
        frame(Vec::new(), &mut out, &mut list);
        assert!(out.is_empty());
        assert!(list.height() > 0.0);

        // Click the row of Deutsch.
        let index = Lang::ALL.iter().position(|&l| l == Lang::De).unwrap();
        let row = list.height() / Lang::ALL.len() as f32;
        let pos = egui::pos2(list.left() + 8.0, list.top() + row * (index as f32 + 0.5));
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos)], &mut out, &mut list);
        frame(vec![press(true)], &mut out, &mut list);
        frame(vec![press(false)], &mut out, &mut list);
        assert_eq!(out, vec![Command::SetLanguage(Lang::De)]);

        for command in out {
            app.run(&ctx, command);
        }
        assert_eq!(app.language, Some(Lang::De));
        assert_eq!(crate::i18n::language(), Lang::De);
        assert_eq!(app.menu_state().language, Lang::De);

        let mut storage = SavedState(String::new());
        eframe::set_value(&mut storage, eframe::APP_KEY, &app);
        assert!(storage.0.contains("\"de\""), "{}", storage.0);
        let back: OpenDrawApp = eframe::get_value(&storage, eframe::APP_KEY).unwrap();
        assert_eq!(back.language, Some(Lang::De));
    }

    /// Every app language has a chembuider-rs language with the same tag, so the language hook
    /// in `apply_language` localises the library's panels (the analysis panel's "Other names"
    /// section and its kind labels among them) in every language the app offers.
    #[test]
    fn every_app_language_reaches_the_library() {
        for lang in Lang::ALL {
            let library = chembuider_rs::i18n::Language::from_tag(lang.code());
            assert_eq!(library.map(|l| l.tag()), Some(lang.code()), "{lang:?}");
        }
    }

    /// A step through the menu bar: open a menu or press an item, or hover a submenu open.
    enum Step<'a> {
        Click(&'a str),
        Hover(&'a str),
    }

    /// The commands a walk through the menu bar gives, from a frame showing it as `app` is.
    fn through_menu(
        h: &mut ui::appearance::tests::Harness,
        app: &OpenDrawApp,
        appearance: &mut ui::appearance::Appearance,
        steps: &[Step],
    ) -> Vec<Command> {
        let state = app.menu_state();
        let mut out = Vec::new();
        let mut show = |ui: &mut egui::Ui| ui::menu::menu_bar(ui, &state, appearance, &mut out);
        h.frame(Vec::new(), &mut show);
        for step in steps {
            match step {
                Step::Click(label) => h.click(label, &mut show),
                Step::Hover(label) => h.hover(label, &mut show),
            }
        }
        // Whatever stayed open closes, so the next walk starts from the bar.
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        h.frame(vec![escape], &mut show);
        h.frame(Vec::new(), &mut show);
        out
    }

    /// Format ▸ Design stays open after a design, a line style or a colour style is picked, so
    /// another can be picked next to compare them on the drawing.
    #[test]
    fn the_design_menu_stays_open_to_compare_designs() {
        use Step::{Click, Hover};
        use chembuider_rs::molecule::design::{COLOR_STYLES, PRESETS};

        let mut app = app_with_one_untitled();
        let mol = &mut app.docs[0].editor.molecule;
        let a = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let b = mol.add_atom("O".to_owned(), [1.5, 0.0], 0);
        mol.add_bond(a, b, chembuider_rs::BondOrder::Single);
        let mut h = ui::appearance::tests::Harness::new();
        let mut appearance = ui::appearance::Appearance::default();
        let caption = |n: usize| format!("{:02} {}", PRESETS[n].number, PRESETS[n].name);
        let (first, second, third) = (caption(0), caption(1), caption(2));
        let format = t!("menu.format.title");
        let design = t!("format.design");
        let steps = [
            Click(format),
            Hover(design),
            Click(&first),
            Click(&second),
            Click(&third),
        ];
        let out = through_menu(&mut h, &app, &mut appearance, &steps);
        assert_eq!(
            out,
            [0, 1, 2].map(|n| Command::ApplyDesign(PRESETS[n].id)),
            "each click picks its design, the menu still open"
        );

        let colours = [COLOR_STYLES[0].name, COLOR_STYLES[1].name];
        let steps = [
            Click(format),
            Hover(design),
            Hover(t!("format.color_style")),
            Click(colours[0]),
            Click(colours[1]),
        ];
        let out = through_menu(&mut h, &app, &mut appearance, &steps);
        assert_eq!(
            out,
            [0, 1].map(|n| Command::ApplyColorStyle(COLOR_STYLES[n].id))
        );
    }

    /// Tools ▸ Periodic table opens the palette's own periodic table, and an element picked
    /// there is what the bond tool places next, as when the table is opened from the palette.
    #[test]
    fn the_tools_menu_opens_the_palettes_periodic_table() {
        use Step::Click;

        let mut app = app_with_one_untitled();
        app.docs[0].editor.set_tool(chembuider_rs::Tool::Select);
        let mut h = ui::appearance::tests::Harness::new();
        let mut appearance = ui::appearance::Appearance::default();
        // An item is named with its shortcut, here none.
        let item = format!("{} ", t!("menu.tools.periodic_table"));
        let steps = [Click(t!("menu.tools.title")), Click(&item)];
        let out = through_menu(&mut h, &app, &mut appearance, &steps);
        assert_eq!(out, [Command::PeriodicTable]);
        let ctx = h.ctx.clone();
        for command in out {
            app.run(&ctx, command);
        }

        let mut custom = String::new();
        let mut commands = Vec::new();
        let doc = &mut app.docs[0];
        let mut show = |ui: &mut egui::Ui| {
            egui::Panel::left("palette")
                .exact_size(ui::palette::PALETTE_WIDTH)
                .show(ui, |ui| {
                    ui::palette::palette(
                        ui,
                        &mut doc.editor,
                        &mut doc.canvas_tools,
                        &mut custom,
                        &mut commands,
                    )
                });
        };
        h.frame(Vec::new(), &mut show);
        h.frame(Vec::new(), &mut show);
        assert!(
            h.labels()
                .iter()
                .any(|l| l == t!("palette.periodic_table.enter_symbol")),
            "the table is not open: {:?}",
            h.labels()
        );
        h.click("Xe", &mut show);
        assert_eq!(doc.editor.current_element, "Xe");
        assert_eq!(doc.editor.tool, chembuider_rs::Tool::Bond);
        assert!(commands.is_empty());

        // Outside the drawing there is no palette to show it: the item is greyed out.
        app.view = ViewMode::ThreeD;
        let state = app.menu_state();
        let mut out = Vec::new();
        let mut menu =
            |ui: &mut egui::Ui| ui::menu::menu_bar(ui, &state, &mut appearance, &mut out);
        h.frame(Vec::new(), &mut menu);
        h.click(t!("menu.tools.title"), &mut menu);
        assert!(!h.enabled(&item));
    }

    /// A right-click on the canvas offers the 書式 items too.
    #[test]
    fn the_canvas_menu_fills_rings() {
        let mut app = app_with_one_untitled();
        let (ring, ..) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        app.docs[0]
            .editor
            .selected_atoms
            .extend(ring.iter().copied());
        let mut h = ui::appearance::tests::Harness::new();
        let mut appearance = ui::appearance::Appearance::default();
        let mut context_atom = None;
        let mut out = Vec::new();
        let doc = &mut app.docs[0];
        let mut show = |ui: &mut egui::Ui| {
            editor_canvas(ui, doc, &mut context_atom, &mut appearance, &mut out)
        };
        h.frame(Vec::new(), &mut show);
        // An empty corner of the canvas, away from the drawing in its middle.
        let corner = egui::pos2(30.0, 30.0);
        h.click_at(corner, egui::PointerButton::Secondary, &mut show);
        h.hover(t!("format.fill_ring"), &mut show);
        h.click(t!("format.fill"), &mut show);
        let fill = ui::appearance::Appearance::default().ring_fill.rgba;
        assert_eq!(out, [Command::FillRing(fill)]);
    }

    /// Ctrl+C (Cmd+C) on the canvas copies as Edit > Copy does, so it reports to the status bar
    /// too.
    #[test]
    fn the_copy_shortcut_on_the_canvas_is_the_copy_command() {
        let mut app = app_with_one_untitled();
        let mut h = ui::appearance::tests::Harness::new();
        let mut appearance = ui::appearance::Appearance::default();
        let mut context_atom = None;
        let mut out = Vec::new();
        let doc = &mut app.docs[0];
        let mut show = |ui: &mut egui::Ui| {
            editor_canvas(ui, doc, &mut context_atom, &mut appearance, &mut out)
        };
        h.frame(vec![egui::Event::Copy], &mut show);
        assert_eq!(out, [Command::Copy]);
    }

    /// A right-click with nothing selected fills or clears no ring: the items are greyed out,
    /// whatever atom the editor last drew or hovered.
    #[test]
    fn the_canvas_menu_needs_a_selected_ring() {
        let mut app = app_with_one_untitled();
        let (ring, ..) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        app.docs[0].editor.hotspot_atom = Some(ring[0]);
        let mut h = ui::appearance::tests::Harness::new();
        let mut appearance = ui::appearance::Appearance::default();
        let mut context_atom = None;
        let mut out = Vec::new();
        let doc = &mut app.docs[0];
        let mut show = |ui: &mut egui::Ui| {
            editor_canvas(ui, doc, &mut context_atom, &mut appearance, &mut out)
        };
        h.frame(Vec::new(), &mut show);
        let corner = egui::pos2(30.0, 30.0);
        h.click_at(corner, egui::PointerButton::Secondary, &mut show);
        assert!(
            h.labels()
                .iter()
                .any(|l| l == t!("format.ring_needs_selection"))
        );
        // The fill submenu does not open, so there is no Fill button to press.
        h.hover(t!("format.fill_ring"), &mut show);
        assert!(!h.labels().iter().any(|l| l == t!("format.fill")));
        h.click(t!("format.clear_fill"), &mut show);
        assert!(out.is_empty(), "{out:?}");
        assert!(app.docs[0].editor.molecule.ring_fills.is_empty());
    }

    /// Line and text colours remembered with an opacity are applied opaque (a common colour
    /// keeps the opacity chosen elsewhere), and so come back unchanged from CDX and CDXML (which
    /// keep no opacity for them).
    #[test]
    fn translucent_line_and_text_colours_are_saved_opaque() {
        use Step::{Click, Hover};

        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let (ring, o, text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        let dir = std::env::temp_dir().join(format!("odc-opaque-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut h = ui::appearance::tests::Harness::new();
        let mut appearance = ui::appearance::Appearance::default();
        appearance.line = [200, 10, 10, 60].into();
        appearance.text = [10, 10, 200, 128].into();
        let format = t!("menu.format.title");
        app.docs[0].editor.selected_atoms = ring.iter().copied().chain([o]).collect();
        app.docs[0].editor.selected_objects = [text].into();
        for (submenu, swatch) in [
            (t!("format.line_color"), "#DC2626"),
            (t!("format.text_color"), "#2563EB"),
        ] {
            let steps = [Click(format), Hover(submenu), Click(swatch)];
            for command in through_menu(&mut h, &app, &mut appearance, &steps) {
                app.run(&ctx, command);
            }
        }
        let (line, label) = ([220, 38, 38, 255], [37, 99, 235, 255]);
        let check = |mol: &chembuider_rs::Molecule, what: &str| {
            let bonds: Vec<_> = mol.bonds.iter().map(|b| b.color).collect();
            assert!(bonds.iter().all(|c| *c == Some(line)), "{what}: {bonds:?}");
            let atom = mol.atoms.iter().find(|a| a.element == "O").unwrap();
            assert_eq!(atom.color, Some(label), "{what}");
            let texts: Vec<_> = mol.objects.iter().filter_map(|o| o.as_text()).collect();
            assert_eq!(texts[0].color, Some(label), "{what}");
        };
        check(&app.docs[0].editor.molecule, "drawn");
        for name in ["opaque.cdx", "opaque.cdxml"] {
            let path = dir.join(name);
            let format = Format::from_path(&path).unwrap();
            app.docs[0].save_as(&path, format).unwrap();
            let mut reopened = OpenDrawApp::default();
            reopened.open_path(&path);
            assert_eq!(reopened.docs.len(), 1, "{name}");
            check(&reopened.docs[0].editor.molecule, name);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The 書式 menu end to end: a ring fill, line and text colours (each its own) and a
    /// shadow set from the menu bar survive saving as CDX and CDXML and opening again, each is
    /// one undo step of Edit > Undo / Redo, and once reset the drawing saves as it did before
    /// any of them.
    #[test]
    fn the_format_menu_survives_saving_and_undoes() {
        use Step::{Click, Hover};
        use chembuider_rs::molecule::Shadow;

        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let (ring, o, text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        let dir = std::env::temp_dir().join(format!("odc-format-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bytes = |app: &OpenDrawApp, format| {
            io::encode(format, &app.docs[0].editor.molecule, None).unwrap()
        };
        let before = [bytes(&app, Format::Cdx), bytes(&app, Format::Cdxml)];
        let saves_as_before = |app: &OpenDrawApp, what: &str| {
            let cdxml = bytes(app, Format::Cdxml);
            assert!(
                before[1] == cdxml,
                "{what}: CDXML differs:
{}",
                String::from_utf8_lossy(&cdxml)
            );
            assert!(before[0] == bytes(app, Format::Cdx), "{what}: CDX differs");
        };

        let mut h = ui::appearance::tests::Harness::new();
        let mut appearance = ui::appearance::Appearance::default();
        let format = t!("menu.format.title");
        let mut walk = |app: &mut OpenDrawApp, steps: &[Step]| {
            let commands = through_menu(&mut h, app, &mut appearance, steps);
            assert_eq!(commands.len(), 1, "one command from the menu");
            for command in commands.clone() {
                app.run(&ctx, command);
            }
            commands
        };

        // The ring's atoms selected: fill it green, and its bonds red.
        app.docs[0]
            .editor
            .selected_atoms
            .extend(ring.iter().copied());
        let green = [22, 163, 74, 90];
        let fill = walk(
            &mut app,
            &[
                Click(format),
                Hover(t!("format.fill_ring")),
                Click("#16A34A"),
            ],
        );
        assert_eq!(fill, [Command::FillRing(green)]);
        assert_eq!(app.status, t!("format.status.ring_filled"));
        let red = [220, 38, 38, 255];
        walk(
            &mut app,
            &[
                Click(format),
                Hover(t!("format.line_color")),
                Click("#DC2626"),
            ],
        );
        // Nothing selected: the shadow goes to every structure.
        app.docs[0].editor.selected_atoms.clear();
        let shadow = walk(
            &mut app,
            &[
                Click(format),
                Hover(t!("format.shadow")),
                Click(t!("format.shadow_on")),
            ],
        );
        assert_eq!(shadow, [Command::Shadow(Some(Shadow::default()))]);
        // The O's label and the text blue; the O's bond keeps the style's colour.
        let blue = [37, 99, 235, 255];
        app.docs[0].editor.selected_atoms = [o].into();
        app.docs[0].editor.selected_objects = [text].into();
        walk(
            &mut app,
            &[
                Click(format),
                Hover(t!("format.text_color")),
                Click("#2563EB"),
            ],
        );
        assert_eq!(app.docs[0].editor.undo_stack.len(), 4);

        let check = |mol: &chembuider_rs::Molecule, what: &str| {
            assert_eq!(mol.ring_fills.len(), 1, "{what}");
            assert_eq!(mol.ring_fills[0].color, green, "{what}");
            assert_eq!(mol.ring_fills[0].atoms.len(), 6, "{what}");
            let bond_colors: Vec<_> = mol.bonds.iter().map(|b| b.color).collect();
            let red_bonds = bond_colors.iter().filter(|c| **c == Some(red)).count();
            assert_eq!(red_bonds, 6, "{what}: {bond_colors:?}");
            let plain_bonds = bond_colors.iter().filter(|c| c.is_none()).count();
            assert_eq!(plain_bonds, 1, "{what}: {bond_colors:?}");
            let labels: Vec<_> = mol
                .atoms
                .iter()
                .map(|a| (a.element.as_str(), a.color))
                .collect();
            assert!(labels.contains(&("O", Some(blue))), "{what}: {labels:?}");
            let carbons_plain = labels
                .iter()
                .filter(|(e, _)| *e == "C")
                .all(|(_, c)| c.is_none());
            assert!(carbons_plain, "{what}: {labels:?}");
            let texts: Vec<_> = mol.objects.iter().filter_map(|o| o.as_text()).collect();
            assert_eq!(texts.len(), 1, "{what}");
            assert_eq!(texts[0].color, Some(blue), "{what}");
            let shadows = mol.structure_shadows();
            assert_eq!(shadows.len(), 1, "{what}");
            assert_eq!(shadows[0].0.len(), 7, "{what}");
            let (s, d) = (shadows[0].1, Shadow::default());
            assert_eq!(s.color, d.color, "{what}");
            let close = |a: f32, b: f32| (a - b).abs() < 1e-3;
            let same = close(s.offset[0], d.offset[0])
                && close(s.offset[1], d.offset[1])
                && close(s.blur, d.blur);
            assert!(same, "{what}: {s:?}");
        };
        check(&app.docs[0].editor.molecule, "drawn");
        for name in ["format.cdx", "format.cdxml"] {
            let path = dir.join(name);
            let format = Format::from_path(&path).unwrap();
            app.docs[0].save_as(&path, format).unwrap();
            let mut reopened = OpenDrawApp::default();
            reopened.open_path(&path);
            assert_eq!(reopened.docs.len(), 1, "{name}");
            check(&reopened.docs[0].editor.molecule, name);
        }

        // Edit > Undo four times takes all of it back, Redo puts it back. (An item is named
        // with its shortcut.)
        let edit = t!("menu.edit.title");
        let undo = format!("{} Ctrl+Z", t!("menu.edit.undo"));
        let redo = format!("{} Ctrl+Y", t!("menu.edit.redo"));
        for _ in 0..4 {
            walk(&mut app, &[Click(edit), Click(&undo)]);
        }
        let mol = &app.docs[0].editor.molecule;
        assert!(mol.ring_fills.is_empty());
        assert!(mol.bonds.iter().all(|b| b.color.is_none()));
        assert!(
            mol.atoms
                .iter()
                .all(|a| a.color.is_none() && a.shadow.is_none())
        );
        saves_as_before(&app, "undone");
        for _ in 0..4 {
            walk(&mut app, &[Click(edit), Click(&redo)]);
        }
        check(&app.docs[0].editor.molecule, "redone");

        // Reset from the menu: no fill, the default colours, no shadow — saved as before.
        app.docs[0].editor.selected_atoms = ring.iter().copied().chain([o]).collect();
        app.docs[0].editor.selected_objects = [text].into();
        walk(&mut app, &[Click(format), Click(t!("format.clear_fill"))]);
        for submenu in [t!("format.line_color"), t!("format.text_color")] {
            walk(
                &mut app,
                &[
                    Click(format),
                    Hover(submenu),
                    Click(t!("format.default_color")),
                ],
            );
        }
        walk(
            &mut app,
            &[
                Click(format),
                Hover(t!("format.shadow")),
                Click(t!("format.shadow_on")),
            ],
        );
        saves_as_before(&app, "reset");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The toolbar's state between walks: the text controls' and the 書式 colours.
    #[derive(Default)]
    struct Bars {
        text: ui::text_format::TextFormatBar,
        appearance: ui::appearance::Appearance,
    }

    /// `act` on a headless toolbar showing `app` as it is, then run the commands it gave.
    fn on_toolbar(
        h: &mut ui::appearance::tests::Harness,
        app: &mut OpenDrawApp,
        bars: &mut Bars,
        act: impl FnOnce(&mut ui::appearance::tests::Harness, &mut dyn FnMut(&mut egui::Ui)),
    ) {
        let mut out = Vec::new();
        {
            let state = app.menu_state();
            let mut show = |ui: &mut egui::Ui| {
                ui::menu::toolbar(ui, &state, &mut bars.text, &mut bars.appearance, &mut out);
            };
            // Twice, so the format section has measured its groups.
            h.frame(Vec::new(), &mut show);
            h.frame(Vec::new(), &mut show);
            act(h, &mut show);
            // Whatever stayed open closes, so the next walk starts from the toolbar.
            let escape = egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            h.frame(vec![escape], &mut show);
            h.frame(Vec::new(), &mut show);
        }
        let ctx = egui::Context::default();
        for command in out {
            app.run(&ctx, command);
        }
    }

    fn text_summary(app: &OpenDrawApp) -> ui::text_format::TextSummary {
        ui::text_format::TextSummary::of(&app.docs[0].editor)
    }

    /// From the toolbar: bold, a size from the list and one typed in, a font and a text colour
    /// for the selected text, and a line colour for the selected bonds; each one undo step.
    #[test]
    fn the_toolbar_formats_the_selection_and_undoes() {
        use chembuider_rs::widget::fonts::FontName;
        use ui::format_bar::Value;

        let mut app = app_with_one_untitled();
        let (ring, _, text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        let before = app.docs[0].editor.molecule.clone();
        app.docs[0].editor.selected_objects = [text].into();
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        bars.text.remember("Georgia");

        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            h.click(t!("text_format.bold"), show)
        });
        assert_eq!(text_summary(&app).bold, Value::Same(true));

        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            let size = h.value_pos(t!("text_format.size_default"));
            h.click_at(size, egui::PointerButton::Primary, &mut *show);
            h.click("14 pt", show);
        });
        assert_eq!(text_summary(&app).size, Value::Same(Some(14.0)));

        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            let size = h.value_pos("14 pt");
            h.click_at(size, egui::PointerButton::Primary, &mut *show);
            let input = h.hint_pos(t!("format_bar.size_input"));
            h.click_at(input, egui::PointerButton::Primary, &mut *show);
            h.type_text("13.5", show);
        });
        assert_eq!(text_summary(&app).size, Value::Same(Some(13.5)));

        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            let font = h.value_pos(t!("text_format.font.default"));
            h.click_at(font, egui::PointerButton::Primary, &mut *show);
            // The one among the recent fonts, laid out before the installed fonts' list,
            // where another Georgia may be, scrolled out of sight.
            h.click("Georgia", show);
        });
        let georgia = Value::Same(Some(FontName::new("Georgia")));
        assert_eq!(text_summary(&app).font, georgia);

        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            h.click(t!("format.text_color"), &mut *show);
            h.click("#16A34A", show);
        });
        let mol = &app.docs[0].editor.molecule;
        let color = mol.objects.iter().find_map(|o| o.as_text()).unwrap().color;
        assert_eq!(color, Some([22, 163, 74, 255]));

        app.docs[0].editor.selected_objects.clear();
        app.docs[0].editor.selected_atoms = ring.iter().copied().collect();
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            h.click(t!("format.line_color"), &mut *show);
            h.click("#DC2626", show);
        });
        let red = Some(ui::appearance::Appearance::default().line.rgba);
        let mol = &app.docs[0].editor.molecule;
        let mut ring_bonds = mol
            .bonds
            .iter()
            .filter(|b| ring.contains(&b.begin) && ring.contains(&b.end));
        assert!(ring_bonds.all(|b| b.color == red));

        let ctx = egui::Context::default();
        assert_eq!(app.docs[0].editor.undo_stack.len(), 6);
        for _ in 0..6 {
            app.run(&ctx, Command::Undo);
        }
        assert_eq!(app.docs[0].editor.molecule, before);
    }

    /// The toolbar shows the selection's format: a toggle pressed when all of it is bold, mixed
    /// when some is; a size, or 混在; the colour buttons greyed out with nothing to colour.
    #[test]
    fn the_toolbar_shows_the_selection_s_format() {
        use egui::accesskit::Toggled;

        let mut app = app_with_one_untitled();
        let (ring, _, plain) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        let bold = app.docs[0]
            .editor
            .molecule
            .add_text([0.0, 6.0], "{@,14:**Et**}");
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();

        app.docs[0].editor.selected_objects = [plain, bold].into();
        on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
        assert_eq!(h.toggled(t!("text_format.bold")), Some(Toggled::Mixed));
        assert_eq!(h.toggled(t!("text_format.italic")), Some(Toggled::False));
        h.value_pos(t!("format_bar.mixed"));

        app.docs[0].editor.selected_objects = [bold].into();
        on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
        assert_eq!(h.toggled(t!("text_format.bold")), Some(Toggled::True));
        h.value_pos("14 pt");
        assert!(h.enabled(t!("format.text_color")));
        assert!(!h.enabled(t!("format.line_color")));
        assert!(!h.enabled(t!("format.fill_ring")));

        app.docs[0].editor.selected_objects.clear();
        app.docs[0].editor.selected_atoms = ring.iter().copied().collect();
        on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
        assert!(h.enabled(t!("format.line_color")));
        assert!(h.enabled(t!("format.fill_ring")));
        // No text selected: the style of new texts, here the default.
        assert_eq!(h.toggled(t!("text_format.bold")), Some(Toggled::False));
    }

    /// A greyed-out button of the format section tells why when pointed at, toggle or menu.
    #[test]
    fn the_toolbar_says_why_a_format_button_is_greyed_out() {
        let mut app = app_with_one_untitled();
        let (_, o, _) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        app.docs[0].editor.selected_atoms = [o].into();
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        let subscript = t!("text_format.subscript");
        let not_for_labels = format!("{subscript}\n{}", t!("text_format.not_for_labels"));
        for (button, reason) in [
            (
                t!("format.line_color"),
                t!("format_bar.line_color_needs").to_owned(),
            ),
            (subscript, not_for_labels),
        ] {
            on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
                let pos = h.pos(button);
                h.frame(vec![egui::Event::PointerMoved(pos)], &mut *show);
                // The tooltip waits for the pointer to rest.
                for _ in 0..90 {
                    h.frame(Vec::new(), &mut *show);
                }
                h.text_pos(&reason);
            });
        }
    }

    /// Bold and italic from the toolbar go to the selected atoms' labels whole (phenol's OH) and
    /// to the selected texts, each press one undo step, toggling off once all of it has the
    /// style; the labels mean what they meant. Sub- and superscript and Symbol, which never
    /// change a label, are greyed out with only labels selected.
    #[test]
    fn bold_and_italic_style_the_selected_labels_and_texts() {
        use chembuider_rs::molecule::smiles::to_smiles;
        use egui::accesskit::Toggled;

        let mut app = app_with_one_untitled();
        let (ring, o, text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        let before = app.docs[0].editor.molecule.clone();
        let smiles = to_smiles(&before);
        app.docs[0].editor.selected_atoms = ring.iter().copied().chain([o]).collect();
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        let bold = t!("text_format.bold");
        let style_of_o = |app: &OpenDrawApp| {
            app.docs[0]
                .editor
                .molecule
                .atom_by_id(o)
                .unwrap()
                .label_style
        };

        on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
        assert_eq!(h.toggled(bold), Some(Toggled::False));
        assert!(h.enabled(bold) && h.enabled(t!("text_format.italic")));
        assert!(!h.enabled(t!("text_format.subscript")));
        assert!(!h.enabled(t!("text_format.superscript")));
        assert!(!h.enabled(t!("text_format.symbol_tip")));

        on_toolbar(&mut h, &mut app, &mut bars, |h, show| h.click(bold, show));
        assert_eq!(
            (style_of_o(&app).bold, style_of_o(&app).italic),
            (true, false)
        );
        assert_eq!(app.docs[0].editor.undo_stack.len(), 1);
        on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
        assert_eq!(h.toggled(bold), Some(Toggled::True));

        // With the caption too: some of it is bold, so bold goes on for all of it.
        app.docs[0].editor.selected_objects = [text].into();
        on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
        assert_eq!(h.toggled(bold), Some(Toggled::Mixed));
        assert!(
            h.enabled(t!("text_format.subscript")),
            "the caption can take it"
        );
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| h.click(bold, show));
        assert_eq!(page_text(&app, text), "**phenol**");
        on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
        assert_eq!(h.toggled(bold), Some(Toggled::True));
        // All of it bold: off for all of it.
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| h.click(bold, show));
        assert_eq!(page_text(&app, text), "phenol");
        assert!(style_of_o(&app).is_plain());
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            h.click(t!("text_format.italic"), show)
        });
        assert_eq!(page_text(&app, text), "//phenol//");
        assert_eq!(
            (style_of_o(&app).bold, style_of_o(&app).italic),
            (false, true)
        );
        assert_eq!(to_smiles(&app.docs[0].editor.molecule), smiles);

        let ctx = egui::Context::default();
        assert_eq!(app.docs[0].editor.undo_stack.len(), 4, "one step a press");
        for _ in 0..4 {
            app.run(&ctx, Command::Undo);
        }
        assert_eq!(app.docs[0].editor.molecule, before);
    }

    /// Bold and italic on atoms' labels alone leave the style of new texts. Italic off on a
    /// tBu keeps its italic t (the abbreviation's own markup): it shows mixed again, and the
    /// next press is italic on, never stuck.
    #[test]
    fn labels_alone_keep_new_texts_style_and_tbu_keeps_its_italic_t() {
        use egui::{Key, Modifiers};
        use ui::format_bar::Value;

        let mut app = app_with_one_untitled();
        let (_, o, _) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        let editor = &mut app.docs[0].editor;
        let tbu = editor.molecule.add_atom("//t//Bu".into(), [6.0, 0.0], 0);
        editor.selected_atoms = [o, tbu].into();
        let italic_of_tbu = |app: &OpenDrawApp| {
            app.docs[0]
                .editor
                .molecule
                .atom_by_id(tbu)
                .unwrap()
                .label_style
        };

        assert_eq!(text_summary(&app).italic, Value::Mixed);
        format_key(&mut app, Key::I, Modifiers::COMMAND);
        assert!(italic_of_tbu(&app).italic);
        assert_eq!(text_summary(&app).italic, Value::Same(true));
        format_key(&mut app, Key::I, Modifiers::COMMAND);
        assert!(italic_of_tbu(&app).is_plain());
        let element = &app.docs[0].editor.molecule.atom_by_id(tbu).unwrap().element;
        assert_eq!(element, "//t//Bu", "the italic t stays");
        assert_eq!(text_summary(&app).italic, Value::Mixed);
        format_key(&mut app, Key::I, Modifiers::COMMAND);
        assert!(italic_of_tbu(&app).italic, "the next press is on again");
        format_key(&mut app, Key::B, Modifiers::COMMAND);
        assert!(italic_of_tbu(&app).bold);
        assert_eq!(app.docs[0].editor.undo_stack.len(), 4);
        assert_eq!(
            app.docs[0].editor.new_text_style,
            chembuider_rs::SpanStyle::default(),
            "new texts keep their style"
        );
    }

    /// This frame's `modifiers`+`key` through the app's format shortcuts, and the commands
    /// they give run.
    fn format_key(app: &mut OpenDrawApp, key: egui::Key, modifiers: egui::Modifiers) {
        let ctx = egui::Context::default();
        let event = egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let input = egui::RawInput {
            events: vec![event],
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut output = ctx.run_ui(input, |ui| app.format_shortcuts(ui.ctx(), &mut out));
        output.textures_delta.clear();
        for command in out {
            app.run(&ctx, command);
        }
    }

    /// Ctrl+B and Ctrl+I do what the bold and italic buttons do: on the selection's labels and
    /// texts, toggling, one undo step each; in the open text box, on its text. Not outside the
    /// drawing.
    #[test]
    fn ctrl_b_and_ctrl_i_toggle_as_the_buttons_do() {
        use egui::{Key, Modifiers};

        let mut app = app_with_one_untitled();
        let (_, o, text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        app.docs[0].editor.selected_atoms = [o].into();
        app.docs[0].editor.selected_objects = [text].into();
        let style_of_o = |app: &OpenDrawApp| {
            app.docs[0]
                .editor
                .molecule
                .atom_by_id(o)
                .unwrap()
                .label_style
        };

        format_key(&mut app, Key::B, Modifiers::COMMAND);
        assert_eq!(
            (style_of_o(&app).bold, style_of_o(&app).italic),
            (true, false)
        );
        assert_eq!(page_text(&app, text), "**phenol**");
        format_key(&mut app, Key::I, Modifiers::COMMAND);
        assert_eq!(
            (style_of_o(&app).bold, style_of_o(&app).italic),
            (true, true)
        );
        format_key(&mut app, Key::B, Modifiers::COMMAND);
        assert_eq!(
            (style_of_o(&app).bold, style_of_o(&app).italic),
            (false, true)
        );
        assert_eq!(page_text(&app, text), "//phenol//");
        assert_eq!(app.docs[0].editor.undo_stack.len(), 3);
        // A plain b is the editor's (a Br on the atom under the pointer), not bold.
        format_key(&mut app, Key::B, Modifiers::NONE);
        assert_eq!(app.docs[0].editor.undo_stack.len(), 3);

        app.view = ViewMode::ThreeD;
        format_key(&mut app, Key::I, Modifiers::COMMAND);
        assert_eq!(
            (style_of_o(&app).bold, style_of_o(&app).italic),
            (false, true)
        );
        app.view = ViewMode::TwoD;

        type_into(&mut app, text, "Typed");
        format_key(&mut app, Key::B, Modifiers::COMMAND);
        assert_eq!(open_box(&app), Some("**Typed**"), "the box stays open");
    }

    /// A character of a label as the canvas draws it: whether it is bold and italic, its font
    /// without those, its size and where it stands (in hundredths of a pixel).
    #[derive(Debug, Clone, PartialEq)]
    struct DrawnChar {
        text: String,
        bold: bool,
        italic: bool,
        font: String,
        size: f32,
        at: [i32; 2],
    }

    fn canvas(
        mol: &chembuider_rs::Molecule,
        look: bool,
    ) -> chembuider_rs::widget::scene::MoleculeScene {
        use chembuider_rs::widget::{SCALE_FACTOR, fonts, scene};
        let mut fonts = fonts::standalone_fonts();
        let mut view = fonts.with_pixels_per_point(1.0);
        let xf = scene::RenderTransform {
            coord_scale: SCALE_FACTOR,
            offset: egui::Vec2::ZERO,
            visual_scale: 1.0,
        };
        let style = chembuider_rs::config::StyleConfig {
            chemdraw_look: look,
            ..Default::default()
        };
        scene::MoleculeScene::build(mol, &style, xf, |job| view.layout_job(job))
    }

    fn drawn_label(mol: &chembuider_rs::Molecule, id: u32) -> Vec<DrawnChar> {
        let scene = canvas(mol, true);
        let label = &scene.labels[&id];
        let char_of = |part: &chembuider_rs::widget::rich_text::RichGalleyPart| {
            let name = part.font.map_or("", |f| f.as_str());
            let (rest, italic) = name
                .strip_suffix(" Italic")
                .map_or((name, false), |r| (r, true));
            let (font, bold) = rest
                .strip_suffix(" Bold")
                .map_or((rest, false), |r| (r, true));
            let at = label.rect.min + part.offset + egui::vec2(0.0, part.baseline());
            DrawnChar {
                text: part.galley.text().to_owned(),
                bold: bold || part.bold_offset.is_some(),
                italic: italic || part.italic,
                font: font.to_owned(),
                size: part.size,
                at: [at.x, at.y].map(|v| (v * 100.0).round() as i32),
            }
        };
        label.galley.parts.iter().map(char_of).collect()
    }

    /// The app with a ChemDraw document open whose labels all have the style `style`, all
    /// selected, and one of them of several characters.
    fn chemdraw_labels(name: &str, style: chembuider_rs::LabelStyle) -> (OpenDrawApp, u32) {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/chemdraw26_charge_stereo.cdx");
        let mut loaded = crate::io::load(&file).unwrap();
        for atom in &mut loaded.molecule.atoms {
            atom.label_style = style;
        }
        let path = std::env::temp_dir().join(format!("odc-look-{}-{name}.cdx", std::process::id()));
        crate::io::save(&path, Format::Cdx, &loaded.molecule, Some(&loaded.original)).unwrap();
        let mut app = app_with_one_untitled();
        app.open_path(&path);
        std::fs::remove_file(&path).unwrap();
        let editor = &mut app.docs[app.active].editor;
        editor.selected_atoms = editor.molecule.atoms.iter().map(|a| a.id).collect();
        let labels = canvas(&editor.molecule, true).labels;
        let long = labels.iter().filter(|(_, l)| l.galley.parts.len() > 1);
        let id = *long
            .map(|(id, _)| id)
            .min()
            .expect("a label of two letters");
        (app, id)
    }

    /// The label of the atom that stands where atom `id` does, saved and opened again.
    fn drawn_after_saving(app: &OpenDrawApp, id: u32, format: Format) -> Vec<DrawnChar> {
        let doc = &app.docs[app.active];
        let mol = &doc.editor.molecule;
        let bytes = crate::io::encode(format, mol, doc.original.as_deref()).unwrap();
        let again = crate::io::decode(format, &bytes).unwrap().molecule;
        let p = mol.atom_by_id(id).unwrap().pos;
        let away = |a: &&chembuider_rs::molecule::Atom| (a.pos[0] - p[0]).hypot(a.pos[1] - p[1]);
        let near = again
            .atoms
            .iter()
            .min_by(|a, b| away(a).total_cmp(&away(b)));
        drawn_label(&again, near.unwrap().id)
    }

    /// The labels of a ChemDraw document follow the format section: bold from its button and
    /// from Ctrl+B, italic, the size and the font, back again and undone, and saved. ChemDraw
    /// names a bold label's font "Arial Bold" as often as it sets the bold bit.
    #[test]
    fn a_chemdraw_files_labels_are_drawn_as_they_are_formatted() {
        use chembuider_rs::LabelStyle;
        use chembuider_rs::widget::fonts::{FontName, is_installed};
        use chembuider_rs::widget::text_format::FormatChange;
        use egui::{Key, Modifiers};

        // A label is drawn in a font the system has: Linux has Liberation Serif for Times.
        let serif = ["Times New Roman", "Liberation Serif"]
            .into_iter()
            .find(|f| is_installed(f))
            .expect("a serif font to change to");
        let named = |name| LabelStyle {
            bold: true,
            font: Some(FontName::new(name)),
            size: Some(12.0),
            ..Default::default()
        };
        let cases = [
            ("plain", LabelStyle::default()),
            ("arial", named("Arial Bold")),
            ("helvetica", named("Helvetica Bold")),
        ];
        for (name, style) in cases {
            let (mut app, id) = chemdraw_labels(name, style);
            let now = |app: &OpenDrawApp| drawn_label(&app.docs[app.active].editor.molecule, id);
            let first = now(&app);
            let was = first[0].bold;
            assert_eq!(was, style.bold, "{name}");
            let mut h = ui::appearance::tests::Harness::new();
            let mut bars = Bars {
                text: Default::default(),
                appearance: Default::default(),
            };

            let press_b = |h: &mut _, app: &mut _, bars: &mut _| {
                on_toolbar(h, app, bars, |h, show| {
                    h.click(t!("text_format.bold"), show);
                });
            };
            press_b(&mut h, &mut app, &mut bars);
            let toggled = now(&app);
            assert!(toggled.iter().all(|c| c.bold != was), "{name}: {toggled:?}");
            // The label is where it was: the same letters on the same lines.
            for (a, b) in toggled.iter().zip(&first) {
                assert_eq!((&a.text, a.at[1], a.size), (&b.text, b.at[1], b.size));
            }
            for format in [Format::Cdx, Format::Cdxml] {
                let saved = drawn_after_saving(&app, id, format);
                assert!(saved.iter().all(|c| c.bold != was), "{name}: {saved:?}");
            }
            press_b(&mut h, &mut app, &mut bars);
            assert_eq!(now(&app), first, "{name}: back");
            format_key(&mut app, Key::B, Modifiers::COMMAND);
            assert_eq!(now(&app), toggled, "{name}: Ctrl+B");
            format_key(&mut app, Key::I, Modifiers::COMMAND);
            assert!(now(&app).iter().all(|c| c.italic), "{name}: Ctrl+I");

            let ctx = egui::Context::default();
            let mut apply = |change| app.run(&ctx, ui::Command::TextFormat(change));
            apply(FormatChange::Size(Some(24.0)));
            apply(FormatChange::Font(Some(FontName::new(serif))));
            let last = now(&app);
            let ratio = 24.0 / style.size.unwrap_or(10.0);
            for (a, b) in last.iter().zip(&first) {
                assert_eq!(a.font, serif, "{name}");
                assert!((a.size - b.size * ratio).abs() < 0.01, "{name}: {a:?}");
            }
            let mut undone = 0;
            while !app.docs[app.active].editor.undo_stack.is_empty() {
                app.run(&ctx, ui::Command::Undo);
                undone += 1;
            }
            assert_eq!(undone, 6, "{name}: a step each");
            assert_eq!(now(&app), first, "{name}: undone");
        }
    }

    /// クリーンアップ on part of a page as large as ChemDraw pages get: the selected structure is
    /// tidied and drawn so within a moment, nothing else moves, and one undo takes it back.
    #[test]
    fn the_toolbar_cleans_up_a_molecule_of_a_large_chemdraw_page() {
        let (mut app, _) = chemdraw_labels("cleanup", Default::default());
        let ctx = egui::Context::default();
        let editor = &mut app.docs[app.active].editor;
        let own: Vec<_> = (editor.molecule.atoms.iter().map(|a| a.id)).collect();
        // The rest of the page: thousands of atoms in rows beside it.
        let mut last = 0;
        for k in 0..4000 {
            let at = [40.0 + 1.5 * (k % 80) as f32, 40.0 + 3.0 * (k / 80) as f32];
            let atom = editor.molecule.add_atom("C".into(), at, 0);
            if k % 80 > 0 {
                let single = chembuider_rs::BondOrder::Single;
                editor.molecule.add_bond(last, atom, single);
            }
            last = atom;
        }
        for (k, id) in own.iter().enumerate() {
            let atom = editor.molecule.atom_by_id_mut(*id).unwrap();
            atom.pos[0] += 0.5 * (k as f32).sin();
            atom.pos[1] += 0.5 * (2.0 * k as f32).cos();
        }
        editor.selected_atoms = own.iter().copied().collect();
        editor.undo_stack.clear();
        let before = editor.molecule.clone();
        let drawn = |mol: &chembuider_rs::Molecule| {
            let scene = canvas(mol, true);
            let fills: Vec<_> = scene
                .bonds
                .iter()
                .map(|b| (b.bond_id, b.fills.clone()))
                .collect();
            let mut labels: Vec<_> = (scene.labels.iter().map(|(id, l)| (*id, l.rect))).collect();
            labels.sort_by_key(|(id, _)| *id);
            (fills, labels)
        };
        let was = drawn(&before);

        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars {
            text: Default::default(),
            appearance: Default::default(),
        };
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            h.click(t!("toolbar.cleanup"), show);
        });
        let editor = &mut app.docs[app.active].editor;
        assert!(editor.is_cleaning(), "the button starts it");
        let start = std::time::Instant::now();
        while editor.poll_cleanup() {
            assert!(start.elapsed().as_secs() < 20, "still at it");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        let after = &editor.molecule;
        for (a, b) in after.atoms.iter().zip(&before.atoms) {
            assert!(own.contains(&a.id) || a.pos == b.pos, "atom {} moved", a.id);
        }
        let length = |b: &chembuider_rs::molecule::Bond| {
            let [p, q] = [b.begin, b.end].map(|id| after.atom_by_id(id).unwrap().pos);
            (p[0] - q[0]).hypot(p[1] - q[1])
        };
        let target = after.bond_length();
        for bond in after.bonds.iter().filter(|b| own.contains(&b.begin)) {
            let off = length(bond) / target;
            assert!((0.8..1.2).contains(&off), "bond {}: {off}", bond.id);
        }
        let now = drawn(after);
        let mut followed = 0;
        for (a, b) in now.0.iter().zip(&was.0) {
            let ours = own.contains(&after.bond_by_id(a.0).unwrap().begin);
            followed += usize::from(ours && a != b);
            assert!(ours || a == b, "bond {} is drawn elsewhere", a.0);
        }
        assert!(followed > 0, "the bonds drawn are the tidied ones");
        assert_ne!(now.1, was.1, "and so are the labels");

        app.run(&ctx, ui::Command::Undo);
        assert_eq!(app.docs[app.active].editor.molecule, before);
        assert!(app.docs[app.active].editor.undo_stack.is_empty());
    }

    /// The format section is part of the drawing: the 3D and assembly views have none.
    #[test]
    fn the_format_section_is_only_in_the_drawing() {
        let mut app = app_with_one_untitled();
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        for view in ViewMode::ALL {
            app.view = view;
            on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
            let labels = h.labels();
            for item in [t!("text_format.bold"), t!("format.line_color")] {
                assert_eq!(
                    labels.iter().any(|l| l == item),
                    view.is_drawing(),
                    "{item} in {view:?}"
                );
            }
        }
    }

    /// Each view's toolbar: the drawing's cleanup only in the drawing; in the 3D and assembly
    /// views 全体表示, the style list and the picture button for what they show (greyed out
    /// with nothing to show), and 構造最適化 in the 3D view.
    #[test]
    fn each_view_has_its_own_toolbar() {
        use crate::ui::viewport3d::Style3d;

        let mut app = app_with_one_untitled();
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        let has =
            |h: &ui::appearance::tests::Harness, label: &str| h.labels().iter().any(|l| l == label);
        let (fit, cleanup, optimize, image) = (
            t!("toolbar.fit"),
            t!("toolbar.cleanup"),
            t!("three_d.view.optimize"),
            t!("toolbar.save_image"),
        );

        app.view = ViewMode::TwoD;
        on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
        assert!(has(&h, fit) && has(&h, cleanup));
        assert!(!has(&h, optimize) && !has(&h, image));

        for view in [ViewMode::ThreeD, ViewMode::Assembly] {
            app.view = view;
            on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
            assert!(!has(&h, cleanup), "{view:?}");
            assert_eq!(has(&h, optimize), view.is_3d(), "{view:?}");
            // Nothing to frame or save yet.
            assert!(!h.enabled(fit) && !h.enabled(image), "{view:?}");
        }

        // With a model, the 3D view's controls are on, and its style list sets the style the
        // 3D and the assembly views share.
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        app.view = ViewMode::ThreeD;
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            assert!(h.enabled(fit) && h.enabled(image) && h.enabled(optimize));
            let style = h.value_pos(Style3d::BallAndStick.label());
            h.click_at(style, egui::PointerButton::Primary, &mut *show);
            h.click(Style3d::Wireframe.label(), show);
        });
        assert_eq!(app.view3d.style, Style3d::Wireframe);

        // The assembly view's list shows and sets the same.
        app.run(&egui::Context::default(), Command::CreateAssembly);
        assert_eq!(app.view, ViewMode::Assembly);
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            assert!(h.enabled(fit) && h.enabled(image));
            let style = h.value_pos(Style3d::Wireframe.label());
            h.click_at(style, egui::PointerButton::Primary, &mut *show);
            h.click(Style3d::Spheres.label(), show);
        });
        assert_eq!(app.view3d.style, Style3d::Spheres);
    }

    /// The 3D and assembly toolbars' 輪郭線 checkbox sets the lines of the look shown (the other
    /// looks' stay as they were) for both views, as the assembly panel's does, in every look;
    /// each look comes back with its own, at first as designed. It is greyed out only in the
    /// standard look's wireframe, which draws no atoms to outline.
    #[test]
    fn the_toolbar_s_outline_follows_the_view_the_look_and_the_style() {
        use crate::ui::viewport3d::Style3d;
        use egui::accesskit::Toggled;

        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        let outline = t!("three_d.view.outline");
        let toggled = |on: bool| Some(if on { Toggled::True } else { Toggled::False });
        let with = |kind| ViewLook {
            kind,
            ..ViewLook::STANDARD
        };

        app.view = ViewMode::TwoD;
        on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
        assert!(!h.labels().iter().any(|l| l == outline), "not in 2D");

        app.view = ViewMode::ThreeD;
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            assert_eq!(h.toggled(outline), toggled(false), "the standard look's");
            h.click(outline, show);
        });
        assert!(app.view3d.outlines.get(LookKind::Standard));

        app.view = ViewMode::Assembly;
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            assert_eq!(h.toggled(outline), toggled(true), "the 3D view's");
            h.click(outline, show);
        });
        assert!(!app.view3d.outlines.get(LookKind::Standard), "for both");
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            assert_eq!(h.toggled(outline), toggled(false));
            h.click(outline, show);
        });
        assert!(app.view3d.outlines.get(LookKind::Standard));

        // Each look shows its own checkbox, as designed until changed, and keeps it.
        app.view = ViewMode::ThreeD;
        for kind in LookKind::ALL {
            app.run(&ctx, Command::SetLook3d(with(kind)));
            let before = app.view3d.outlines.get(kind);
            assert_eq!(
                before,
                kind == LookKind::Standard || kind.designed_outline(),
                "{kind:?}"
            );
            on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
                assert_eq!(h.toggled(outline), toggled(before), "{kind:?}");
                h.click(outline, show);
            });
            assert_eq!(app.view3d.outlines.get(kind), !before, "{kind:?}");
        }
        assert_eq!(
            app.view3d.outlines,
            Outlines::from_fn(|kind| kind != LookKind::Standard && !kind.designed_outline())
        );
        for kind in LookKind::ALL {
            app.run(&ctx, Command::SetLook3d(with(kind)));
            let kept = app.view3d.outlines.get(kind);
            on_toolbar(&mut h, &mut app, &mut bars, |h, _| {
                assert_eq!(h.toggled(outline), toggled(kept), "{kind:?} kept");
            });
        }

        // Offered in every look and style but the standard look's wireframe.
        for view in [ViewMode::ThreeD, ViewMode::Assembly] {
            app.view = view;
            for kind in LookKind::ALL {
                for style in Style3d::ALL {
                    app.run(&ctx, Command::SetLook3d(with(kind)));
                    app.run(&ctx, Command::SetStyle3d(style));
                    let before = app.view3d.outlines;
                    let offered = !(kind == LookKind::Standard && style == Style3d::Wireframe);
                    on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
                        assert_eq!(h.enabled(outline), offered, "{view:?} {kind:?} {style:?}");
                        if !offered {
                            h.click(outline, show);
                        }
                    });
                    assert_eq!(app.view3d.outlines, before);
                }
            }
        }
        // The command does nothing to the drawing's view.
        app.view = ViewMode::TwoD;
        let before = app.view3d.outlines;
        app.run(&ctx, Command::SetOutline(true));
        app.run(&ctx, Command::SetOutline(false));
        assert_eq!(app.view3d.outlines, before);
    }

    /// The 3D view's copy is drawn and embedded with the look on screen: its style and its
    /// outline.
    #[test]
    fn the_3d_copy_takes_the_views_style_and_outline() {
        use crate::ui::viewport3d::Style3d;
        let mut app = app_with_one_untitled();
        app.view = ViewMode::ThreeD;
        for (style, kind, outline) in [
            (Style3d::Spheres, LookKind::Standard, true),
            (Style3d::BallAndStick, LookKind::Standard, false),
            (Style3d::Wireframe, LookKind::Paper, false),
            (Style3d::BallAndStick, LookKind::Porcelain, true),
        ] {
            app.view3d.style = style;
            app.view3d.look.kind = kind;
            // The checkbox of the look shown, not another look's.
            app.view3d.outlines = Outlines::from_fn(|k| (k == kind) == outline);
            let look = app.shown_look_3d();
            assert_eq!((look.style, look.outline), (style, outline));
        }
        app.view3d.look.kind = LookKind::Standard;
        // And its look, and whether its background is light (the standard colours follow it).
        let sketch = crate::ui::viewport3d::ViewLook {
            kind: crate::ui::viewport3d::LookKind::Sketch,
            ..crate::ui::viewport3d::ViewLook::STANDARD
        };
        app.view3d.look = sketch;
        let look = app.shown_look_3d();
        assert_eq!(look.look, sketch);
        assert!(look.light_background, "the sketch's paper");
        app.view3d.background = Some([0, 0, 0]);
        assert!(!app.shown_look_3d().light_background, "the colour picked");
        app.view3d.background = None;
        app.view3d.look = crate::ui::viewport3d::ViewLook::STANDARD;
        assert!(!app.shown_look_3d().light_background, "the dark default");
        app.view3d.background = Some([255, 255, 255]);
        assert!(app.shown_look_3d().light_background);
    }

    /// Every view's 全体表示 button says what it fits and that Ctrl+0 does it too.
    #[test]
    fn every_view_s_fit_button_names_ctrl_0() {
        let mut app = app_with_one_untitled();
        let mut h = ui::appearance::tests::Harness::new();
        h.ctx
            .all_styles_mut(|style| style.interaction.tooltip_delay = 0.0);
        let mut bars = Bars::default();
        // Something to fit in each view (the button is greyed out, without its tip, otherwise).
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        app.run(&egui::Context::default(), Command::CreateAssembly);
        for (view, tip) in [
            (ViewMode::TwoD, t!("toolbar.fit_drawing_tip")),
            (ViewMode::ThreeD, t!("toolbar.fit_model_tip")),
            (ViewMode::Assembly, t!("toolbar.fit_model_tip")),
        ] {
            app.view = view;
            on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
                h.hover(t!("toolbar.fit"), &mut *show);
                h.frame(Vec::new(), show);
                let expected = format!("{tip} (Ctrl+0)");
                assert!(h.labels().contains(&expected), "{view:?}: {:?}", h.labels());
            });
        }
    }

    /// The 3D toolbar's 配座を保ったまま2Dへ: greyed out with the reason as its tip, as the right
    /// panel's is (no model, a model not generated from the drawing); offered with what it does
    /// once the model was generated from the drawing, and it then writes the drawing.
    #[test]
    fn the_3d_toolbar_s_to_2d_says_why_it_is_greyed_out() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let mut h = ui::appearance::tests::Harness::new();
        h.ctx
            .all_styles_mut(|style| style.interaction.tooltip_delay = 0.0);
        let mut bars = Bars::default();
        let to_2d = t!("three_d.to_2d.menu");
        let has =
            |h: &ui::appearance::tests::Harness, label: &str| h.labels().iter().any(|l| l == label);
        app.view = ViewMode::ThreeD;

        // No model; then a model not drawn here.
        let mol = &mut app.docs[0].editor.molecule;
        let ids: Vec<u32> = (0..4)
            .map(|k| mol.add_atom("C".to_owned(), [k as f32 * 1.3, (k % 2) as f32 * 0.75], 0))
            .collect();
        for w in ids.windows(2) {
            mol.add_bond(w[0], w[1], chembuider_rs::BondOrder::Single);
        }
        for model in [None, Some(water_model())] {
            if let Some(model) = model {
                let drawing = app.docs[0].editor.molecule.clone();
                app.docs[0].three_d = three_d::Job::with_model(model, &drawing);
            }
            let doc = &app.docs[0];
            let why = three_d::to_2d::availability(&doc.three_d, &doc.editor.molecule)
                .expect_err("not available")
                .to_string();
            assert_eq!(
                app.menu_state().to_2d_refusal.map(|r| r.to_string()),
                Some(why.clone())
            );
            on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
                assert!(!h.enabled(to_2d));
                h.hover(to_2d, &mut *show);
                h.frame(Vec::new(), show);
                assert!(has(h, &why), "{why} in {:?}", h.labels());
                assert!(!has(h, t!("three_d.to_2d.tip")));
            });
        }

        app.run(&ctx, Command::Generate3d);
        while app.docs[0].three_d.is_running() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.poll_3d(&ctx);
        }
        assert_eq!(app.view, ViewMode::ThreeD);
        assert_eq!(app.menu_state().to_2d_refusal, None, "{}", app.status);
        let undo = app.docs[0].editor.undo_stack.len();
        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            assert!(h.enabled(to_2d));
            h.hover(to_2d, &mut *show);
            h.frame(Vec::new(), &mut *show);
            assert!(has(h, t!("three_d.to_2d.tip")), "{:?}", h.labels());
            h.click(to_2d, show);
        });
        assert_eq!(app.view, ViewMode::TwoD);
        assert_eq!(app.docs[0].editor.undo_stack.len(), undo + 1);
    }

    /// `check` the menu bar, drawn as `app` is, with the menu titled `title` open.
    fn with_menu_open(
        app: &OpenDrawApp,
        title: &str,
        check: impl FnOnce(&ui::appearance::tests::Harness),
    ) {
        let mut h = ui::appearance::tests::Harness::new();
        let mut appearance = ui::appearance::Appearance::default();
        let state = app.menu_state();
        let mut out = Vec::new();
        let mut show =
            |ui: &mut egui::Ui| ui::menu::menu_bar(ui, &state, &mut appearance, &mut out);
        h.frame(Vec::new(), &mut show);
        h.click(title, &mut show);
        check(&h);
    }

    /// Whether the menu item labelled `label` (followed by its shortcut, if it has one) is
    /// enabled.
    fn item_enabled(h: &ui::appearance::tests::Harness, label: &str) -> bool {
        let labels = h.labels();
        let full = labels
            .iter()
            .find(|l| *l == label || l.strip_prefix(label).is_some_and(|s| s.starts_with(' ')))
            .unwrap_or_else(|| panic!("no item {label:?} in {labels:?}"));
        h.enabled(full)
    }

    /// In the 3D and assembly views, Save writes what it is given by the file's extension: what
    /// the view shows (the 3D model, the built assembly) as MOL2, XYZ or PDB, which leaves the
    /// document's own file alone; or the document as a package, which becomes its file. Save is
    /// Save in every view, offered with a document.
    #[test]
    fn save_in_the_3d_and_assembly_views_writes_a_structure_file_or_the_package() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        let dir = std::env::temp_dir().join(format!("odc-view-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let drawing_file = dir.join("drawing.cdxml");
        app.docs[0].path = Some(drawing_file.clone());
        app.docs[0].format = Format::Cdxml;
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);

        // 3D: the model in each structure format; the document keeps its file, unsaved.
        app.view = ViewMode::ThreeD;
        for (name, head) in [
            ("w.mol2", "@<TRIPOS>MOLECULE"),
            ("w.xyz", "3"),
            ("w.pdb", ""),
        ] {
            let path = dir.join(name);
            assert!(app.save_in_view_to(path.clone()), "{name}: {}", app.status);
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.trim_start().starts_with(head), "{name}: {text}");
            assert!(text.contains('O'), "{name}: the water's oxygen");
            assert_eq!(app.status, t!("app.status.exported", path = path.display()));
        }
        assert_eq!(app.docs[0].path.as_deref(), Some(drawing_file.as_path()));
        assert!(!drawing_file.exists(), "the drawing is not saved");

        // The assembly view: the built assembly.
        app.run(&ctx, Command::CreateAssembly);
        assert_eq!(app.view, ViewMode::Assembly);
        let pdb = dir.join("a.pdb");
        assert!(app.save_in_view_to(pdb.clone()), "{}", app.status);
        assert!(std::fs::read_to_string(&pdb).unwrap().contains("HETATM"));
        assert!(
            app.status.contains(&pdb.display().to_string()),
            "{}",
            app.status
        );

        // Any other name: the document as a package, which is now its file.
        let state = app.menu_state();
        assert!(state.can_save);
        assert!(app.save_in_view_to(dir.join("saved")));
        let package = dir.join("saved.odchem");
        assert!(package.exists());
        assert_eq!(app.docs[0].path.as_deref(), Some(package.as_path()));
        assert_eq!(app.docs[0].format, Format::Package);
        assert!(!drawing_file.exists(), "the drawing is not saved");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A package document's Save saves the whole document in every view, the assembly view
    /// too (the package holds the assembly): under the document's own label, and its assembly
    /// edits count as unsaved changes.
    #[test]
    fn a_package_s_save_saves_the_document_in_the_assembly_view() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        let dir = std::env::temp_dir().join(format!("odc-package-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("drawing.odchem");
        assert_eq!(app.docs[0].format, Format::Package, "the default format");
        app.docs[0].path = Some(path.clone());
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        app.run(&ctx, Command::CreateAssembly);
        assert_eq!(app.view, ViewMode::Assembly);
        let state = app.menu_state();
        assert!(state.can_save);
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        let bar_save = format!("{} (Ctrl+S)", t!("toolbar.save"));
        on_toolbar(&mut h, &mut app, &mut bars, |h, _| {
            assert!(h.enabled(&bar_save));
        });
        with_menu_open(&app, t!("menu.file.title"), |h| {
            assert!(item_enabled(h, t!("menu.file.save")));
        });

        app.run(&ctx, Command::Save);
        assert!(!app.docs[0].is_dirty(), "{}", app.status);
        let saved = io::package::load(&path).unwrap();
        assert_eq!(saved.assembly, app.docs[0].assembly.design);
        assert_eq!(
            saved.view.unwrap().mode,
            ViewMode::Assembly,
            "the view shown"
        );
        app.docs[0]
            .assembly
            .edit(|d| d.steps.push(assembly::Step::new_ring()));
        assert!(app.docs[0].is_dirty());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Opening a package (from the dialog, the recent files, a drop or the command line, all
    /// through `open_path`) shows it in the view it was saved in, at the zoom and pan it was
    /// saved at, with its 3D model; a view with nothing to show falls back to the drawing.
    #[test]
    fn opening_a_package_restores_its_view() {
        let ctx = egui::Context::default();
        let dir = std::env::temp_dir().join(format!("odc-package-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        app.run(&ctx, Command::CreateAssembly);
        app.docs[0].editor.zoom = 2.0;
        app.docs[0].editor.pan = egui::vec2(10.0, -20.0);
        // Saved with no frame drawn to note the view: Save notes it itself.
        let with_assembly = dir.join("assembly.odchem");
        app.docs[0].path = Some(with_assembly.clone());
        app.run(&ctx, Command::Save);
        app.view = ViewMode::ThreeD;
        let in_3d = dir.join("in 3d.odchem");
        app.docs[0].path = Some(in_3d.clone());
        app.run(&ctx, Command::Save);
        app.docs[0].three_d = three_d::Job::default();
        let no_model = dir.join("no model.odchem");
        app.docs[0].path = Some(no_model.clone());
        app.run(&ctx, Command::Save);

        let mut app = app_with_one_untitled();
        app.view = ViewMode::TwoD;
        app.open_path(&with_assembly);
        assert_eq!(
            app.docs.len(),
            1,
            "replaces the untouched untitled document"
        );
        assert_eq!(app.view, ViewMode::Assembly);
        assert_eq!(app.docs[0].editor.zoom, 2.0);
        assert_eq!(app.docs[0].editor.pan, egui::vec2(10.0, -20.0));
        assert_eq!(app.recent, vec![with_assembly.clone()]);
        assert!(!app.docs[0].is_dirty());
        assert_eq!(app.status, "Opened assembly.odchem");

        // Saved in the 3D view with its model: the model is shown.
        app.open_path(&in_3d);
        assert_eq!(app.docs.len(), 2);
        assert_eq!(app.view, ViewMode::ThreeD);
        assert_eq!(app.docs[1].three_d.model(), Some(&water_model()));
        assert!(!app.docs[1].is_dirty());
        // Saved in the 3D view without one: the drawing is.
        app.open_path(&no_model);
        assert_eq!(app.docs.len(), 3);
        assert_eq!(app.view, ViewMode::TwoD);

        // What is not a package says why.
        let fake = dir.join("fake.odchem");
        std::fs::write(&fake, b"not a zip").unwrap();
        app.open_path(&fake);
        assert_eq!(app.docs.len(), 3);
        assert!(app.status.contains("not a ZIP"), "{}", app.status);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Saving while a scan runs says the file is without it; opening a package whose scan
    /// cannot be read opens the rest and says the scan was left out.
    #[test]
    fn results_left_out_of_a_package_are_said_to_be() {
        let ctx = egui::Context::default();
        let dir =
            std::env::temp_dir().join(format!("odc-app-results-left-out-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        app.docs[0].scan = Some(crate::scan::Run::running_for_test());
        let path = dir.join("scanning.odchem");
        app.docs[0].path = Some(path.clone());
        app.run(&ctx, Command::Save);
        assert!(
            app.status
                .ends_with(t!("io.package.saved_without_running_scan")),
            "{}",
            app.status
        );
        app.docs[0].scan.as_mut().unwrap().cancel();

        // The same file with a scan.json that cannot be read.
        let bytes = std::fs::read(&path).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for i in 0..archive.len() {
            writer.raw_copy_file(archive.by_index(i).unwrap()).unwrap();
        }
        writer
            .start_file(
                io::package::part::SCAN,
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        std::io::Write::write_all(&mut writer, b"{}").unwrap();
        let damaged = dir.join("damaged.odchem");
        std::fs::write(&damaged, writer.finish().unwrap().into_inner()).unwrap();
        let mut app = app_with_one_untitled();
        app.open_path(&damaged);
        assert_eq!(app.docs.len(), 1);
        assert!(app.docs[0].scan.is_none());
        assert!(
            app.status.starts_with("Opened damaged.odchem"),
            "{}",
            app.status
        );
        assert!(app.status.contains("parameter scan"), "{}", app.status);
        assert!(
            app.status.contains(io::package::part::SCAN),
            "{}",
            app.status
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The menu items that act on the drawing (Paste, the 構造, 書式 and 反応 menus' items and
    /// the tools they pick) are greyed out in the 3D and assembly views, where each one is a
    /// no-op: the hidden drawing, its selection, history and tool stay as they were. Copy
    /// copies the 3D view in the 3D view, and is greyed out in the assembly view; the 3D menu,
    /// files and export stay.
    #[test]
    fn the_drawing_s_menu_items_are_greyed_out_and_ignored_outside_it() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let [c1, c2, ..] = draw_two_molecules(&mut app);
        // Two atoms with one bond leaving them: something to turn and to flip.
        app.docs[0].editor.selected_atoms.extend([c1, c2]);
        let drawing_items = [
            (t!("menu.edit.title"), vec![t!("menu.edit.paste")]),
            (
                t!("menu.structure.title"),
                vec![
                    t!("menu.structure.cleanup"),
                    t!("menu.structure.copy_iupac"),
                    t!("menu.structure.insert_iupac"),
                    t!("menu.structure.rotate"),
                    t!("menu.structure.flip"),
                    t!("menu.structure.rotate_3d"),
                    t!("menu.structure.bracket_sru"),
                    t!("menu.structure.bracket_kind"),
                    t!("menu.structure.layout"),
                ],
            ),
            (
                t!("menu.format.title"),
                vec![
                    t!("format.line_color"),
                    t!("format.line_width"),
                    t!("format.text_color"),
                    t!("format.shadow"),
                ],
            ),
            (
                t!("menu.reaction.title"),
                vec![
                    t!("menu.reaction.add_arrow"),
                    t!("menu.reaction.add_equilibrium_arrow"),
                    t!("menu.reaction.conditions_text"),
                    t!("menu.reaction.add_curly_arrow"),
                    t!("menu.reaction.add_fishhook_arrow"),
                    t!("menu.reaction.flip_curly_arrow"),
                    t!("menu.reaction.reset_curly_arrow"),
                    t!("menu.reaction.apply_mechanism"),
                    t!("menu.reaction.suggest_mechanism"),
                    t!("menu.reaction.arrange_scheme"),
                    t!("menu.reaction.insert_table"),
                ],
            ),
        ];
        let kept = [
            (
                t!("menu.file.title"),
                vec![
                    t!("menu.file.new"),
                    t!("menu.file.save_as"),
                    t!("menu.file.export"),
                ],
            ),
            (
                "3D",
                vec![
                    t!("menu.three_d.generate"),
                    t!("menu.three_d.parameter_scan"),
                    t!("menu.three_d.conformer_search"),
                    t!("menu.three_d.create_assembly"),
                ],
            ),
        ];
        for view in ViewMode::ALL {
            app.view = view;
            for (menu, items) in &drawing_items {
                with_menu_open(&app, menu, |h| {
                    for item in items {
                        assert_eq!(
                            item_enabled(h, item),
                            view.is_drawing(),
                            "{item} in {view:?}"
                        );
                    }
                });
            }
            for (menu, items) in &kept {
                with_menu_open(&app, menu, |h| {
                    for item in items {
                        assert!(item_enabled(h, item), "{item} in {view:?}");
                    }
                });
            }
            // Copy copies the view shown, never the hidden drawing: the 3D and assembly views
            // show nothing here.
            with_menu_open(&app, t!("menu.edit.title"), |h| {
                let copy = t!("menu.edit.copy");
                assert_eq!(item_enabled(h, copy), view.is_drawing(), "{view:?}");
            });
        }

        let snapshot = |app: &OpenDrawApp| {
            let editor = &app.docs[0].editor;
            (
                editor.molecule.clone(),
                editor.selected_atoms.clone(),
                editor.undo_stack.len(),
                editor.tool.clone(),
                editor.is_cleaning(),
                app.status.clone(),
            )
        };
        let before = snapshot(&app);
        for view in [ViewMode::ThreeD, ViewMode::Assembly] {
            app.view = view;
            for command in ui::menu::tests::drawing_commands() {
                app.run(&ctx, command.clone());
                assert!(snapshot(&app) == before, "{command:?} in {view:?}");
                assert_eq!(app.view, view);
            }
        }
    }

    /// The drawing's shortcuts and commands do not reach the hidden drawing from the 3D or
    /// assembly view: Ctrl+K (cleanup) is the editor's, read on its canvas, which only the
    /// drawing shows, and a cleanup command from there is ignored; Ctrl+0 frames the model
    /// there instead of fitting the drawing.
    #[test]
    fn drawing_shortcuts_do_not_act_outside_the_drawing() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        for view in ViewMode::ALL {
            let mut out = Vec::new();
            let input = egui::RawInput {
                events: vec![key(egui::Key::K), key(egui::Key::Num0)],
                ..Default::default()
            };
            let mut output =
                ctx.run_ui(input, |_| crate::input::take_app_keys(&ctx, view, &mut out));
            output.textures_delta.clear();
            let expected = if view.is_drawing() {
                // The editor's own, on its canvas.
                vec![]
            } else {
                vec![Command::FitView]
            };
            assert_eq!(out, expected, "{view:?}");
        }

        let before = app.docs[0].editor.molecule.clone();
        for view in [ViewMode::ThreeD, ViewMode::Assembly] {
            app.view = view;
            app.run(&ctx, Command::ToggleCleanup);
            app.run(&ctx, Command::FitView);
            assert!(!app.docs[0].editor.is_cleaning(), "{view:?}");
            assert!(!app.menu_state().can_fit, "nothing shown in {view:?}");
        }
        assert_eq!(app.docs[0].editor.molecule, before);
        app.view = ViewMode::TwoD;
        app.run(&ctx, Command::ToggleCleanup);
        assert!(app.docs[0].editor.is_cleaning());
        app.run(&ctx, Command::ToggleCleanup);
    }

    /// Undo and redo in the 3D view act on the model's hand edits, not on the drawing behind it.
    #[test]
    fn undo_in_the_3d_view_undoes_the_model_s_edit() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        app.docs[0].editor.push_undo();
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        app.view = ViewMode::ThreeD;
        assert!(
            !app.menu_state().can_undo,
            "the drawing's undo is not the 3D view's"
        );

        // Move the oxygen, as a drag in the viewer does.
        let (model, edit3d) = app.docs[0].three_d.model_and_edit().unwrap();
        let mut coords = three_d::edit::coords(model);
        coords[0] = [0.0, 0.0, 1.0];
        edit3d.apply(model, coords, "move");
        let oxygen = |app: &OpenDrawApp| app.docs[0].three_d.model().unwrap().atoms[0].pos;
        assert_eq!(oxygen(&app), [0.0, 0.0, 1.0]);
        assert!(app.menu_state().can_undo);
        // The toolbar's undo names the edit it takes back.
        assert!(
            app.menu_state()
                .undo_tip
                .is_some_and(|tip| tip.contains("move")),
            "{:?}",
            app.menu_state().undo_tip
        );
        assert_eq!(app.menu_state().redo_tip, None);

        app.run(&ctx, Command::Undo);
        assert_eq!(oxygen(&app), [0.0, 0.0, 0.0]);
        assert_eq!(app.menu_state().undo_tip, None);
        assert!(
            app.menu_state()
                .redo_tip
                .is_some_and(|tip| tip.contains("move")),
            "{:?}",
            app.menu_state().redo_tip
        );
        // The drawing's undo and redo keep their plain tips.
        app.view = ViewMode::TwoD;
        assert_eq!(app.menu_state().redo_tip, None);
        app.view = ViewMode::ThreeD;
        assert_eq!(app.docs[0].editor.molecule, drawing);
        assert_eq!(
            app.docs[0].editor.undo_stack.len(),
            1,
            "the drawing's history"
        );
        assert!(app.menu_state().can_redo);
        app.run(&ctx, Command::Redo);
        assert_eq!(oxygen(&app), [0.0, 0.0, 1.0]);
    }

    /// In a narrow window the groups that do not fit go into "…", and work from there.
    #[test]
    fn a_narrow_toolbar_folds_the_format_items_into_more() {
        use ui::format_bar::Value;

        let mut app = app_with_one_untitled();
        let (.., text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        app.docs[0].editor.selected_objects = [text].into();
        let mut bars = Bars::default();

        let mut wide = ui::appearance::tests::Harness::new();
        wide.size = egui::vec2(2400.0, 900.0);
        on_toolbar(&mut wide, &mut app, &mut bars, |_, _| {});
        let labels = wide.labels();
        assert!(!labels.iter().any(|l| l == t!("format_bar.more")));
        for item in [t!("text_format.bold"), t!("format.shadow")] {
            assert!(labels.iter().any(|l| l == item), "{item}: {labels:?}");
        }

        let mut h = ui::appearance::tests::Harness::new();
        h.size = egui::vec2(720.0, 900.0);
        on_toolbar(&mut h, &mut app, &mut bars, |_, _| {});
        let labels = h.labels();
        assert!(labels.iter().any(|l| l == t!("format_bar.more")));
        assert!(!labels.iter().any(|l| l == t!("text_format.bold")));

        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            h.click(t!("format_bar.more"), &mut *show);
            h.click(t!("text_format.bold"), show);
        });
        assert_eq!(text_summary(&app).bold, Value::Same(true));

        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            h.click(t!("format_bar.more"), &mut *show);
            let size = t!("format_bar.size", size = t!("text_format.size_default"));
            h.hover(&size, &mut *show);
            h.click("12 pt", show);
        });
        assert_eq!(text_summary(&app).size, Value::Same(Some(12.0)));

        on_toolbar(&mut h, &mut app, &mut bars, |h, show| {
            h.click(t!("format_bar.more"), &mut *show);
            h.hover(t!("format.text_color"), &mut *show);
            h.click("#2563EB", show);
        });
        let mol = &app.docs[0].editor.molecule;
        let color = mol.objects.iter().find_map(|o| o.as_text()).unwrap().color;
        assert_eq!(color, Some(ui::appearance::Appearance::default().text.rgba));
    }

    /// In a narrow window the buttons with a label show the icon alone, from the last on, so
    /// that the toolbar ends before the language button; they keep their names and work.
    #[test]
    fn a_narrow_toolbar_takes_labels_off_its_buttons() {
        let mut app = app_with_one_untitled();
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        let language = |h: &ui::appearance::tests::Harness| {
            let start = t!("language.tooltip");
            let labels = h.labels();
            let globe = labels.iter().find(|l| l.starts_with(start)).unwrap();
            h.pos(globe).x
        };
        let half = 16.0;

        // The smallest window (see main.rs) for the drawing, the default one for the 3D view.
        for (view, width, last) in [
            (ViewMode::TwoD, 640.0, t!("format_bar.more")),
            (ViewMode::ThreeD, 1280.0, t!("toolbar.save_image")),
        ] {
            app.view = view;
            let mut h = ui::appearance::tests::Harness::new();
            h.size = egui::vec2(width, 900.0);
            on_toolbar(&mut h, &mut app, &mut Bars::default(), |_, _| {});
            assert!(h.pos(last).x + half <= language(&h) - half, "{view:?}");
            // The first keeps its label.
            assert!(h.labels().iter().any(|l| l == t!("toolbar.fit")));
        }

        app.view = ViewMode::TwoD;
        app.docs[0].editor.molecule = Default::default();
        ui::appearance::tests::phenol(&mut app.docs[0].editor);
        let mut h = ui::appearance::tests::Harness::new();
        h.size = egui::vec2(640.0, 900.0);
        on_toolbar(&mut h, &mut app, &mut Bars::default(), |h, show| {
            h.click(t!("toolbar.cleanup"), show)
        });
        assert!(app.menu_state().cleaning);
    }

    /// `act` on the top of the window and the drawing as `ui` draws them: the toolbar, then
    /// [`after_bars`], then the canvas, each frame's commands run after it.
    fn on_window(
        h: &mut ui::appearance::tests::Harness,
        app: &mut OpenDrawApp,
        bars: &mut Bars,
        act: impl FnOnce(&mut ui::appearance::tests::Harness, &mut dyn FnMut(&mut egui::Ui)),
    ) {
        let mut context_atom = None;
        let mut show = |ui: &mut egui::Ui| {
            let ctx = ui.ctx().clone();
            let mut out = Vec::new();
            let popup_was_open = egui::Popup::is_any_open(&ctx);
            let state = app.menu_state();
            let format =
                ui::menu::toolbar(ui, &state, &mut bars.text, &mut bars.appearance, &mut out);
            after_bars(
                &ctx,
                app.docs.get_mut(0).map(|d| &mut d.editor),
                format,
                popup_was_open,
            );
            editor_canvas(
                ui,
                &mut app.docs[0],
                &mut context_atom,
                &mut bars.appearance,
                &mut out,
            );
            for command in out {
                app.run(&ctx, command);
            }
        };
        // Twice, so the format section has measured its groups.
        h.frame(Vec::new(), &mut show);
        h.frame(Vec::new(), &mut show);
        act(h, &mut show);
    }

    /// Press and release `key`.
    fn press(
        h: &mut ui::appearance::tests::Harness,
        key: egui::Key,
        show: &mut dyn FnMut(&mut egui::Ui),
    ) {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        h.frame(vec![event(true)], &mut *show);
        h.frame(vec![event(false)], &mut *show);
        h.frame(Vec::new(), show);
    }

    /// An app with phenol's caption open in its text box, `typed` typed over "phenol".
    fn typing(typed: &str) -> (OpenDrawApp, u32) {
        let mut app = app_with_one_untitled();
        let (.., text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        type_into(&mut app, text, typed);
        (app, text)
    }

    fn type_into(app: &mut OpenDrawApp, text: u32, typed: &str) {
        let editor = &mut app.docs[0].editor;
        assert!(editor.edit_text(text));
        editor.text_edit.as_mut().unwrap().text = typed.to_owned();
    }

    /// What the open text box holds.
    fn open_box(app: &OpenDrawApp) -> Option<&str> {
        app.docs[0]
            .editor
            .text_edit
            .as_ref()
            .map(|e| e.text.as_str())
    }

    fn page_text(app: &OpenDrawApp, id: u32) -> String {
        let mol = &app.docs[0].editor.molecule;
        mol.object_by_id(id)
            .unwrap()
            .as_text()
            .unwrap()
            .text
            .clone()
    }

    /// The toolbar's format section is part of typing a text: bold applies to the open box,
    /// which stays open.
    #[test]
    fn the_format_section_formats_the_open_text_box() {
        use ui::format_bar::Value;

        let (mut app, _) = typing("THF");
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        on_window(&mut h, &mut app, &mut bars, |h, show| {
            h.click(t!("text_format.bold"), show)
        });
        assert!(open_box(&app).is_some(), "the text box stays open");
        assert!(open_box(&app).unwrap().contains("THF"));
        assert_eq!(text_summary(&app).bold, Value::Same(true));
    }

    /// The rest of the toolbar ends the text box, keeping what was typed: Save writes it.
    #[test]
    fn saving_from_the_toolbar_keeps_the_text_being_typed() {
        let (mut app, text) = typing("Typed THF");
        let dir = std::env::temp_dir().join(format!("odc-typed-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("typed.cdxml");
        app.docs[0].path = Some(path.clone());
        app.docs[0].format = Format::Cdxml;
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        let save = format!("{} (Ctrl+S)", t!("toolbar.save"));
        on_window(&mut h, &mut app, &mut bars, |h, show| h.click(&save, show));
        assert_eq!(open_box(&app), None);
        assert_eq!(page_text(&app, text), "Typed THF");
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("Typed THF"), "{saved}");
        assert!(!app.docs[0].is_dirty());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A command that does not format, such as Ctrl+S's, ends the text box first too.
    #[test]
    fn saving_while_typing_keeps_the_text() {
        let (mut app, text) = typing("Typed THF");
        let dir = std::env::temp_dir().join(format!("odc-typed-ctrl-s-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("typed.cdxml");
        app.docs[0].path = Some(path.clone());
        app.docs[0].format = Format::Cdxml;
        app.run(&egui::Context::default(), Command::Save);
        assert_eq!(open_box(&app), None);
        assert_eq!(page_text(&app, text), "Typed THF");
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("Typed THF")
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Undo from the toolbar while typing takes back exactly the typing, which redo brings
    /// back; the step before it stays.
    #[test]
    fn undoing_from_the_toolbar_takes_back_only_the_typing() {
        let mut app = app_with_one_untitled();
        let (.., text) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        // The step before the typing: the caption made bold.
        app.docs[0].editor.selected_objects = [text].into();
        let ctx = egui::Context::default();
        app.run(
            &ctx,
            Command::TextFormat(chembuider_rs::widget::text_format::FormatChange::Bold(true)),
        );
        let bold = page_text(&app, text);
        assert_eq!(app.docs[0].editor.undo_stack.len(), 1);
        type_into(&mut app, text, "Typed THF");

        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        let undo = format!("{} (Ctrl+Z)", t!("toolbar.undo"));
        on_window(&mut h, &mut app, &mut bars, |h, show| h.click(&undo, show));
        assert_eq!(open_box(&app), None);
        assert_eq!(page_text(&app, text), bold, "the step before stays");
        assert_eq!(app.docs[0].editor.undo_stack.len(), 1);
        app.run(&ctx, Command::Redo);
        assert_eq!(page_text(&app, text), "Typed THF");
    }

    /// Escape in the size list closes the list, not the text box.
    #[test]
    fn escape_in_the_size_list_keeps_the_text_box() {
        let (mut app, _) = typing("Typed THF");
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        on_window(&mut h, &mut app, &mut bars, |h, show| {
            let size = h.value_pos(t!("text_format.size_default"));
            h.click_at(size, egui::PointerButton::Primary, &mut *show);
            h.hint_pos(t!("format_bar.size_input"));
            press(h, egui::Key::Escape, show);
        });
        assert_eq!(open_box(&app), Some("Typed THF"));
        assert!(!egui::Popup::is_any_open(&h.ctx));
    }

    /// A size typed into the size list with Enter applies to the open text box, which stays
    /// open.
    #[test]
    fn a_size_typed_while_typing_applies_to_the_text_box() {
        use ui::format_bar::Value;

        let (mut app, _) = typing("Typed THF");
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        on_window(&mut h, &mut app, &mut bars, |h, show| {
            let size = h.value_pos(t!("text_format.size_default"));
            h.click_at(size, egui::PointerButton::Primary, &mut *show);
            let input = h.hint_pos(t!("format_bar.size_input"));
            h.click_at(input, egui::PointerButton::Primary, &mut *show);
            h.type_text("13.5", show);
        });
        assert!(open_box(&app).is_some(), "the text box stays open");
        assert!(open_box(&app).unwrap().contains("Typed THF"));
        assert_eq!(text_summary(&app).size, Value::Same(Some(13.5)));
    }

    /// The eyedropper in the line colour list: the next click on the canvas takes the colour of
    /// the label under it for the selected bonds, as one undo step, and neither draws nor
    /// selects anything; the list stays open and the eyedropper is done.
    #[test]
    fn the_eyedropper_picks_a_colour_from_the_canvas() {
        let mut app = app_with_one_untitled();
        let (ring, o, _) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        let purple = [147, 51, 234, 255];
        app.docs[0].editor.molecule.atom_by_id_mut(o).unwrap().color = Some(purple);
        app.docs[0].editor.selected_atoms = ring.iter().copied().collect();
        let atoms = app.docs[0].editor.molecule.atoms.len();
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        on_window(&mut h, &mut app, &mut bars, |_, _| {});
        let label = app.docs[0].editor.label_rects()[&o].center();
        on_window(&mut h, &mut app, &mut bars, |h, show| {
            h.click(t!("format.line_color"), &mut *show);
            h.click(t!("format.eyedropper"), &mut *show);
            h.click_at(label, egui::PointerButton::Primary, &mut *show);
            // Still open.
            h.pos(t!("format.eyedropper"));
        });
        let editor = &app.docs[0].editor;
        let ring_bonds: Vec<_> = editor
            .molecule
            .bonds
            .iter()
            .filter(|b| ring.contains(&b.begin) && ring.contains(&b.end))
            .map(|b| b.color)
            .collect();
        assert!(
            ring_bonds.iter().all(|c| *c == Some(purple)),
            "{ring_bonds:?}"
        );
        assert_eq!(editor.undo_stack.len(), 1);
        assert_eq!(editor.molecule.atoms.len(), atoms, "nothing drawn");
        assert_eq!(editor.selected_atoms.len(), ring.len(), "nothing selected");
        assert_eq!(bars.appearance.line.rgba, purple);
        assert!(!bars.appearance.picking());
    }

    /// The toolbar's colour list opens on the selected bonds' colour.
    #[test]
    fn the_toolbar_s_colour_list_opens_on_the_selection_s_colour() {
        let mut app = app_with_one_untitled();
        let (ring, ..) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        let green = [22, 163, 74, 255];
        for bond in app.docs[0].editor.molecule.bonds.iter_mut() {
            bond.color = Some(green);
        }
        app.docs[0].editor.selected_atoms = ring.iter().copied().collect();
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        on_window(&mut h, &mut app, &mut bars, |h, show| {
            h.click(t!("format.line_color"), &mut *show);
            h.frame(Vec::new(), &mut *show);
        });
        assert_eq!(bars.appearance.line.rgba, green);
        assert!(
            app.docs[0].editor.undo_stack.is_empty(),
            "opening changes nothing"
        );
    }

    /// A drag on the shadow's opacity changes the shadow of the selected structure as it goes,
    /// as one undo step.
    #[test]
    fn a_drag_in_the_shadow_list_is_one_undo_step() {
        let mut app = app_with_one_untitled();
        let (ring, ..) = ui::appearance::tests::phenol(&mut app.docs[0].editor);
        app.docs[0].editor.selected_atoms = ring.iter().copied().collect();
        let before = app.docs[0].editor.molecule.clone();
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        on_window(&mut h, &mut app, &mut bars, |h, show| {
            h.click(t!("format.shadow"), &mut *show);
            let at = h.pos(t!("format.shadow_opacity"));
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            h.frame(vec![egui::Event::PointerMoved(at)], &mut *show);
            h.frame(vec![button(at, true)], &mut *show);
            for dx in [-20.0, -30.0, -40.0, -45.0] {
                let to = at + egui::vec2(dx, 0.0);
                h.frame(vec![egui::Event::PointerMoved(to)], &mut *show);
            }
            h.frame(vec![button(at + egui::vec2(-45.0, 0.0), false)], &mut *show);
            h.frame(Vec::new(), &mut *show);
        });
        let editor = &mut app.docs[0].editor;
        let shadow = editor.molecule.shadow_of(ring[0]).expect("a shadow");
        assert!(
            shadow.color[3] < chembuider_rs::molecule::Shadow::default().color[3],
            "{shadow:?}"
        );
        assert_eq!(editor.undo_stack.len(), 1, "one drag, one undo step");
        assert!(editor.undo());
        assert_eq!(editor.molecule, before);
    }

    /// Escape in a colour list, the shadow list and the "…" menu closes it, not the text box.
    #[test]
    fn escape_in_the_toolbar_s_menus_keeps_the_text_box() {
        let (mut app, text) = typing("Typed THF");
        let mut h = ui::appearance::tests::Harness::new();
        let mut bars = Bars::default();
        // The caption selected too, so that it has a colour to change.
        app.docs[0].editor.selected_objects = [text].into();
        for (button, inside) in [
            (t!("format.text_color"), t!("format.default_color")),
            (t!("format.shadow"), t!("format.shadow_on")),
        ] {
            on_window(&mut h, &mut app, &mut bars, |h, show| {
                h.click(button, &mut *show);
                h.pos(inside);
                press(h, egui::Key::Escape, show);
            });
            assert_eq!(open_box(&app), Some("Typed THF"), "{button}");
            assert!(!egui::Popup::is_any_open(&h.ctx));
        }

        let mut narrow = ui::appearance::tests::Harness::new();
        narrow.size = egui::vec2(720.0, 900.0);
        on_window(&mut narrow, &mut app, &mut bars, |h, show| {
            h.click(t!("format_bar.more"), &mut *show);
            h.pos(t!("text_format.bold"));
            press(h, egui::Key::Escape, show);
        });
        assert_eq!(open_box(&app), Some("Typed THF"));
        assert!(!egui::Popup::is_any_open(&narrow.ctx));
    }

    /// The whole window, a frame at a time, as eframe runs it (without a GPU: the 3D and
    /// assembly viewers show why they cannot draw).
    struct Window {
        h: ui::appearance::tests::Harness,
        app: OpenDrawApp,
        frame: eframe::Frame,
    }

    impl Window {
        fn new(app: OpenDrawApp) -> Self {
            Self::on(egui::os::OperatingSystem::Nix, app)
        }

        /// The window as `os` has it.
        fn on(os: egui::os::OperatingSystem, app: OpenDrawApp) -> Self {
            let mut window = Self {
                h: ui::appearance::tests::Harness::new(),
                app,
                frame: eframe::Frame::_new_kittest(),
            };
            window.h.ctx.set_os(os);
            window.app.prepare_context(&window.h.ctx);
            window.frame(Vec::new());
            window.frame(Vec::new());
            window
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let (app, frame) = (&mut self.app, &mut self.frame);
            self.h.frame(events, |ui| eframe::App::ui(app, ui, frame));
        }

        /// Press and release `key` with `modifiers`.
        fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
            let event = |pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            };
            self.frame(vec![egui::Event::ModifiersChanged(modifiers), event(true)]);
            self.frame(vec![
                event(false),
                egui::Event::ModifiersChanged(Default::default()),
            ]);
            self.frame(Vec::new());
        }

        /// Drag with the left button from `from` to `to`, `modifiers` held.
        fn drag(&mut self, from: egui::Pos2, to: egui::Pos2, modifiers: egui::Modifiers) {
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            };
            let held = egui::Event::ModifiersChanged(modifiers);
            self.frame(vec![held.clone(), egui::Event::PointerMoved(from)]);
            self.frame(vec![held.clone(), button(from, true)]);
            for step in 1..=8 {
                let at = from + (to - from) * (step as f32 / 8.0);
                self.frame(vec![held.clone(), egui::Event::PointerMoved(at)]);
            }
            self.frame(vec![held, button(to, false)]);
            self.frame(vec![egui::Event::ModifiersChanged(Default::default())]);
            self.frame(Vec::new());
        }

        /// Click the widget labelled `label`.
        fn click(&mut self, label: &str) {
            let (app, frame) = (&mut self.app, &mut self.frame);
            self.h.click(label, |ui| eframe::App::ui(app, ui, frame));
        }

        /// Click the right button at `at`.
        fn right_click(&mut self, at: egui::Pos2) {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
            self.frame(Vec::new());
        }
    }

    /// Run frames of `w` until its document's 3D work is done.
    fn finish_3d(w: &mut Window) {
        while w.app.docs[0].three_d.is_running() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            w.frame(Vec::new());
        }
        // The frame that collects the result.
        w.frame(Vec::new());
    }

    /// 2D の変更を 3D に: switching to the 3D view regenerates a model the drawing has changed
    /// since, as "Regenerate from 2D" does — not while the drawing is shown, and not again
    /// after that regeneration is undone, until the drawing changes further. The button still
    /// regenerates on demand.
    #[test]
    fn showing_the_3d_view_regenerates_a_model_the_drawing_changed_since() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let [c1, c2, o, ..] = draw_two_molecules(&mut app);
        app.docs[0].three_d.force_field = three_d::ForceField::Uff;
        app.run(&ctx, Command::Generate3d);
        let mut w = Window::new(app);
        finish_3d(&mut w);
        let first = w.app.docs[0].three_d.model().expect("generated").clone();
        let stale = |w: &Window| {
            let doc = &w.app.docs[0];
            doc.three_d.is_stale(&doc.editor.molecule)
        };
        assert!(!stale(&w));
        // A segment of the ethanol, to see carried over.
        w.app.docs[0].three_d.edit.selected = [0, 1, 2].into();
        w.app.run(
            &ctx,
            Command::Segments(three_d::segments::Action::FromSelection),
        );

        // The view switch's commands, as the toolbar and the View menu give them.
        w.app.run(&ctx, Command::SetView(ViewMode::TwoD));
        w.frame(Vec::new());
        let mol = &mut w.app.docs[0].editor.molecule;
        let cl = mol.add_atom("Cl".to_owned(), [3.0, 2.0], 0);
        mol.add_bond(o, cl, chembuider_rs::BondOrder::Single);
        for _ in 0..3 {
            w.frame(Vec::new());
        }
        assert!(stale(&w), "not regenerated while the drawing is shown");
        assert!(!w.app.docs[0].three_d.is_running());

        w.app.run(&ctx, Command::SetView(ViewMode::ThreeD));
        w.frame(Vec::new());
        assert!(w.app.docs[0].three_d.is_running() || !stale(&w));
        finish_3d(&mut w);
        assert!(!stale(&w), "{}", w.app.status);
        let doc = &w.app.docs[0];
        let model = doc.three_d.model().unwrap();
        assert_ne!(model.formula, first.formula);
        assert_eq!(
            doc.three_d.edit.undo_label(),
            Some(t!("three_d.job.undo_generate"))
        );
        let segments = &doc.three_d.edit.segments;
        assert_eq!(segments.list.len(), 1, "carried over");
        let report = t!(
            "three_d.job.carried",
            kept = tn!("three_d.job.carry_segments", 1)
        );
        assert!(w.app.status.ends_with(&report), "{}", w.app.status);
        assert_eq!(doc.three_d.edit.report, Some((report, false)));
        let drawn = doc.three_d.drawing_atoms().unwrap();
        for id in [c1, c2, o] {
            let atom = drawn.iter().position(|&d| d == Some(id)).unwrap();
            assert!(segments.of(atom).is_some(), "drawing atom {id}");
        }

        // Undone in 3D: the old model stays, stale, frame after frame.
        let (model, edit3d) = w.app.docs[0].three_d.model_and_edit().unwrap();
        edit3d.undo(model);
        assert_eq!(w.app.docs[0].three_d.model(), Some(&first));
        for _ in 0..3 {
            w.frame(Vec::new());
        }
        assert!(stale(&w));
        assert!(!w.app.docs[0].three_d.is_running());
        assert_eq!(w.app.docs[0].three_d.model(), Some(&first));

        // The button regenerates on demand.
        w.app.view3d.tab = ui::view3d::Tab3d::Model;
        w.frame(Vec::new());
        w.click(t!("three_d.view.regenerate"));
        finish_3d(&mut w);
        assert!(!stale(&w));
        let (model, edit3d) = w.app.docs[0].three_d.model_and_edit().unwrap();
        edit3d.undo(model);
        w.frame(Vec::new());
        assert!(stale(&w), "undone again");

        // Edited further: regenerated again.
        let mol = &mut w.app.docs[0].editor.molecule;
        mol.atom_by_id_mut(cl).unwrap().element = "Br".to_owned();
        w.frame(Vec::new());
        finish_3d(&mut w);
        assert!(!stale(&w));
        assert!(
            w.app.docs[0]
                .three_d
                .model()
                .unwrap()
                .formula
                .contains("Br")
        );
    }

    /// While the 3D model is generated or optimised, the button (and the 3D menu's item) that
    /// started it cancels it, as wide as before; the other one stays greyed out. The second
    /// click of a double click does not cancel what the first started.
    #[test]
    fn the_button_that_starts_3d_work_cancels_it_while_it_runs() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        app.docs[0].three_d.force_field = three_d::ForceField::Uff;
        app.run(&ctx, Command::Generate3d);
        let mut w = Window::new(app);
        finish_3d(&mut w);
        let before = w.app.docs[0].three_d.model().expect("generated").clone();
        let (regenerate, optimize, cancel) = (
            t!("three_d.view.regenerate"),
            t!("three_d.view.optimize"),
            t!("common.cancel"),
        );
        w.app.view3d.tab = ui::view3d::Tab3d::Model;
        w.frame(Vec::new());
        w.frame(Vec::new());
        let has = |w: &Window, label: &str| w.h.labels().iter().any(|l| l == label);
        assert!(!has(&w, cancel) && w.h.enabled(regenerate) && w.h.enabled(optimize));

        // The third time the drawing has changed since, which the panel says in the same row.
        for (stale, task, own, other) in [
            (false, three_d::Task::Generate, regenerate, optimize),
            (false, three_d::Task::Optimize, optimize, regenerate),
            (true, three_d::Task::Optimize, optimize, regenerate),
        ] {
            if stale {
                // Cancelled with the drawing as it is now, it is not regenerated by itself.
                w.app.docs[0].three_d.run_for_test(three_d::Task::Generate);
                draw_two_molecules(&mut w.app);
                w.frame(Vec::new());
                w.click(cancel);
                w.frame(Vec::new());
                assert!(has(&w, t!("three_d.view.stale")));
            }
            // Two atoms picked, which the panel names and measures above its tabs.
            w.app.docs[0].three_d.edit.picked = vec![0, 1];
            w.frame(Vec::new());
            w.frame(Vec::new());
            let (place, beside) = (w.h.pos(own), w.h.pos(other));
            let last = w.h.pos(t!("toolbar.save_image"));
            // Running until it is cancelled.
            w.app.docs[0].three_d.run_for_test(task);
            w.frame(Vec::new());
            assert!(!has(&w, own) && !w.h.enabled(other), "{task:?}");
            assert!(w.h.enabled(cancel), "{task:?}");
            assert_eq!(w.h.pos(cancel), place, "{task:?}: in the same place");
            assert_eq!(w.h.pos(other), beside, "{task:?}: the other stays put");
            assert_eq!(w.h.pos(t!("toolbar.save_image")), last, "{task:?}");
            let menu_item = match task {
                three_d::Task::Generate => t!("menu.three_d.optimize"),
                three_d::Task::Optimize => t!("menu.three_d.generate"),
            };
            with_menu_open(&w.app, "3D", |h| {
                assert!(item_enabled(h, cancel) && !item_enabled(h, menu_item));
            });
            // The commands that start work do nothing meanwhile.
            w.app.run(&ctx, Command::Generate3d);
            w.app.run(&ctx, Command::Optimize3d);
            assert_eq!(w.app.docs[0].three_d.task(), Some(task));

            w.click(cancel);
            let doc = &w.app.docs[0];
            assert!(!doc.three_d.is_running(), "{task:?}");
            assert_eq!(doc.three_d.model(), Some(&before));
            assert_eq!(w.app.status, t!("three_d.job.cancelled"));
            w.frame(Vec::new());
            assert!(!has(&w, cancel) && w.h.enabled(own) && w.h.enabled(other));
        }
    }

    /// Clean up and what follows it on the toolbar stay put while it runs, though it says more.
    #[test]
    fn the_toolbar_does_not_move_while_cleaning_up() {
        use chembuider_rs::molecule::cleanup::{CleanupEngine, CleanupJob, CleanupRun};
        /// A cleanup that runs until it is stopped, however fast the machine.
        #[derive(Default)]
        struct Endless(std::sync::atomic::AtomicBool);
        impl CleanupEngine for Endless {
            fn start(&self, _: &chembuider_rs::Molecule) -> CleanupJob {
                CleanupJob::from_run(Endless::default())
            }
        }
        impl CleanupRun for Endless {
            fn cancel(&self) {
                self.0.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            fn is_done(&self) -> bool {
                self.0.load(std::sync::atomic::Ordering::Relaxed)
            }
            fn latest(&self) -> Vec<(u32, [f32; 2])> {
                Vec::new()
            }
            fn join(self: Box<Self>) {}
        }
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        app.docs[0].editor.set_cleanup_engine(Endless::default());
        let mut w = Window::new(app);
        w.frame(Vec::new());
        w.frame(Vec::new());
        let after = |w: &Window| w.h.pos(t!("text_format.bold"));
        let was = (w.h.pos(t!("toolbar.cleanup")), after(&w));
        w.click(t!("toolbar.cleanup"));
        assert!(w.app.docs[0].editor.is_cleaning());
        w.frame(Vec::new());
        assert_eq!((w.h.pos(t!("toolbar.stop_cleanup")), after(&w)), was);
    }

    /// The second click of a double click on a button that starts 3D work does not cancel it.
    #[test]
    fn a_double_click_does_not_cancel_what_it_started() {
        let mut app = app_with_one_untitled();
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        app.view = ViewMode::ThreeD;
        let mut w = Window::new(app);
        let optimize = w.h.pos(t!("three_d.view.optimize"));
        let press = |pressed| egui::Event::PointerButton {
            pos: optimize,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        w.frame(vec![egui::Event::PointerMoved(optimize)]);
        w.frame(vec![press(true)]);
        w.frame(vec![press(false)]);
        // However soon the real one is done.
        if w.app.docs[0].three_d.is_running() {
            w.app.docs[0].three_d.cancel(&drawing);
        }
        w.app.docs[0].three_d.run_for_test(three_d::Task::Optimize);
        w.frame(Vec::new());
        w.frame(vec![press(true)]);
        w.frame(vec![press(false)]);
        assert!(w.app.docs[0].three_d.is_running());
        w.click(t!("common.cancel"));
        assert!(!w.app.docs[0].three_d.is_running());
    }

    /// A package saved in the 3D view with a model the drawing has changed since is opened in
    /// that view, and the model is regenerated there.
    #[test]
    fn opening_a_package_in_the_3d_view_regenerates_its_stale_model() {
        let ctx = egui::Context::default();
        let dir = std::env::temp_dir().join(format!("odc-package-regen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = app_with_one_untitled();
        let [_, _, o, ..] = draw_two_molecules(&mut app);
        app.docs[0].three_d.force_field = three_d::ForceField::Uff;
        app.run(&ctx, Command::Generate3d);
        while app.docs[0].three_d.is_running() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.poll_3d(&ctx);
        }
        let mol = &mut app.docs[0].editor.molecule;
        let cl = mol.add_atom("Cl".to_owned(), [3.0, 2.0], 0);
        mol.add_bond(o, cl, chembuider_rs::BondOrder::Single);
        let path = dir.join("stale.odchem");
        app.docs[0].path = Some(path.clone());
        assert_eq!(app.view, ViewMode::ThreeD);
        app.run(&ctx, Command::Save);

        let mut w = Window::new(app_with_one_untitled());
        w.app.run(&ctx, Command::OpenPath(path));
        assert_eq!(w.app.view, ViewMode::ThreeD);
        let doc = &w.app.docs[0];
        assert!(doc.three_d.is_stale(&doc.editor.molecule), "saved stale");
        w.frame(Vec::new());
        finish_3d(&mut w);
        let doc = &w.app.docs[0];
        assert!(
            !doc.three_d.is_stale(&doc.editor.molecule),
            "{}",
            w.app.status
        );
        assert_eq!(
            doc.three_d.edit.undo_label(),
            Some(t!("three_d.job.undo_generate"))
        );
        std::fs::remove_dir_all(dir).ok();
    }

    /// Nothing is generated by showing the 3D view without a model, nor for a model read from
    /// a 3D file.
    #[test]
    fn showing_the_3d_view_makes_no_first_model_and_leaves_one_read_from_a_file() {
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        let mut w = Window::new(app);
        w.app.run(
            &egui::Context::default(),
            Command::SetView(ViewMode::ThreeD),
        );
        for _ in 0..3 {
            w.frame(Vec::new());
        }
        assert!(matches!(
            w.app.docs[0].three_d.state,
            three_d::JobState::Idle
        ));

        let drawing = w.app.docs[0].editor.molecule.clone();
        w.app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        w.app.docs[0]
            .editor
            .molecule
            .add_atom("N".to_owned(), [20.0, 0.0], 0);
        for _ in 0..3 {
            w.frame(Vec::new());
        }
        let doc = &w.app.docs[0];
        assert!(doc.three_d.is_stale(&doc.editor.molecule));
        assert!(!doc.three_d.is_running());
        assert_eq!(doc.three_d.model(), Some(&water_model()));
    }

    /// Escape clears the drawing's selection, as it does in the 3D and assembly views, however
    /// it was selected and wherever the pointer is; the Escape that closes the canvas's menu
    /// only closes the menu.
    #[test]
    fn escape_clears_the_drawing_s_selection() {
        let mut app = app_with_one_untitled();
        let [c1, c2, ..] = draw_two_molecules(&mut app);
        let mut w = Window::new(app);
        w.app.docs[0].editor.selected_atoms = [c1, c2].into();
        w.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(w.app.docs[0].editor.selected_atoms.is_empty());

        // Selected on the canvas by a Ctrl+drag over everything, the pointer still on it.
        for tool in [chembuider_rs::Tool::Select, chembuider_rs::Tool::Bond] {
            w.app.docs[0].editor.set_tool(tool.clone());
            let ctrl = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
            w.drag(egui::pos2(150.0, 150.0), egui::pos2(1000.0, 850.0), ctrl);
            assert!(!w.app.docs[0].editor.selected_atoms.is_empty(), "{tool:?}");
            w.key(egui::Key::Escape, egui::Modifiers::NONE);
            assert!(w.app.docs[0].editor.selected_atoms.is_empty(), "{tool:?}");
        }

        // With the canvas's menu open, Escape closes the menu and leaves the selection; the next
        // one clears it.
        w.app.docs[0].editor.selected_atoms = [c1, c2].into();
        w.right_click(egui::pos2(900.0, 700.0));
        assert!(
            egui::Popup::is_any_open(&w.h.ctx),
            "the canvas menu is open"
        );
        assert_eq!(
            w.app.docs[0].editor.selected_atoms.len(),
            2,
            "kept by the right click"
        );
        w.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(!egui::Popup::is_any_open(&w.h.ctx), "the menu closed");
        assert_eq!(w.app.docs[0].editor.selected_atoms.len(), 2);
        w.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(w.app.docs[0].editor.selected_atoms.is_empty());
    }

    /// The app's own keys with every modifier: the commands they give in each view, and what
    /// they do to the UI scale.
    #[test]
    fn the_app_s_keys_do_as_recorded() {
        use crate::ui::tests::{chords, key_script};
        use chembuider_rs::feel::check;
        let mut traces = Vec::new();
        for view in [ViewMode::TwoD, ViewMode::ThreeD, ViewMode::Assembly] {
            for (name, modifiers, key) in chords() {
                let states = key_script(modifiers, key, |ui| {
                    let mut out = Vec::new();
                    crate::input::take_app_keys(ui.ctx(), view, &mut out);
                    ui_zoom_keys(ui.ctx());
                    format!("{out:?} scale {:.4}", ui.ctx().zoom_factor())
                });
                traces.push((format!("{name} in {view:?}"), states));
            }
        }
        let file = "tests/data/feel/app_keys.txt";
        check(env!("CARGO_MANIFEST_DIR"), file, &traces);
    }

    /// Fitting the drawing (the toolbar's button, Ctrl+0, a double-click on empty canvas) glides
    /// there: the frame it is asked for in still shows the view as it was, and it ends where the
    /// editor's own fit is. A press on the way stops it.
    #[test]
    fn fitting_the_drawing_glides_there() {
        use egui::{Key, Modifiers};
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        let mut w = Window::new(app);
        let view = |w: &Window| (w.app.docs[0].editor.zoom, w.app.docs[0].editor.pan);
        let settle = |w: &mut Window| (0..40).for_each(|_| w.frame(Vec::new()));
        settle(&mut w);
        w.app.docs[0].editor.request_fit();
        w.frame(Vec::new());
        let fit = view(&w);
        let away = (fit.0 * 4.0, egui::vec2(900.0, 700.0));
        let empty = w.h.pos(t!("toolbar.fit")) + egui::vec2(300.0, 300.0);
        let press = |pressed| egui::Event::PointerButton {
            pos: empty,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for asked in ["button", "key", "double-click"] {
            let editor = &mut w.app.docs[0].editor;
            (editor.zoom, editor.pan) = away;
            editor.tool = chembuider_rs::Tool::Select;
            w.frame(vec![egui::Event::PointerMoved(empty)]);
            w.frame(Vec::new());
            assert_eq!(view(&w), away, "{asked}");
            match asked {
                "button" => w.click(t!("toolbar.fit")),
                "key" => {
                    let passes = w.h.ctx.cumulative_pass_nr();
                    w.key(Key::Num0, ctrl);
                    // Three frames, and the pass that showed the fit, not painted.
                    assert_eq!(w.h.ctx.cumulative_pass_nr() - passes, 3 + 1);
                }
                _ => {
                    for pressed in [true, false, true, false] {
                        w.frame(vec![press(pressed)]);
                    }
                }
            }
            let mut zooms = vec![away.0];
            for _ in 0..40 {
                zooms.push(view(&w).0);
                w.frame(Vec::new());
            }
            assert_eq!(view(&w), fit, "{asked}: arrived");
            assert!(zooms.is_sorted_by(|a, b| a >= b), "{asked}: {zooms:?}");
            // No step is a jump: at most a fifth of the way in one frame.
            let longest = zooms
                .windows(2)
                .map(|z| (z[0] / z[1]).ln())
                .fold(0.0, f32::max);
            assert!(longest < 4f32.ln() / 5.0, "{asked}: {zooms:?}");
        }

        (w.app.docs[0].editor.zoom, w.app.docs[0].editor.pan) = away;
        w.key(Key::Num0, ctrl);
        for _ in 0..5 {
            w.frame(Vec::new());
        }
        w.frame(vec![press(true)]);
        w.frame(vec![press(false)]);
        let stopped = view(&w);
        settle(&mut w);
        assert_eq!(view(&w), stopped);
        assert!(stopped != away && stopped != fit);
    }

    /// Ctrl+0 fits the view, in every view, and no longer puts the UI scale back to 100%;
    /// Ctrl++ (Ctrl+=) and Ctrl+- still scale the UI, and View ▸ UI at 100% resets it. The
    /// scale is remembered.
    #[test]
    fn ctrl_0_fits_the_view_and_keeps_the_ui_scale() {
        use egui::{Key, Modifiers};
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        let mut w = Window::new(app);
        w.h.ctx.set_zoom_factor(1.5);
        w.frame(Vec::new());
        w.frame(Vec::new());
        assert_eq!(w.app.ui_zoom, 1.5);

        // The drawing, zoomed far in, is fitted again.
        w.app.docs[0].editor.zoom = 40.0;
        w.key(Key::Num0, ctrl);
        for _ in 0..3 {
            w.frame(Vec::new());
        }
        assert!(w.app.docs[0].editor.zoom < 40.0, "on its way to the fit");
        assert_eq!((w.h.ctx.zoom_factor(), w.app.ui_zoom), (1.5, 1.5));
        for view in [ViewMode::ThreeD, ViewMode::Assembly] {
            w.app.view = view;
            w.key(Key::Num0, ctrl);
            assert_eq!(
                (w.h.ctx.zoom_factor(), w.app.ui_zoom),
                (1.5, 1.5),
                "{view:?}"
            );
        }

        w.app.view = ViewMode::TwoD;
        for (key, zoom) in [
            (Key::Equals, 1.6),
            (Key::Plus, 1.7),
            (Key::Minus, 1.6),
            (Key::Minus, 1.5),
        ] {
            w.key(key, ctrl);
            assert_eq!(
                (w.h.ctx.zoom_factor(), w.app.ui_zoom),
                (zoom, zoom),
                "{key:?}"
            );
        }

        // A menu item's label ends with its shortcut (here none).
        let reset = format!("{} ", t!("menu.view.ui_reset"));
        w.click(t!("menu.view.title"));
        assert!(w.h.enabled(&reset));
        w.click(&reset);
        w.frame(Vec::new());
        assert_eq!((w.h.ctx.zoom_factor(), w.app.ui_zoom), (1.0, 1.0));
        w.click(t!("menu.view.title"));
        assert!(!w.h.enabled(&reset), "already at 100%");
    }

    /// macOS's Cmd as egui reports it there.
    const CMD: egui::Modifiers = egui::Modifiers {
        mac_cmd: true,
        command: true,
        ..egui::Modifiers::NONE
    };

    /// All that the window names with a shortcut: the menus' items, the toolbar's buttons, and
    /// the tips of those that show theirs only when hovered.
    fn names_with_shortcuts(os: egui::os::OperatingSystem) -> Vec<String> {
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        // Something to undo and something to redo.
        let editor = &mut app.docs[0].editor;
        for x in [20.0, 30.0] {
            editor.push_undo();
            editor.molecule.add_atom("C".to_owned(), [x, 0.0], 0);
        }
        assert!(editor.undo());
        let mut w = Window::on(os, app);
        let mut seen = w.h.labels();
        for menu in [
            t!("menu.file.title"),
            t!("menu.edit.title"),
            t!("menu.view.title"),
            t!("menu.structure.title"),
            t!("menu.reaction.title"),
        ] {
            w.click(menu);
            seen.extend(w.h.labels());
            w.click(menu);
        }
        for button in [
            t!("text_format.bold"),
            t!("text_format.italic"),
            t!("toolbar.fit"),
        ] {
            let at = w.h.pos(button);
            w.frame(vec![egui::Event::PointerMoved(at)]);
            for _ in 0..60 {
                w.frame(Vec::new());
            }
            seen.extend(w.h.labels());
        }
        seen.retain(|n| n.contains("Ctrl") || n.contains('⌘'));
        seen.sort();
        seen.dedup();
        seen
    }

    /// On macOS every shortcut in the menus and tips is written as it writes them; elsewhere
    /// as it always was.
    #[test]
    fn shortcuts_are_named_as_the_system_does() {
        use egui::os::OperatingSystem::{Mac, Nix, Windows};
        // What it names, the shortcut, and that on macOS.
        let item = |label: &str, keys: &str| format!("{label} {keys}");
        let tip = |label: &str, keys: &str| format!("{label} ({keys})");
        let expected = |mac: bool| {
            let of = |keys, on_mac| if mac { on_mac } else { keys };
            let (undo, redo) = (of("Ctrl+Z", "⌘Z"), of("Ctrl+Y", "⇧⌘Z"));
            let mut names = vec![
                item(t!("menu.file.new"), of("Ctrl+N", "⌘N")),
                item(t!("menu.file.open"), of("Ctrl+O", "⌘O")),
                item(t!("menu.file.save"), of("Ctrl+S", "⌘S")),
                item(t!("menu.file.save_as"), of("Ctrl+Shift+S", "⇧⌘S")),
                item(t!("menu.file.close"), of("Ctrl+W", "⌘W")),
                item(t!("menu.edit.undo"), undo),
                item(t!("menu.edit.redo"), redo),
                item(t!("menu.edit.cut"), of("Ctrl+X", "⌘X")),
                item(t!("menu.edit.copy"), of("Ctrl+C", "⌘C")),
                item(t!("menu.edit.paste"), of("Ctrl+V", "⌘V")),
                item(t!("menu.view.fit"), of("Ctrl+0", "⌘0")),
                item(t!("menu.view.ui_larger"), of("Ctrl++", "⌘+")),
                item(t!("menu.view.ui_smaller"), of("Ctrl+-", "⌘-")),
                item(t!("menu.structure.rotate"), of("Ctrl+R", "⌘R")),
                item(t!("menu.structure.flip"), of("Ctrl+Shift+F", "⇧⌘F")),
                item(t!("menu.structure.rotate_3d"), of("Ctrl+4", "⌘4")),
                item(
                    t!("menu.reaction.apply_mechanism"),
                    of("Ctrl+Enter", "⌘Enter"),
                ),
                tip(t!("toolbar.new"), of("Ctrl+N", "⌘N")),
                tip(t!("toolbar.open"), of("Ctrl+O", "⌘O")),
                tip(t!("toolbar.save"), of("Ctrl+S", "⌘S")),
                tip(t!("toolbar.undo"), undo),
                tip(t!("toolbar.redo"), redo),
                tip(t!("toolbar.fit_drawing_tip"), of("Ctrl+0", "⌘0")),
                tip(t!("text_format.bold"), of("Ctrl+B", "⌘B")),
                tip(t!("text_format.italic"), of("Ctrl+I", "⌘I")),
                t!("text_format.symbol_tip").to_owned(),
            ];
            names.sort();
            names
        };
        for (os, mac) in [(Nix, false), (Windows, false), (Mac, true)] {
            let names = names_with_shortcuts(os);
            assert_eq!(names, expected(mac), "{os:?}");
            assert_eq!(names.iter().any(|n| n.contains("Ctrl")), !mac);
        }
    }

    /// The shortcuts named on macOS work with its Cmd key.
    #[test]
    fn cmd_gives_the_shortcuts_named_on_macos() {
        use egui::{Key, Modifiers};
        let shift_cmd = CMD | Modifiers::SHIFT;
        let mut app = app_with_one_untitled();
        let atoms = draw_two_molecules(&mut app);
        let dir = std::env::temp_dir().join(format!("odc-cmd-s-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cmd.cdxml");
        app.docs[0].path = Some(path.clone());
        app.docs[0].format = Format::Cdxml;
        let mut w = Window::on(egui::os::OperatingSystem::Mac, app);
        let count = |w: &Window| w.app.docs[0].editor.molecule.atoms.len();

        w.key(Key::S, CMD);
        assert!(path.exists(), "⌘S");
        std::fs::remove_dir_all(&dir).ok();

        let editor = &mut w.app.docs[0].editor;
        editor.push_undo();
        editor.molecule.add_atom("C".to_owned(), [20.0, 0.0], 0);
        w.key(Key::Z, CMD);
        assert_eq!(count(&w), 5, "⌘Z");
        w.key(Key::Z, shift_cmd);
        assert_eq!(count(&w), 6, "⇧⌘Z");

        w.key(Key::Num4, CMD);
        assert_eq!(
            w.app.docs[0].editor.tool,
            chembuider_rs::Tool::Rotate3D,
            "⌘4"
        );
        w.key(Key::Num1, CMD);

        // The first molecule less its oxygen: one bond leaves it.
        w.app.docs[0].editor.selected_atoms = atoms[..2].iter().copied().collect();
        let at = |w: &Window| {
            let mol = &w.app.docs[0].editor.molecule;
            atoms.map(|id| mol.atom_by_id(id).unwrap().pos)
        };
        let before = at(&w);
        w.key(Key::F, shift_cmd);
        assert_ne!(at(&w), before, "⇧⌘F");

        let scale = w.h.ctx.zoom_factor();
        w.key(Key::Plus, CMD);
        assert!(w.h.ctx.zoom_factor() > scale, "⌘+");
        w.key(Key::Minus, CMD);
        assert_eq!(w.h.ctx.zoom_factor(), scale, "⌘-");

        w.app.docs[0].editor.zoom = 40.0;
        w.key(Key::Num0, CMD);
        for _ in 0..3 {
            w.frame(Vec::new());
        }
        assert!(w.app.docs[0].editor.zoom < 40.0, "⌘0");

        w.key(Key::N, CMD);
        assert_eq!(w.app.docs.len(), 2, "⌘N");
        w.key(Key::W, CMD);
        assert_eq!(w.app.docs.len(), 1, "⌘W");
    }

    /// In the 3D view, ⌘Z and ⇧⌘Z take back and redo the model's hand edits.
    #[test]
    fn cmd_undoes_and_redoes_in_the_viewers() {
        let ctx = egui::Context::default();
        let pressed = |modifiers| {
            let mut keys = crate::input::ViewerKeys::default();
            let events = vec![egui::Event::Key {
                key: egui::Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }];
            let raw = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| keys = crate::input::ViewerKeys::take(ui.ctx()));
            output.textures_delta.clear();
            (keys.undo, keys.redo)
        };
        assert_eq!(pressed(CMD), (true, false));
        assert_eq!(pressed(CMD | egui::Modifiers::SHIFT), (false, true));
    }

    /// Ctrl+V (Cmd+V) with `text` on the clipboard, as egui tells of it. On Windows the paste
    /// reads the clipboard itself, and the key's release, with Ctrl still held, ends the press.
    fn press_paste(w: &mut Window, text: &str) {
        crate::ole::injected::set(text);
        w.app.status.clear();
        w.frame(vec![egui::Event::Paste(text.to_owned())]);
        w.frame(vec![egui::Event::Key {
            key: egui::Key::V,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }]);
        w.frame(Vec::new());
    }

    /// Edit > Paste with `text` on the clipboard.
    fn choose_paste(w: &mut Window, text: &str) {
        crate::ole::injected::set(text);
        w.app.status.clear();
        w.click(t!("menu.edit.title"));
        w.click(&format!("{} Ctrl+V", t!("menu.edit.paste")));
        w.frame(Vec::new());
    }

    /// A SMILES pasted by the key or from the menu is drawn, in view, as one undo step, and the
    /// status bar says so, and what of it is not drawn.
    #[test]
    fn a_pasted_smiles_is_drawn() {
        for paste in [press_paste, choose_paste] {
            let mut w = Window::new(app_with_one_untitled());
            paste(&mut w, "O=C1NC(=O)c2ccccc2N1\n");
            let editor = &w.app.docs[0].editor;
            assert_eq!(editor.molecule.atoms.len(), 12);
            assert_eq!(editor.selected_atoms.len(), 12);
            assert_eq!(w.app.status, t!("app.status.pasted_smiles"));

            paste(&mut w, "C[C@H](N)C(=O)O");
            assert_eq!(w.app.docs[0].editor.molecule.atoms.len(), 18);
            let stereo = t!("app.status.not_drawn_stereo");
            assert!(w.app.status.contains(stereo), "{}", w.app.status);

            // What is no SMILES changes nothing, and is said as it always was.
            for text in ["hello", "CCO ethanol", "CCO\nCCC", "CC>>CO"] {
                paste(&mut w, text);
                assert_eq!(w.app.docs[0].editor.molecule.atoms.len(), 18, "{text:?}");
                assert_eq!(w.app.status, t!("app.status.no_structure_on_clipboard"));
            }

            let editor = &mut w.app.docs[0].editor;
            assert!(editor.undo());
            assert_eq!(editor.molecule.atoms.len(), 12, "one step each");
            assert!(editor.undo());
            assert!(editor.molecule.atoms.is_empty());
            assert!(!editor.undo());
        }
    }

    /// What was copied here is pasted as it was drawn, by the key and from the menu.
    #[test]
    fn a_pasted_drawing_is_as_it_was_copied() {
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        let copied = app.docs[0].editor.copy_to_string().unwrap();
        for paste in [press_paste, choose_paste] {
            let mut w = Window::new(app_with_one_untitled());
            paste(&mut w, &copied);
            let drawn = &app.docs[0].editor.molecule;
            let pasted = &w.app.docs[0].editor.molecule;
            assert!(chembuider_rs::molecule::canonical::is_isomorphic(
                drawn, pasted
            ));
            let from =
                |mol: &chembuider_rs::Molecule, k: usize| mol.atoms[k].pos[0] - mol.atoms[0].pos[0];
            for k in 0..5 {
                assert!((from(drawn, k) - from(pasted, k)).abs() < 1e-4);
            }
            assert_eq!(w.app.status, t!("app.status.pasted"));
        }
    }

    /// Text pasted while something is typed goes there: a text, an atom's label, the angle, a
    /// table's cell, or a field of the window's own.
    #[test]
    fn a_smiles_pasted_into_a_field_stays_text() {
        use chembuider_rs::molecule::ArrowKind;
        use chembuider_rs::reaction::edit::CellRef;
        use chembuider_rs::reaction::table::BlockKind;
        use chembuider_rs::widget::TableCellEdit;

        /// Paste into what is open in `w`, which draws nothing.
        fn paste(w: &mut Window) {
            w.frame(Vec::new());
            w.frame(Vec::new());
            let atoms = w.app.docs[0].editor.molecule.atoms.len();
            press_paste(w, "CCO");
            assert_eq!(w.app.docs[0].editor.molecule.atoms.len(), atoms);
            assert_eq!(w.app.status, "");
        }

        let (app, text) = typing("Typed ");
        let mut w = Window::new(app);
        paste(&mut w);
        assert!(open_box(&w.app).unwrap().contains("CCO"));
        w.app.docs[0].editor.commit_text_edit();
        assert!(page_text(&w.app, text).contains("CCO"));

        // The window's own: the size of the text's letters.
        w.app.docs[0].editor.selected_objects = [text].into();
        w.frame(Vec::new());
        w.frame(Vec::new());
        let size = w.h.value_pos(t!("text_format.size_default"));
        let click = |w: &mut Window, pos| {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            w.frame(vec![egui::Event::PointerMoved(pos)]);
            w.frame(vec![button(true)]);
            w.frame(vec![button(false)]);
            w.frame(Vec::new());
        };
        click(&mut w, size);
        let input = w.h.hint_pos(t!("format_bar.size_input"));
        click(&mut w, input);
        assert!(w.h.ctx.text_edit_focused());
        paste(&mut w);

        let mut app = app_with_one_untitled();
        let [c, ..] = draw_two_molecules(&mut app);
        app.docs[0].editor.label_edit = Some((c, "N".to_owned()));
        let mut w = Window::new(app);
        paste(&mut w);
        let label = w.app.docs[0].editor.label_edit.clone();
        assert!(label.unwrap().1.contains("CCO"));

        let mut app = app_with_one_untitled();
        let atoms = draw_two_molecules(&mut app);
        app.docs[0].editor.selected_atoms = atoms[..3].iter().copied().collect();
        assert!(app.docs[0].editor.open_rotate_input());
        let mut w = Window::new(app);
        paste(&mut w);
        assert!(w.app.docs[0].editor.is_rotate_input_open());

        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        let mol = &mut app.docs[0].editor.molecule;
        mol.add_arrow([4.0, 0.0], [8.0, 0.0], ArrowKind::Reaction);
        let mut w = Window::new(app);
        w.app
            .run(&egui::Context::default(), Command::InsertReactionTable);
        w.frame(Vec::new());
        w.frame(Vec::new());
        let editor = &mut w.app.docs[0].editor;
        let mut tables = editor.molecule.objects.iter().filter_map(|o| o.as_table());
        let id = tables.next().expect("a table").id;
        let cells = (0..20).map(|row| CellRef::new(BlockKind::Reactants, 0, row));
        let cell = cells.into_iter().find(|c| c.field().is_some()).unwrap();
        editor.table_edit = Some(TableCellEdit {
            id,
            cell,
            text: String::new(),
            error: None,
        });
        paste(&mut w);
        let typed = w.app.docs[0].editor.table_edit.as_ref().unwrap();
        assert!(typed.text.contains("CCO"));
    }

    /// 反応式に組み立てる from the menu: the whole scheme in sight, its table selected with the
    /// Select tool, one step to undo; and a second time it says why not.
    #[test]
    fn a_scheme_is_arranged_from_the_menu() {
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        let before = app.docs[0].editor.molecule.clone();
        app.docs[0].editor.tool = chembuider_rs::Tool::Bond;
        let mut w = Window::new(app);
        let choose = |w: &mut Window| {
            w.click(t!("menu.reaction.title"));
            w.click(t!("menu.reaction.arrange_scheme"));
            w.frame(Vec::new());
            w.frame(Vec::new());
        };
        choose(&mut w);
        assert_eq!(w.app.status, t!("scheme.arranged", n = 1usize));
        let editor = &w.app.docs[0].editor;
        assert_eq!(editor.tool, chembuider_rs::Tool::Select);
        assert_eq!(editor.molecule.objects.len(), 2, "the arrow and the table");
        assert_eq!(editor.selected_objects.len(), 1);
        choose(&mut w);
        assert_eq!(w.app.status, t!("scheme.has_arrow"));
        let editor = &mut w.app.docs[0].editor;
        assert_eq!(editor.molecule.objects.len(), 2);
        assert!(editor.undo());
        assert_eq!(editor.molecule, before);
    }

    /// The UI scale steps by tenths, as egui's own keyboard zoom did, within its range.
    #[test]
    fn the_ui_scale_steps_by_tenths_within_its_range() {
        use ui::UiZoom::{In, Out, Reset};
        assert_eq!(In.after(1.1), 1.2);
        assert_eq!(Out.after(1.1), 1.0);
        assert_eq!(In.after(1.23), 1.3);
        assert_eq!(Reset.after(2.0), 1.0);
        assert_eq!(In.after(4.0), 4.0);
        assert_eq!(Out.after(0.5), 0.5);
        assert!(!In.changes(4.0) && !Out.changes(0.5) && !Reset.changes(1.0));
        assert!(In.changes(1.0) && Out.changes(1.0) && Reset.changes(1.1));
    }

    /// In the assembly view, Escape clears the selection and Delete (or Backspace) removes the
    /// selected molecules, from the keyboard as the window gets it.
    #[test]
    fn escape_and_delete_act_on_the_assembly_s_selection() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        app.run(&ctx, Command::CreateAssembly);
        app.docs[0]
            .assembly
            .edit(|d| d.steps.push(crate::assembly::Step::new_ring()));
        let mut w = Window::new(app);
        let assembly = |w: &mut Window| w.app.docs[0].assembly.built().unwrap().molecule_count();
        let count = assembly(&mut w);
        assert!(count > 2);

        w.app.docs[0].assembly.select(Some(0));
        w.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(w.app.docs[0].assembly.selection().is_empty());

        for (key, left) in [
            (egui::Key::Delete, count - 1),
            (egui::Key::Backspace, count - 3),
        ] {
            w.app.docs[0].assembly.select(Some(0));
            if key == egui::Key::Backspace {
                w.app.docs[0].assembly.add_to_selection([1]);
            }
            w.key(key, egui::Modifiers::NONE);
            assert_eq!(assembly(&mut w), left, "{key:?}");
        }
    }

    /// Copy acts on the view shown: in the 3D and assembly views Edit ▸ Copy, Ctrl+C and
    /// Ctrl+X copy that view (here, without a GPU, they say so), never the hidden drawing, and
    /// Copy is greyed out with nothing shown; Paste, which would change the hidden drawing, is
    /// greyed out there.
    /// The focus egui missed as the window opened is the window's own.
    #[test]
    fn the_window_has_the_focus_it_opened_with() {
        let mut app = OpenDrawApp::default();
        let mut focused_with = |window: Option<bool>, egui_says: bool| {
            let mut raw = egui::RawInput {
                focused: egui_says,
                ..Default::default()
            };
            raw.viewports.entry(raw.viewport_id).or_default().focused = window;
            eframe::App::raw_input_hook(&mut app, &egui::Context::default(), &mut raw);
            raw.focused
        };
        assert!(focused_with(Some(true), false));
        assert!(!focused_with(Some(false), false));
        assert!(!focused_with(None, false));
        assert!(focused_with(None, true));
    }

    #[test]
    fn copy_acts_on_the_view_shown_and_paste_only_in_the_drawing() {
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        draw_two_molecules(&mut app);
        let mut w = Window::new(app);
        let (copy, paste) = (t!("menu.edit.copy"), t!("menu.edit.paste"));
        // Whether Copy and Paste are enabled in the Edit menu (their labels end with the key).
        let edit_menu = |w: &mut Window| {
            w.click(t!("menu.edit.title"));
            let found = (
                w.h.enabled(&format!("{copy} Ctrl+C")),
                w.h.enabled(&format!("{paste} Ctrl+V")),
            );
            w.key(egui::Key::Escape, egui::Modifiers::NONE);
            found
        };
        assert_eq!(edit_menu(&mut w), (true, true), "the drawing");
        for view in [ViewMode::ThreeD, ViewMode::Assembly] {
            w.app.view = view;
            w.frame(Vec::new());
            assert_eq!(
                edit_menu(&mut w),
                (false, false),
                "{view:?} without anything shown"
            );
        }

        let drawing = w.app.docs[0].editor.molecule.clone();
        w.app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        w.app.run(&ctx, Command::CreateAssembly);
        let no_gpu = t!("three_d.error.no_gpu");
        for view in [ViewMode::ThreeD, ViewMode::Assembly] {
            w.app.view = view;
            w.frame(Vec::new());
            assert_eq!(edit_menu(&mut w), (true, false), "{view:?}");
            w.click(t!("menu.edit.title"));
            w.click(&format!("{copy} Ctrl+C"));
            assert_eq!(w.app.status, no_gpu, "{view:?}: Edit > Copy");
            w.app.status.clear();
            w.key(
                egui::Key::C,
                egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
            );
            assert_eq!(w.app.status, no_gpu, "{view:?}: Ctrl+C");
            // Ctrl+X reaches the app as the platform's cut.
            w.app.status.clear();
            w.frame(vec![egui::Event::Cut]);
            assert_eq!(w.app.status, no_gpu, "{view:?}: Ctrl+X");
        }
    }

    /// In the drawing, Ctrl+C copies as Edit > Copy does and says so; Ctrl+X cuts: it copies the
    /// selection and deletes it, one undo step, and without a selection says there is nothing
    /// to cut and changes nothing.
    #[test]
    fn ctrl_c_copies_and_ctrl_x_cuts_in_the_drawing() {
        let mut app = app_with_one_untitled();
        let mol = &mut app.docs[0].editor.molecule;
        let a = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let b = mol.add_atom("O".to_owned(), [1.5, 0.0], 0);
        let c = mol.add_atom("N".to_owned(), [3.0, 0.0], 0);
        mol.add_bond(a, b, chembuider_rs::BondOrder::Single);
        mol.add_bond(b, c, chembuider_rs::BondOrder::Single);
        let mut w = Window::new(app);
        assert!(w.app.view.is_drawing());

        // Nothing selected: Ctrl+X cuts nothing, Ctrl+C copies the whole drawing.
        w.frame(vec![egui::Event::Cut]);
        assert_eq!(w.app.status, t!("app.status.nothing_to_cut"));
        assert_eq!(w.app.docs[0].editor.molecule.atoms.len(), 3);
        w.frame(vec![egui::Event::Copy]);
        assert_eq!(w.app.status, crate::ole::copied_message());

        // The nitrogen selected: Ctrl+X takes it away, and undo brings it back.
        w.app.docs[0].editor.selected_atoms.insert(c);
        w.app.status.clear();
        w.frame(vec![egui::Event::Cut]);
        assert_eq!(w.app.status, t!("app.status.cut"));
        let editor = &w.app.docs[0].editor;
        assert_eq!(editor.molecule.atoms.len(), 2);
        assert!(editor.molecule.atom_by_id(c).is_none());
        assert!(w.app.docs[0].editor.undo());
        assert_eq!(w.app.docs[0].editor.molecule.atoms.len(), 3);

        // Edit > Cut is offered only with a selection, in the drawing.
        w.app.docs[0].editor.selected_atoms.clear();
        assert!(!w.app.menu_state().can_cut);
        w.app.docs[0].editor.selected_atoms.insert(a);
        assert!(w.app.menu_state().can_cut);
        w.app.view = ViewMode::ThreeD;
        assert!(!w.app.menu_state().can_cut);
    }

    /// The 3D and the assembly view are shown in a window wider than the GPU's largest texture.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn the_3d_views_are_shown_wider_than_the_gpu_can_draw() {
        use crate::ui::viewport3d::tests::headless_render_state;
        let Some(render_state) = headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let max_side = render_state.device.limits().max_texture_dimension_2d;
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        app.run(&ctx, Command::CreateAssembly);
        let look = app.view3d.display().look;
        while !app.view3d.compile_shaders(&render_state, &ctx)
            || !(app.assembly_view).compile_shaders(look, &render_state, &ctx)
        {
            std::thread::yield_now();
        }
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(max_side as f32 + 1500.0, 300.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            let area = ui.max_rect();
            let state = Some(&render_state);
            ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                let doc = app.docs.get_mut(0);
                ui::view3d::viewer_area(ui, "test", doc, &mut app.view3d, state, &mut Vec::new());
            });
            ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                let (doc, display) = (app.docs.get_mut(0), app.view3d.display());
                let view = &mut app.assembly_view;
                ui::assembly::viewer_area(ui, "test", doc, view, &display, state);
            });
        });
        output.textures_delta.clear();
        assert!(app.view3d.render_png(&render_state).is_ok(), "3D shown");
        let assembly = app.assembly_view.render_png(&render_state);
        assert!(assembly.is_ok(), "assembly shown");
    }

    /// The assembly view's copy puts its picture on the clipboard.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn the_assembly_view_is_copied_as_a_picture() {
        use crate::ui::viewport3d::tests::headless_render_state;
        let Some(render_state) = headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let ctx = egui::Context::default();
        let mut app = app_with_one_untitled();
        let drawing = app.docs[0].editor.molecule.clone();
        app.docs[0].three_d = three_d::Job::with_model(water_model(), &drawing);
        app.run(&ctx, Command::CreateAssembly);
        app.render_state = Some(render_state.clone());
        let raw = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 300.0),
            )),
            ..Default::default()
        };
        let look = app.view3d.display().look;
        while !(app.assembly_view).compile_shaders(look, &render_state, &ctx) {
            std::thread::yield_now();
        }
        let mut copy = false;
        for _ in 0..2 {
            let mut output = ctx.run_ui(raw(), |ui| {
                let doc = app.docs.get_mut(0);
                ui::assembly::viewer_area(
                    ui,
                    "test",
                    doc,
                    &mut app.assembly_view,
                    &app.view3d.display(),
                    Some(&render_state),
                );
                if copy {
                    app.run(ui.ctx(), Command::Copy);
                }
            });
            output.textures_delta.clear();
            if copy {
                let image = output
                    .platform_output
                    .commands
                    .iter()
                    .find_map(|c| match c {
                        egui::OutputCommand::CopyImage(image) => Some(image.size),
                        _ => None,
                    });
                assert!(image.is_some_and(|[w, h]| w > 0 && h > 0), "{}", app.status);
                assert_eq!(app.status, t!("ole.clipboard.copied_assembly_image"));
            }
            copy = true;
        }
    }
}
