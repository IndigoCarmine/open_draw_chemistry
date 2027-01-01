//! The application: open documents, the window's panels, and the commands they issue.
//!
//! Panels (see [`crate::ui`]) only draw and report [`crate::ui::Command`]s; this module carries
//! them out ([`commands`]). Here is the app's state, how it starts and what is remembered of it;
//! what it does with it is in the modules beside, by what it is about.

use std::path::PathBuf;

use chembuider_rs::Config;
use chembuider_rs::widget::analysis::AnalysisPanel;
use serde::{Deserialize, Serialize};

use self::closing::PendingClose;
use self::zoom::{DEFAULT_UI_ZOOM, sanitized_ui_zoom, start_ui_zoom};
use crate::document::Document;
use crate::export::LastFormats;
use crate::fragments::{self, FragmentStore};
use crate::i18n::Lang;
use crate::io::{self, Format};
use crate::theme;
use crate::ui::fragments::FragmentManager;
use crate::ui::{self, ViewMode};
use crate::update::flow::UpdateFlow;
use crate::update::{http, install, signature::PublicKey};

mod closing;
mod commands;
mod copying;
mod dialogs;
#[cfg(test)]
mod eguitest_trial;
mod files;
mod frame;
mod jobs;
mod menus;
mod ole;
mod opening;
mod popups;
mod recovery;
mod updating;
#[cfg(windows)]
mod window_size;
mod zoom;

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
    /// The format last used for each thing exported, offered first the next time.
    last_formats: LastFormats,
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
            last_formats: LastFormats::default(),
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
        crate::opened::wake(&cc.egui_ctx);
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

    /// Note in the document at `index`, when it is the active one, the view it is shown in,
    /// which a package saves.
    fn note_view(&mut self, index: usize) {
        if index == self.active
            && let Some(doc) = self.docs.get_mut(index)
        {
            doc.view = self.view;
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

#[cfg(test)]
mod tests;
