//! The 3D view, shown instead of the drawing: the viewer showing the document's 3D model
//! ([`super::viewport3d`]) in the central area ([`viewer_area`]), and in the right panel
//! ([`edit_panel`]) the display options, the force field and the controls that generate the
//! model ([`crate::three_d`]) and the tools for editing it by hand ([`crate::three_d::edit`]).
//! What is used most — undo, 全体表示, the style and outline, 構造最適化, 配座探索, 2D へ and
//! saving a picture — is on the toolbar ([`super::menu`]) instead; exporting the model is the
//! menu bar's 3D menu, and copying it the Edit menu's Copy (Ctrl+C).
//!
//! In the viewer: drag to orbit, right/middle drag to pan, wheel to zoom, double-click empty
//! space to reframe. Click atoms to pick them (up to four: distance, angle,
//! dihedral), click a bond to pick its two ends, right-click an atom to fix it in place. With a
//! rotatable bond picked the wheel turns it instead of zooming. Ctrl+click an atom (or a bond,
//! for both ends) or Ctrl+drag a rectangle to select atoms for deletion; Delete removes them, or
//! the picked atoms when none are selected. In a model of several molecules, Shift+drag one to
//! move it against the others and Alt+drag it to turn it, as in the assembly view; started
//! anywhere else, the drag moves or turns the molecules holding the selected (else the picked)
//! atoms, and with none it does nothing. Right-click a bond to cut its segment in two there,
//! or the background (with atoms selected) to make them a segment: see the 表示 tab's Segments
//! section ([`segments`]).
//!
//! The panel's 外力 tab pushes the model out of shape while it relaxes ([`crate::push`]):
//! a Dryer blows the selected atoms along a direction on the screen, Spin throws them out from
//! the line of sight through a centre, Floor drops them onto a plate kept against them, which a
//! drag that starts on it (not on an atom) brings at them from the side of the pointer. Dryer
//! and Spin follow the camera as the view turns; the plate keeps its slant. The model may not
//! be edited while a push runs; Stop keeps the shape reached, one undoable step.

use chembuider_rs::input::{Held, Step};
use egui::{Color32, Pos2, RichText, Stroke, vec2};
use serde::{Deserialize, Serialize};

use super::Command;
use super::interactions::{self as contacts, ShowInteractions};
use super::panel;
use super::viewport3d::{
    CameraState, Display3d, Frame3d, Hit, OutlineMode, Outlines, Style3d, ViewLook, Viewport3d,
    exclusive_groups,
};
use crate::assembly::place::{self, ScreenBasis};
use crate::document::Document;
use crate::input::{self, ViewerKeys};
use crate::theme::{self, dark};
use crate::three_d::edit::{self, Measure, MoleculeDrag, Motion, Target};
use crate::three_d::geom::{self, Clash, Goal};
use crate::three_d::interactions::{self, Interactions};
use crate::three_d::push::{Plate, PushKind};
use crate::three_d::{
    self, Constraint, ForceField, JobState, Model3d, PeriodicTorsion, Solvation, Solvent, Task,
};
use crate::ui::button::{Button, Press};
use eframe::egui_wgpu::RenderState;

mod segments;

/// Degrees one wheel notch (or step button) turns a bond; Shift for fine, Ctrl for coarse.
const STEP: f64 = 5.0;
const STEP_FINE: f64 = 1.0;
const STEP_COARSE: f64 = 15.0;

/// Highlight colours in the viewer (linear-ish RGB, drawn translucent).
const PICK_COLOR: (f32, f32, f32) = (0.98, 0.45, 0.22);
const ANCHOR_COLOR: (f32, f32, f32) = (0.20, 0.75, 0.98);
pub(super) const CLASH_COLOR: (f32, f32, f32) = (1.0, 0.12, 0.12);
const MOVING_COLOR: (f32, f32, f32) = (0.55, 0.62, 0.80);
/// The atoms selected for deletion.
const SELECT_COLOR: (f32, f32, f32) = (0.92, 0.35, 0.85);

const SELECT_STROKE: Color32 = Color32::from_rgb(0xE8, 0x6A, 0xD8);
const SELECT_ON_LIGHT: Color32 = Color32::from_rgb(0x9A, 0x23, 0x8C);
const PICK_STROKE: Color32 = Color32::from_rgb(0xF5, 0x8A, 0x4F);
const ANCHOR_STROKE: Color32 = Color32::from_rgb(0x4C, 0xC2, 0xF5);
pub(super) const CLASH_STROKE: Color32 = Color32::from_rgb(0xFF, 0x4D, 0x4D);
/// The dihedral interactions' atoms, joined in the viewer, and their rows' text on the dark
/// theme.
const TERM_STROKE: Color32 = Color32::from_rgb(0xC3, 0x9B, 0xFF);
/// The same roles as text on the light theme's panel (4.5:1 on it).
const ANCHOR_ON_LIGHT: Color32 = Color32::from_rgb(0x1B, 0x6E, 0x9C);
pub(super) const CLASH_ON_LIGHT: Color32 = Color32::from_rgb(0xB4, 0x23, 0x23);
const TERM_ON_LIGHT: Color32 = Color32::from_rgb(0x6A, 0x3C, 0xB8);
/// On-screen labels are drawn on this so they read over any atom colour.
const LABEL_BACK: Color32 = Color32::from_rgba_premultiplied(0x14, 0x12, 0x10, 0xD8);

/// The 3D panel's state shared by every document: the viewer (one GPU target, reloaded when
/// the active model changes) and the display options, which are remembered. Settings saved by
/// earlier versions load as they were shown (see [`Outlines::saved`]).
///
/// Its style, look, outlines and background are those of the assembly view too
/// ([`View3d::display`]): one set for both views. They are saved here, under the names they
/// always had, so the 3D view's settings of an earlier version (which kept the assembly view's
/// apart) become both views'.
#[derive(Default, Serialize, Deserialize)]
#[serde(default, remote = "Self")]
pub struct View3d {
    pub style: Style3d,
    /// Which renderer and preset draws the model (the standard one unless chosen).
    pub look: ViewLook,
    /// The 輪郭線 checkbox of each look: lines on or off (none in the standard renderer's
    /// wireframe, which draws no atoms).
    pub outlines: Outlines,
    /// The background colour the user picked (straight RGB), shown in any look; `None` shows
    /// the look's own ([`ViewLook::screen_background`]).
    pub background: Option<[u8; 3]>,
    /// The 輪郭線 list of the version before the checkbox, as it saved it: read, never
    /// written.
    #[serde(
        rename = "outline_mode",
        skip_serializing,
        deserialize_with = "super::viewport3d::deserialize_saved"
    )]
    saved_mode: Option<OutlineMode>,
    /// The 輪郭線 checkbox of the versions before that, for every look at once, as they saved
    /// it: read, never written.
    #[serde(
        rename = "outline",
        skip_serializing,
        deserialize_with = "super::viewport3d::deserialize_saved"
    )]
    saved_checkbox: Option<bool>,
    /// Show atom numbers on every atom, not only the picked ones.
    pub numbers: bool,
    /// Leave out the clashes (atoms closer than they should be: red, joined by a dashed line
    /// with their distance), which are drawn unless turned off in the Display tab. The panel
    /// still counts them.
    pub hide_clashes: bool,
    /// Which hydrogen bonds and π-stacks are drawn.
    pub interactions: ShowInteractions,
    /// How the next push (外力) is set up, and the running one steered.
    pub push: crate::push::Settings,
    /// The panel's tab, as chosen (see [`Tab3d::shown`]).
    pub tab: Tab3d,
    #[serde(skip)]
    viewport: Option<Viewport3d>,
    /// Clashes of the geometry last shown, recomputed when the atoms move.
    #[serde(skip)]
    clashes: (Vec<[f64; 3]>, Vec<Clash>),
    /// Hydrogen bonds and π-stacks of the geometry (and bond count) last shown, the same way.
    #[serde(skip)]
    contacts: ((Vec<[f64; 3]>, usize), Interactions),
    /// The value box: the atoms it was filled for, and its text.
    #[serde(skip)]
    value: (Vec<usize>, String),
    /// The dihedral interaction about to be added over the four picked atoms.
    #[serde(skip)]
    term_draft: TermDraft,
    /// The selection rectangle being dragged with Ctrl held: where it started and where the
    /// pointer is.
    #[serde(skip)]
    band: Option<(Pos2, Pos2)>,
    /// What was under the pointer when the primary button went down, or is now while it is
    /// up: where a drag starts.
    #[serde(skip)]
    hover: Option<Hit>,
    /// The molecule being dragged with Shift or Alt held.
    #[serde(skip)]
    grab: Option<Grab>,
    /// Where the context menu (a right click on the background) is open.
    #[serde(skip)]
    context_at: Option<Pos2>,
    /// Where the viewer was last shown, to tell what the pointer is over before it is shown
    /// again.
    #[serde(skip)]
    shown_rect: Option<egui::Rect>,
    /// The pointer is over Floor's plate (not over an atom), as the primary button went down
    /// or is now while it is up: a drag from here moves the plate.
    #[serde(skip)]
    over_plate: bool,
    /// Floor's plate is being dragged.
    #[serde(skip)]
    plate_grab: bool,
    /// The bond a right click opened the context menu on (its two atoms), for Split here.
    #[serde(skip)]
    context_bond: Option<(usize, usize)>,
    /// The Segments section's rows opened and fields being typed.
    #[serde(skip)]
    segments_ui: segments::SegmentsUi,
    /// Structures compared side by side in the central area instead of the model, while open
    /// ([`super::compare`]).
    #[serde(skip)]
    pub compare: super::compare::CompareView,
}

impl View3d {
    /// The display settings the 3D view and the assembly view share.
    pub fn display(&self) -> Display3d {
        Display3d {
            style: self.style,
            look: self.look,
            outlines: self.outlines,
            background: self.background,
        }
    }

    /// Compile the shaders of the chosen look, unless they are: whether they are (see
    /// [`Viewport3d::compile_shaders`]).
    pub fn compile_shaders(&mut self, render_state: &RenderState, ctx: &egui::Context) -> bool {
        let viewport = self.viewport.get_or_insert_with(Viewport3d::new);
        viewport.set_look(self.look);
        viewport.compile_shaders(render_state, ctx)
    }

    /// Change the display settings both views share.
    pub fn set_display(&mut self, display: Display3d) {
        let Display3d {
            style,
            look,
            outlines,
            background,
        } = display;
        (self.style, self.look, self.outlines, self.background) =
            (style, look, outlines, background);
    }
}

impl Serialize for View3d {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        View3d::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for View3d {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut view = View3d::deserialize(deserializer)?;
        let (mode, checkbox) = (view.saved_mode.take(), view.saved_checkbox.take());
        if let Some(outlines) = Outlines::saved(mode, checkbox, view.look.kind) {
            view.outlines = outlines;
        }
        Ok(view)
    }
}

/// The dihedral interaction the panel offers to add: refilled whenever the picked atoms change,
/// and not otherwise, so it never fights the user's typing.
#[derive(Debug, Default)]
struct TermDraft {
    /// The atoms it was filled for.
    picked: Vec<usize>,
    barrier: f64,
    periodicity: u8,
    phase: f64,
}

/// The V a new dihedral interaction starts with (kcal/mol): a little above the barrier to
/// turning ethane (about 3 kcal/mol), enough to matter against the force field.
const NEW_TERM_BARRIER: f64 = 5.0;

impl TermDraft {
    /// For `atoms`, whose dihedral is `phi` now: V = [`NEW_TERM_BARRIER`], n = 1 and the phase
    /// that makes the current geometry the minimum, so adding it changes nothing of the
    /// structure until V, n or δ is changed — it then holds the shape it has, softly.
    fn new(atoms: [usize; 4], phi: f64) -> Self {
        let term = PeriodicTorsion::with_minimum_at(atoms, NEW_TERM_BARRIER, 1, phi);
        Self {
            picked: atoms.to_vec(),
            barrier: term.barrier,
            periodicity: term.periodicity,
            phase: term.phase,
        }
    }

    fn term(&self, atoms: [usize; 4]) -> PeriodicTorsion {
        PeriodicTorsion {
            atoms,
            barrier: self.barrier,
            periodicity: self.periodicity,
            phase: self.phase,
        }
    }
}

/// A molecule taken hold of in the viewer.
struct Grab {
    /// The atom it was taken by: the drag is scaled at its depth, so it stays under the pointer.
    handle: usize,
    drag: MoleculeDrag,
    /// It holds the fixed atom, so it stays where it is.
    held: bool,
}

/// What a primary drag starting on `hover` with Shift (move) or Alt (turn) held would take
/// hold of, with the atom it is taken by: the molecule under the pointer, or from anywhere else
/// the molecules holding the `selected` atoms (those selected for deletion, else the picked
/// ones) — never the whole model, which would only look like the camera moving. `None` with
/// Ctrl held (which selects), without Shift or Alt, or with nothing to move: such a drag then
/// does nothing at all (see [`Held::moves_or_turns`]).
fn grab_reach(
    model: &Model3d,
    hover: Option<Hit>,
    held: Held,
    selected: &[usize],
) -> Option<(usize, Vec<usize>)> {
    if held.select || !held.moves_or_turns() {
        return None;
    }
    let on = match hover {
        Some(Hit::Atom(atom)) => Some(atom),
        Some(Hit::Bond(bond)) => Some(model.bonds.get(bond)?.begin),
        Some(Hit::Nothing) | None => None,
    };
    if let Some(handle) = on {
        return Some((handle, edit::separate_molecule(model, handle)?));
    }
    let handle = selected.iter().copied().find(|&a| a < model.atoms.len())?;
    let atoms: Vec<usize> = edit::molecules_of(model, selected.iter().copied())
        .into_iter()
        .collect();
    (atoms.len() < model.atoms.len()).then_some((handle, atoms))
}

/// What a drag of `delta` points does to the molecule held, seen through `basis`: it follows
/// the pointer in the plane of the screen, or with `turn` (Alt) turns like a trackball.
fn drag_motion(basis: &ScreenBasis, delta: egui::Vec2, turn: bool) -> Option<Motion> {
    let delta = [f64::from(delta.x), f64::from(delta.y)];
    if delta == [0.0, 0.0] {
        return None;
    }
    Some(if turn {
        Motion::Turn(place::drag_rotation(basis, delta))
    } else {
        Motion::Move(place::drag_translation(basis, delta))
    })
}

impl View3d {
    /// The screen's directions in the model's frame as the viewer last showed it (`None`
    /// before it has been shown): what 配座を保ったまま2Dへ sees the model through.
    pub fn view_axes(&self) -> Option<three_d::to_2d::ViewAxes> {
        self.viewport.as_ref().map(Viewport3d::view_axes)
    }

    /// The camera as seen from the centre of `model`, as the viewer last showed it (`None`
    /// before it has shown one): what a push is aimed by.
    pub fn screen_basis(&self, model: &Model3d) -> Option<ScreenBasis> {
        let viewport = self.viewport.as_ref()?;
        let size = viewport.shown_points()?;
        let coords: Vec<[f64; 3]> = model.atoms.iter().map(|a| a.pos).collect();
        let (centre, _) = three_d::push::spread(&coords, &[]);
        let rect = egui::Rect::from_min_size(Pos2::ZERO, size);
        Some(viewport.screen_basis(rect, centre))
    }

    /// Free the viewer's GPU texture (at exit).
    pub fn free(&mut self, render_state: &RenderState) {
        if let Some(viewport) = &mut self.viewport {
            viewport.free(render_state);
        }
        self.compare.free(render_state);
    }

    /// The view as last drawn, as a PNG with a transparent background (see
    /// [`Viewport3d::render_png`]).
    pub fn render_png(&mut self, render_state: &RenderState) -> Result<Vec<u8>, String> {
        match &mut self.viewport {
            Some(viewport) => viewport.render_png(render_state),
            None => Err(t!("three_d.error.not_shown").to_owned()),
        }
    }

    /// Where the camera is and the size the view was last shown at (points); `None` before
    /// the viewer has shown a model.
    pub fn camera(&self) -> Option<(CameraState, egui::Vec2)> {
        let viewport = self.viewport.as_ref()?;
        Some((viewport.camera_state(), viewport.shown_points()?))
    }

    /// Frame the whole model, as 全体表示 and a double-click on empty space do (nothing before
    /// the viewer has shown one).
    pub fn fit_view(&mut self) {
        if let Some(viewport) = &mut self.viewport {
            viewport.fit_view();
        }
    }

    /// When the viewer next loads a model, put the camera at `state` instead of framing the
    /// model (see [`Viewport3d::prefer_camera`]).
    pub fn prefer_camera(&mut self, state: Option<CameraState>) {
        self.viewport
            .get_or_insert_with(Viewport3d::new)
            .prefer_camera(state);
    }

    fn clashes_for(&mut self, model: &Model3d) -> &[Clash] {
        let coords = edit::coords(model);
        if self.clashes.0 != coords {
            let elements: Vec<&str> = model.atoms.iter().map(|a| a.element.as_str()).collect();
            self.clashes.1 = geom::clashes(&coords, &elements, &edit::graph(model));
            self.clashes.0 = coords;
        }
        &self.clashes.1
    }

    /// The model's hydrogen bonds and π-stacks (those inside it included), recomputed when its
    /// atoms move or its bonds change. A single model is small: this runs on the UI thread.
    fn contacts_for(&mut self, model: &Model3d) -> &Interactions {
        let key = (edit::coords(model), model.bonds.len());
        if self.contacts.0 != key {
            self.contacts.1 = interactions::of_model(model);
            self.contacts.0 = key;
        }
        &self.contacts.1
    }
}

/// The 3D view in the window's central area: the viewer and a line naming what it shows, or
/// why there is nothing to show. The controls are in the right panel ([`edit_panel`]).
///
/// The background is the view's, in both themes: the look's own (the standard look's is dark,
/// as a 3D model reads best on a dark ground) or the colour picked. What is drawn on it takes
/// the colours that read on it.
pub fn viewer_area(
    ui: &mut egui::Ui,
    _title: &str,
    mut doc: Option<&mut Document>,
    view: &mut View3d,
    render_state: Option<&RenderState>,
    out: &mut Vec<Command>,
) {
    // The look's own background, or the one picked.
    let ground = super::background::color(view.look.screen_background(view.background));
    let ink = theme::OnGround::of(ground);
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, ground);
    // Widgets to suit the ground too, or the light theme's white buttons carry light text.
    *ui.visuals_mut() = ink.visuals();
    ui.visuals_mut().override_text_color = Some(ink.text);

    if let Some(render_state) = render_state {
        view.compare.free_retired(render_state);
    }
    // Structures compared side by side, instead of the model.
    if let (Some(doc), Some(render_state)) = (doc.as_deref_mut(), render_state)
        && view.compare.is_open_for(doc)
    {
        compare_area(ui, doc, view, render_state, (ground, ink));
        return;
    }

    let running = doc.as_deref().is_some_and(|d| d.three_d.is_running());
    if running {
        running_overlay(ui, ground, ink);
    }

    let has_model = doc
        .as_deref()
        .is_some_and(|d| d.three_d.shown_model().is_some());
    match (doc, render_state) {
        (Some(doc), Some(render_state)) if has_model => {
            // The 3D edits' undo, redo and Escape, unless a field in the panel is being typed in.
            if ui.ctx().memory(|m| m.focused().is_none()) {
                shortcuts(ui, doc);
            }
            viewer(ui, doc, view, render_state, (ground, ink), out);
        }
        (doc, _) => {
            let doc = doc.as_deref();
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space((ui.available_height() / 2.0 - 60.0).max(0.0));
                    let state = doc.map(|d| &d.three_d.state);
                    let stale = doc.is_some_and(|d| d.three_d.is_stale(&d.editor.molecule));
                    summary(ui, state, stale, render_state.is_some(), ink);
                });
            });
        }
    }
}

/// The structures compared ([`super::compare`]) in the central area: Use puts one into the
/// model (one undoable step, as clicking its number in its list does), the model's pane then
/// showing it; × takes a pane out; Close and Esc leave the comparison.
fn compare_area(
    ui: &mut egui::Ui,
    doc: &mut Document,
    view: &mut View3d,
    render_state: &RenderState,
    looks: (Color32, theme::OnGround),
) {
    use super::compare::{Action, Source};
    let idle = !doc.three_d.is_running() && !doc.is_pushing();
    let usable: Vec<bool> = view
        .compare
        .items()
        .iter()
        .map(|item| idle && item.usable(doc))
        .collect();
    let display = view.display();
    let current = doc.three_d.model();
    match view
        .compare
        .show(ui, render_state, &display, looks, current, &usable)
    {
        Some(Action::Close) => view.compare.close(),
        Some(Action::Remove(i)) => view.compare.remove(i),
        Some(Action::Use(i)) => {
            let message = match view.compare.items().get(i).map(|item| item.source) {
                Some(Source::Dimer { rank, .. }) => super::dimer::apply(doc, rank),
                Some(Source::Conformer { rank, .. }) => super::conformer::apply(doc, rank),
                Some(Source::Model) | None => return,
            };
            doc.three_d.edit.report = Some((message, false));
        }
        None => {}
    }
}

/// While generation or optimisation runs: a small spinner in the viewer's top-left corner,
/// over the model, taking clicks only in its own area, on a plate of the `ground`.
fn running_overlay(ui: &egui::Ui, ground: Color32, ink: theme::OnGround) {
    let pos = ui.max_rect().left_top() + egui::vec2(10.0, 10.0);
    egui::Area::new(ui.scope_id().with("running3d"))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(ground.gamma_multiply(0.8))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            RichText::new(t!("three_d.view.working"))
                                .size(11.0)
                                .color(ink.text),
                        );
                    });
                });
        });
}

/// The 3D panel's tabs. Remembered with the settings: one a later version added reads as the
/// default (see [`crate::serde_compat`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub enum Tab3d {
    /// 表示: what is shown over the model, and the viewer's background.
    Display,
    /// モデル: the force field and the solvent, generating the model, and what it is.
    Model,
    /// 編集: editing the model by hand. The default: with a model it is what is wanted most
    /// (setting a bond length, an angle or a dihedral, restraints, deleting atoms); without
    /// one it cannot be opened, and モデル, where one is made, is shown instead.
    #[default]
    Edit,
    /// 外力: pushing the model out of shape while it relaxes.
    Push,
    /// スキャン: the parameter scan of the model ([`super::scan::panel`]).
    Scan,
    /// 配座探索: the conformational search of the model, its methods including the dimer
    /// search ([`super::conformer::panel`]).
    Conformers,
}
crate::serde_compat::lenient_unit_enum!(Tab3d);

impl Tab3d {
    pub const ALL: [Self; 6] = [
        Self::Display,
        Self::Model,
        Self::Edit,
        Self::Push,
        Self::Scan,
        Self::Conformers,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Display => t!("three_d.view.section_display"),
            Self::Model => t!("three_d.view.section_model"),
            Self::Edit => t!("three_d.view.section_edit"),
            Self::Push => t!("three_d.push.tab"),
            Self::Scan => t!("three_d.view.tab_scan"),
            Self::Conformers => t!("three_d.view.tab_conformers"),
        }
    }

    /// Whether it acts on the model shown, so that it is greyed out while there is none.
    pub fn needs_model(self) -> bool {
        !matches!(self, Self::Display | Self::Model)
    }

    /// Whether it is one of the searches, which need a wider panel than the others.
    pub fn is_search(self) -> bool {
        matches!(self, Self::Scan | Self::Conformers)
    }

    /// The tab shown while `self` is the one chosen: itself, or モデル while it needs a model
    /// and there is none (`has_model` is false). The choice stays for when there is one.
    pub fn shown(self, has_model: bool) -> Self {
        if self.needs_model() && !has_model {
            Self::Model
        } else {
            self
        }
    }
}

/// The 3D panel's tabs as [`panel::tabs`] draws them: those acting on the model greyed out,
/// saying why, while there is none.
fn panel_tabs(has_model: bool) -> Vec<panel::Tab<'static, Tab3d>> {
    Tab3d::ALL
        .into_iter()
        .map(|tab| {
            let why = (tab.needs_model() && !has_model).then(|| t!("three_d.view.tab_needs_model"));
            panel::Tab::new(tab, tab.label()).disabled_because(why)
        })
        .collect()
}

/// The right panel's contents in the 3D view, under its title, drawn in the app's own theme:
/// what stays in sight whichever tab is open ([`status`]), then the tabs — 表示 (what is shown
/// over the model and the viewer's background), モデル (the force field and generating the
/// model), 編集 (editing it by hand), 外力 (pushing it) and the searches run on it, スキャン,
/// and 配座探索, the dimer search one of its methods (with `searches`' state) — and the tab's
/// contents. The style, the look,
/// the outline, 構造最適化, 2D へ, undo and the picture are the toolbar's ([`super::menu`]), and
/// exporting and copying the model the menu bar's, not repeated here. Returns a message for the
/// status bar when a search's result was put into the model.
pub fn edit_panel(
    ui: &mut egui::Ui,
    mut doc: Option<&mut Document>,
    view: &mut View3d,
    searches: &mut super::Searches,
    out: &mut Vec<Command>,
) -> Option<String> {
    let ink = Ink::of(ui);
    let has_model = doc
        .as_deref()
        .is_some_and(|d| d.three_d.shown_model().is_some());
    status(ui, doc.as_deref_mut(), &ink, out);
    let shown = view.tab.shown(has_model);
    if let Some(tab) = panel::tabs(ui, shown, &panel_tabs(has_model)) {
        view.tab = tab;
    }
    let mut message = None;
    panel::scroll(ui, shown, |ui| match (shown, doc) {
        (Tab3d::Display, doc) => {
            ui.horizontal_wrapped(|ui| {
                ui.toggle_value(&mut view.numbers, t!("three_d.view.atom_numbers"))
                    .on_hover_text(t!("three_d.view.atom_numbers_tip"));
                let mut clashes = !view.hide_clashes;
                if ui
                    .toggle_value(&mut clashes, t!("three_d.view.show_clashes"))
                    .on_hover_text(t!("three_d.view.show_clashes_tip"))
                    .changed()
                {
                    view.hide_clashes = !clashes;
                }
            });
            contacts::toggles(ui, &mut view.interactions);
            super::background::row(ui, view.background, view.look, ink.muted, out);
            if let Some(doc) = doc {
                segments::section(ui, doc, &mut view.segments_ui, &ink, out);
            }
        }
        (Tab3d::Model, doc) => model_section(ui, doc.as_deref(), &ink, out),
        (Tab3d::Edit, Some(doc)) => {
            // Not while a push moves the model.
            let pushing = doc.is_pushing();
            ui.add_enabled_ui(!pushing, |ui| tools(ui, doc, view, &ink));
        }
        (Tab3d::Push, Some(doc)) => push_section(ui, doc, &mut view.push, &ink, out),
        (Tab3d::Scan, doc) => {
            let scan = &mut searches.scan;
            message = super::scan::panel(ui, scan, doc, super::ViewMode::ThreeD, out);
        }
        (Tab3d::Conformers, doc) => {
            let (conformers, dimers) = (&mut searches.conformers, &mut searches.dimers);
            // The lists mark the structures compared.
            let key = doc.as_deref().map(|d| d.key);
            dimers.compared = doc
                .as_deref()
                .map(|d| view.compare.dimer_ranks(d))
                .unwrap_or_default();
            conformers.compared = doc
                .as_deref()
                .map(|d| view.compare.conformer_ranks(d))
                .unwrap_or_default();
            message = super::conformer::panel(ui, conformers, dimers, doc);
            // A comparison asked for in either list.
            let asked = [dimers.compare.take(), conformers.compare.take()];
            for request in asked.into_iter().flatten() {
                let Some(key) = key else { continue };
                match request {
                    super::compare::CompareRequest::Toggle(item) => view.compare.toggle(key, item),
                    super::compare::CompareRequest::Show(items) => view.compare.open(key, items),
                }
            }
        }
        // Not shown without a model, so not without a document.
        (Tab3d::Edit | Tab3d::Push, None) => {}
    });
    message
}

/// What the 3D panel keeps in sight above its tabs: a running generation or optimisation (or
/// why it failed), a running soft-core build and a running push with their Cancel and Stop,
/// that the drawing has changed since the model was made, the atoms picked and the fixed one,
/// what the picked atoms measure, and what the last edit reported.
fn status(ui: &mut egui::Ui, doc: Option<&mut Document>, ink: &Ink, out: &mut Vec<Command>) {
    let Some(doc) = doc else { return };
    // One row for these, there also while it says nothing: what is under it stays put when work
    // starts and ends.
    let top = ui.cursor().top();
    ui.horizontal_wrapped(|ui| {
        let mut working = false;
        if let JobState::Running(task) = &doc.three_d.state {
            working = true;
            ui.spinner();
            ui.label(ink.muted(task.running_label()));
        }
        if let Some(run) = doc
            .softcore
            .as_ref()
            .filter(|r| r.is_running() && r.target == crate::softcore::Target::Model)
        {
            working = true;
            ui.spinner();
            ui.label(ink.muted(&t!("softcore.running", stage = run.stage_label())));
            if ui.add(Button::new(t!("common.cancel")).small()).clicked() {
                out.push(Command::CancelSoftCore);
            }
        }
        if let Some(run) = doc.push.as_ref().filter(|r| r.is_running()) {
            working = true;
            ui.spinner();
            ui.label(ink.muted(&t!("three_d.push.status.started", kind = run.kind.label())));
            if ui
                .add(Button::new(t!("three_d.push.stop")).small())
                .on_hover_text(t!("three_d.push.stop_tip"))
                .clicked()
            {
                out.push(Command::StopPush);
            }
        }
        if working {
            return;
        }
        if let JobState::Failed(message) = &doc.three_d.state {
            ui.label(RichText::new(message).size(11.0).color(ink.warn));
        }
        if doc.three_d.shown_model().is_some() && doc.three_d.is_stale(&doc.editor.molecule) {
            ui.label(
                RichText::new(t!("three_d.view.stale"))
                    .size(11.0)
                    .color(ink.warn),
            )
            .on_hover_text(t!("three_d.view.stale_tip"));
        }
    });
    // An empty row, or one of small text alone, is lower than one with a spinner.
    let full = top + ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
    ui.add_space((full - ui.cursor().top()).max(0.0));
    // Greyed out, but there, while a push or a job works on the model.
    let editable = !doc.is_pushing() && !doc.three_d.is_running();
    if let Some((model, edit3d)) = doc.three_d.picked_model_and_edit() {
        ui.add_enabled_ui(editable, |ui| {
            selection_row(ui, model, edit3d, ink);
            measure_row(ui, model, &edit3d.picked, ink);
        });
        if let Some((text, problem)) = &edit3d.report {
            let color = if *problem { ink.warn } else { ink.muted };
            ui.label(RichText::new(text).size(11.0).color(color));
        }
    }
}

/// Text colours for the panel, readable on the light and the dark theme alike.
struct Ink {
    muted: Color32,
    warn: Color32,
    pick: Color32,
    select: Color32,
    anchor: Color32,
    clash: Color32,
}

impl Ink {
    fn of(ui: &egui::Ui) -> Self {
        if ui.visuals().dark_mode {
            Self {
                muted: dark::MUTED,
                warn: theme::ORANGE_ON_DARK,
                pick: PICK_STROKE,
                select: SELECT_STROKE,
                anchor: ANCHOR_STROKE,
                clash: CLASH_STROKE,
            }
        } else {
            Self {
                muted: theme::light::MUTED,
                warn: theme::ORANGE_TEXT,
                pick: theme::ORANGE_TEXT,
                select: SELECT_ON_LIGHT,
                anchor: ANCHOR_ON_LIGHT,
                clash: CLASH_ON_LIGHT,
            }
        }
    }

    fn muted(&self, text: &str) -> RichText {
        RichText::new(text).size(11.0).color(self.muted)
    }
}

/// The viewer, with picking, the wheel, and the labels drawn over it.
fn viewer(
    ui: &mut egui::Ui,
    doc: &mut Document,
    view: &mut View3d,
    render_state: &RenderState,
    (ground, ink): (Color32, theme::OnGround),
    out: &mut Vec<Command>,
) {
    // A push moves the model meanwhile: it is not edited by hand then.
    let pushing = doc.is_pushing();
    // Floor's plate, shown while Floor is chosen, always against the atoms pushed: a drag that
    // starts on it (and not on an atom) brings it at them from the side of the pointer — while
    // a push runs too.
    let plate = doc.plate.filter(|_| view.push.kind == PushKind::Floor);
    let running_pushed = doc
        .push
        .as_ref()
        .filter(|r| r.is_running())
        .map(|r| r.pushed.clone());
    let job = &mut doc.three_d;
    let editable = !job.is_running() && !pushing;
    let Some(model) = job.shown_model() else {
        return;
    };
    let display = view.display();
    let viewport = view.viewport.get_or_insert_with(Viewport3d::new);
    viewport.set_display(&display, ground);
    if viewport.show_compiling(ui, render_state) {
        return;
    }
    viewport.sync(Some(model));
    viewport.set_segments(&job.edit.segments);
    // With Ctrl held a drag draws the selection rectangle instead of turning the view; with
    // Shift or Alt it moves or turns the molecule it starts on, or else the selected ones.
    if !editable {
        view.band = None;
        view.grab = None;
    }
    let held_down = input::held(ui);
    let (down, pressed, pointer) = ui.input(|i| {
        (
            i.pointer.primary_down(),
            i.pointer.primary_pressed(),
            i.pointer.hover_pos(),
        )
    });
    if !down || pressed {
        view.over_plate = match (plate, view.shown_rect, pointer) {
            (Some(plate), Some(rect), Some(at)) => {
                !held_down.select
                    && !matches!(view.hover, Some(Hit::Atom(_) | Hit::Bond(_)))
                    && plate_contains(&plate, at, |p| viewport.project(rect, p))
            }
            _ => false,
        };
    }
    let plate_reach = plate.is_some()
        && view.band.is_none()
        && view.grab.is_none()
        && (view.plate_grab || view.over_plate);
    let reach = (editable && !plate_reach && view.band.is_none() && view.grab.is_none())
        .then(|| grab_reach(model, view.hover, held_down, &job.edit.delete_targets()))
        .flatten();
    viewport.claim_drag(
        plate_reach
            || editable
                && (view.band.is_some()
                    || view.grab.is_some()
                    || held_down.select
                    || reach.is_some()),
    );

    let picked = job.edit.picked.clone();
    let terms = job.edit.active_torsion_terms(model.atoms.len());
    let selected: Vec<usize> = job.edit.selected.iter().copied().collect();
    let anchor = job.edit.anchor;
    // A molecule holding the fixed atom is not moved.
    let held = matches!((&reach, anchor), (Some((_, atoms)), Some(a)) if atoms.contains(&a));
    // The molecule in hand, or the one a drag from here would take: shown as what moves.
    let carried: Vec<usize> = match (&view.grab, &reach) {
        (Some(grab), _) if !grab.held => grab.drag.atoms().to_vec(),
        (None, Some((_, atoms))) if !held => atoms.clone(),
        _ => Vec::new(),
    };
    let cursor = match (&view.grab, &reach) {
        _ if view.plate_grab => Some(egui::CursorIcon::Grabbing),
        _ if plate_reach => Some(egui::CursorIcon::Grab),
        (Some(grab), _) if !grab.held => Some(egui::CursorIcon::Grabbing),
        (None, Some(_)) if !held => Some(egui::CursorIcon::Grab),
        (None, None) => None,
        _ => Some(egui::CursorIcon::NotAllowed),
    };
    let rotor = editable
        .then(|| edit::picked_rotor(model, &picked))
        .flatten();
    let moving: Vec<usize> = rotor
        .and_then(|(b, c)| geom::moving_side(&edit::graph(model), b, c, anchor).ok())
        .map(|(_, side)| side)
        .unwrap_or_default();
    let model = model.clone();
    let clashes = if view.hide_clashes {
        Vec::new()
    } else {
        view.clashes_for(&model).to_vec()
    };
    let clash_atoms: Vec<usize> = clashes.iter().flat_map(|c| [c.a, c.b]).collect();
    let anchor_list: Vec<usize> = anchor.into_iter().collect();
    let viewport = view.viewport.get_or_insert_with(Viewport3d::new);
    viewport.set_highlights(
        exclusive_groups(&[
            (&anchor_list, ANCHOR_COLOR),
            (&picked, PICK_COLOR),
            (&selected, SELECT_COLOR),
            (&clash_atoms, CLASH_COLOR),
            (&moving, MOVING_COLOR),
            (&carried, MOVING_COLOR),
        ]),
        rotor.map(|(b, c)| vec![(b, c)]).unwrap_or_default(),
    );

    let frame = match viewport.show(ui, render_state, rotor.is_some()) {
        Ok(frame) => frame,
        Err(e) => {
            ui.label(RichText::new(t!("three_d.view.render_failed", error = e)).color(ink.warn));
            return;
        }
    };
    let show = view.interactions;
    if show.any() {
        view.contacts_for(&model);
        if let Some(viewport) = &view.viewport {
            contacts::draw(
                &ui.painter_at(frame.rect),
                |p| viewport.project(frame.rect, p),
                |a| model.atoms.get(a).map(|a| a.pos),
                &view.contacts.1,
                show,
            );
        }
    }
    let viewport = view.viewport.get_or_insert_with(Viewport3d::new);
    overlay(
        ui,
        viewport,
        &frame,
        &model,
        &picked,
        anchor,
        &clashes,
        &terms,
        view.numbers.then_some(ink.muted),
    );
    view.shown_rect = Some(frame.rect);
    // The atoms Floor's plate is against: those of the running push, or those it would push.
    let plate_atoms = running_pushed.unwrap_or_else(|| selected.clone());
    let coords: Vec<[f64; 3]> = model.atoms.iter().map(|a| a.pos).collect();
    if view.push.kind == PushKind::Floor {
        // Against the atoms as they now are (first below them on the screen); a running push
        // keeps its plate where it is until it is dragged.
        let plate = match doc.plate {
            Some(plate) if pushing => plate,
            Some(plate) => plate.against(&coords, &plate_atoms),
            None => {
                let (centre, _) = three_d::push::spread(&coords, &plate_atoms);
                let basis = viewport.screen_basis(frame.rect, centre);
                Plate::touching(&coords, &plate_atoms, geom::scale(basis.up, -1.0))
            }
        };
        doc.plate = Some(plate);
        draw_plate(
            &ui.painter_at(frame.rect),
            |p| viewport.project(frame.rect, p),
            &plate,
            view.plate_grab || plate_reach,
        );
    }
    // The push follows the camera, and shows where it acts.
    if let Some(run) = doc.push.as_mut().filter(|r| r.is_running()) {
        let coords: Vec<[f64; 3]> = model.atoms.iter().map(|a| a.pos).collect();
        let (centre, _) = three_d::push::spread(&coords, &[]);
        run.steer(&viewport.screen_basis(frame.rect, centre), &view.push);
        push_overlay(
            &ui.painter_at(frame.rect),
            |p| viewport.project(frame.rect, p),
            &coords,
            run,
            &view.push,
        );
        ui.ctx().request_repaint();
    }
    if !down || pressed {
        view.hover = frame.hovered;
    }
    if let Some(cursor) = cursor {
        ui.ctx().set_cursor_icon(cursor);
    }
    // A drag carries the molecule it took hold of; otherwise the rectangle follows it, and
    // letting go selects the atoms inside it.
    let mut banded = Vec::new();
    let mut motion = None;
    let mut released = None;
    let mut aimed = None;
    if frame.drag.is_some() && plate_reach {
        view.plate_grab = true;
        // The plate comes at the atoms from the pointer's side, across the screen.
        let (centre, _) = three_d::push::spread(&coords, &plate_atoms);
        let pointer = ui.input(|i| i.pointer.latest_pos());
        if let (Some(from), Some(pointer)) = (viewport.project(frame.rect, centre), pointer) {
            let basis = viewport.screen_basis(frame.rect, centre);
            aimed = plate_toward(&basis, pointer - from)
                .map(|normal| Plate::touching(&coords, &plate_atoms, normal));
        }
    } else if let Some(delta) = frame.drag {
        if view.grab.is_none()
            && let Some((handle, atoms)) = reach
        {
            view.grab = Some(Grab {
                handle,
                drag: MoleculeDrag::new(atoms),
                held,
            });
        }
        if let Some(grab) = &view.grab {
            motion = model.atoms.get(grab.handle).and_then(|atom| {
                let basis = viewport.screen_basis(frame.rect, atom.pos);
                drag_motion(&basis, delta, held_down.turn)
            });
        } else {
            let (origin, pointer) =
                ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos()));
            view.band = match view.band {
                Some((start, end)) => Some((start, pointer.unwrap_or(end + delta))),
                None => origin.map(|start| (start, pointer.unwrap_or(start + delta))),
            };
        }
    } else {
        view.plate_grab = false;
        released = view.grab.take();
        if let Some((start, end)) = view.band.take() {
            let area = egui::Rect::from_two_pos(start, end);
            banded = atoms_inside(&model.atoms, area, |p| viewport.project(frame.rect, p));
        }
    }
    if let Some(band) = view.band {
        draw_band(ui, frame.rect, band);
    }
    if let Some(plate) = aimed {
        set_plate(doc, plate);
    }
    if editable {
        carry(doc, view.grab.as_mut(), motion, released);
        react(ui, doc, &frame, rotor, banded);
    }
    context_menu(ui, doc, view, &frame, editable, out);
}

/// Put Floor's plate at `plate`, and a running push onto it.
fn set_plate(doc: &mut Document, plate: Plate) {
    doc.plate = Some(plate);
    if let Some(run) = doc.push.as_mut() {
        run.set_plate(plate);
    }
}

/// The normal of a plate that comes at the atoms from `offset` (screen points, y down) away
/// from their middle on the screen seen through `basis`: across the screen, toward the
/// pointer. `None` with the pointer on their middle.
fn plate_toward(basis: &ScreenBasis, offset: egui::Vec2) -> Option<[f64; 3]> {
    if offset.length() < 4.0 {
        return None;
    }
    let across = geom::add(
        geom::scale(basis.right, f64::from(offset.x)),
        geom::scale(basis.up, -f64::from(offset.y)),
    );
    geom::unit(across)
}

/// How near the plate's outline or its handle (points) a press takes hold of it: seen edge
/// on, the plate is no more than a line.
const PLATE_REACH: f32 = 8.0;
const HANDLE_RADIUS: f32 = 7.0;

/// Whether the screen point `at` is on `plate` as drawn through `project`: inside it, near its
/// outline, or on its handle.
fn plate_contains(plate: &Plate, at: Pos2, project: impl Fn([f64; 3]) -> Option<Pos2>) -> bool {
    let Some(corners) = plate
        .corners()
        .iter()
        .map(|&c| project(c))
        .collect::<Option<Vec<Pos2>>>()
    else {
        return false;
    };
    if project(plate.point).is_some_and(|p| p.distance(at) <= HANDLE_RADIUS + 3.0) {
        return true;
    }
    let near_edge = (0..corners.len()).any(|i| {
        let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
        let ab = b - a;
        let t = ((at - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
        (a + ab * t).distance(at) <= PLATE_REACH
    });
    if near_edge {
        return true;
    }
    // Even-odd: a ray to the right crosses the outline an odd number of times from inside.
    let mut inside = false;
    for (i, a) in corners.iter().enumerate() {
        let b = corners[(i + 1) % corners.len()];
        if (a.y > at.y) != (b.y > at.y) {
            let x = a.x + (at.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if at.x < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// Floor's plate over the viewer: a translucent square with the way the atoms fall onto it,
/// brighter when `active` (under the pointer or in hand).
fn draw_plate(
    painter: &egui::Painter,
    project: impl Fn([f64; 3]) -> Option<Pos2>,
    plate: &Plate,
    active: bool,
) {
    let Some(corners) = plate
        .corners()
        .iter()
        .map(|&c| project(c))
        .collect::<Option<Vec<Pos2>>>()
    else {
        return;
    };
    let fill = PUSH_STROKE.gamma_multiply(if active { 0.28 } else { 0.16 });
    let width = if active { 2.5 } else { 1.5 };
    painter.add(egui::Shape::convex_polygon(
        corners,
        fill,
        Stroke::new(width, PUSH_STROKE),
    ));
    // The fall: an arrow onto the plate's middle, along its normal, and the handle there.
    let above = geom::sub(plate.point, geom::scale(plate.normal, 2.0));
    if let (Some(from), Some(to)) = (project(above), project(plate.point)) {
        painter.arrow(from, to - from, Stroke::new(2.0, PUSH_STROKE));
        painter.circle(
            to,
            HANDLE_RADIUS,
            PUSH_STROKE.gamma_multiply(if active { 0.9 } else { 0.6 }),
            Stroke::new(1.5, Color32::WHITE),
        );
    }
}

/// The menu a right click on the background opens (a right click on an atom fixes it, see
/// [`react`]): 配座を保ったまま2Dへ, and New segment from the selection while atoms are selected.
/// A right click on a bond opens it too, with Split here, which cuts the bond's segment there
/// (see [`three_d::segments`]); `editable` is whether the model can be changed now.
fn context_menu(
    ui: &egui::Ui,
    doc: &Document,
    view: &mut View3d,
    frame: &Frame3d,
    editable: bool,
    out: &mut Vec<Command>,
) {
    let bond = match frame.secondary {
        Some(Hit::Bond(b)) => doc.three_d.shown_model().and_then(|m| m.bonds.get(b)),
        _ => None,
    };
    let opened = frame.secondary == Some(Hit::Nothing) || bond.is_some();
    if opened {
        view.context_at = ui.input(|i| i.pointer.interact_pos());
        view.context_bond = bond.map(|b| (b.begin, b.end));
    }
    let Some(at) = view.context_at else {
        return;
    };
    let on_bond = view.context_bond;
    let has_selection = !doc.three_d.edit.selected.is_empty();
    let refusal = three_d::to_2d::availability(&doc.three_d, &doc.editor.molecule).err();
    let shown = egui::Popup::new(
        ui.scope_id().with("view3d_context"),
        ui.ctx().clone(),
        at,
        ui.layer_id(),
    )
    .kind(egui::PopupKind::Menu)
    .open_memory(opened.then_some(egui::SetOpenCommand::Bool(true)))
    .show(|ui| {
        if let Some((a, b)) = on_bond {
            let split = ui
                .add_enabled(editable, Button::new(t!("three_d.segments.split_here")))
                .on_hover_text(t!("three_d.segments.split_here_tip"));
            if split.clicked() {
                out.push(Command::Segments(three_d::segments::Action::Split(a, b)));
                ui.close();
            }
        } else {
            conformation_to_2d_button(ui, refusal, out);
        }
        if has_selection
            && ui
                .add_enabled(editable, Button::new(t!("three_d.segments.from_selection")))
                .on_hover_text(t!("three_d.segments.from_selection_tip"))
                .clicked()
        {
            out.push(Command::Segments(three_d::segments::Action::FromSelection));
            ui.close();
        }
    });
    if shown.is_none() {
        view.context_at = None;
        view.context_bond = None;
    }
}

/// 配座を保ったまま2Dへ, greyed out with the reason when it cannot be done
/// ([`three_d::to_2d::availability`]).
fn conformation_to_2d_button(
    ui: &mut egui::Ui,
    refusal: Option<three_d::to_2d::Refusal>,
    out: &mut Vec<Command>,
) {
    let button = ui.add_enabled(refusal.is_none(), Button::new(t!("three_d.to_2d.menu")));
    if conformation_to_2d_tip(button, refusal).clicked() {
        out.push(Command::ConformationTo2d);
        ui.close();
    }
}

/// A 配座を保ったまま2Dへ button's tip: why it cannot be done when it is greyed out
/// (`refusal`), what it does otherwise. The viewer's context menu and the toolbar both show it.
pub fn conformation_to_2d_tip(
    button: egui::Response,
    refusal: Option<three_d::to_2d::Refusal>,
) -> egui::Response {
    match refusal {
        Some(why) => button.on_disabled_hover_text(why.to_string()),
        None => button.on_hover_text(t!("three_d.to_2d.tip")),
    }
}

/// Move the molecule in hand by this frame's `motion` (or say why it stays), and close the
/// drag that was `released`.
fn carry(
    doc: &mut Document,
    grab: Option<&mut Grab>,
    motion: Option<Motion>,
    released: Option<Grab>,
) {
    let Some((model, edit3d)) = doc.three_d.model_and_edit() else {
        return;
    };
    if let (Some(grab), Some(motion)) = (grab, motion) {
        if grab.held {
            edit3d.report = Some((t!("three_d.view.molecule_fixed").to_owned(), true));
        } else {
            edit::drag_molecule(model, edit3d, &mut grab.drag, motion);
        }
    }
    if let Some(grab) = released {
        edit::finish_molecule_drag(model, edit3d, &grab.drag);
    }
}

/// The selection rectangle from `start` to `end` (a Ctrl+drag), over the viewer in `rect`: the
/// 3D view's and the assembly view's.
pub(super) fn draw_band(ui: &egui::Ui, rect: egui::Rect, (start, end): (Pos2, Pos2)) {
    ui.painter_at(rect).rect(
        egui::Rect::from_two_pos(start, end),
        0.0,
        SELECT_STROKE.gamma_multiply(0.15),
        Stroke::new(1.0, SELECT_STROKE),
        egui::StrokeKind::Inside,
    );
}

/// The `atoms` drawn inside `area` of the screen, in front of the camera.
pub(super) fn atoms_inside(
    atoms: &[three_d::Atom3d],
    area: egui::Rect,
    project: impl Fn([f64; 3]) -> Option<Pos2>,
) -> Vec<usize> {
    atoms
        .iter()
        .enumerate()
        .filter(|(_, atom)| project(atom.pos).is_some_and(|p| area.contains(p)))
        .map(|(i, _)| i)
        .collect()
}

/// Act on this frame's clicks and wheel, and on the atoms a selection rectangle took in.
fn react(
    ui: &egui::Ui,
    doc: &mut Document,
    frame: &Frame3d,
    rotor: Option<(usize, usize)>,
    banded: Vec<usize>,
) {
    let Some((model, edit3d)) = doc.three_d.model_and_edit() else {
        return;
    };
    edit3d.selected.extend(banded);
    // With Ctrl a click selects for deletion instead of picking for a measurement.
    let select = input::held(ui).select;
    match frame.primary {
        Some(Hit::Atom(i)) if select => edit3d.toggle_selected(i),
        Some(Hit::Bond(b)) if select => {
            if let Some(bond) = model.bonds.get(b) {
                edit3d.toggle_selected_bond(bond.begin, bond.end);
            }
        }
        Some(Hit::Nothing) if select => {}
        Some(Hit::Atom(i)) => {
            edit3d.toggle_pick(i);
            edit3d.report = None;
        }
        Some(Hit::Bond(b)) => {
            if let Some(bond) = model.bonds.get(b) {
                edit3d.pick_bond(bond.begin, bond.end);
                edit3d.report = None;
            }
        }
        Some(Hit::Nothing) => {
            edit3d.clear_picks();
            edit3d.selected.clear();
        }
        None => {}
    }
    match frame.secondary {
        Some(Hit::Atom(i)) => edit3d.toggle_anchor(i),
        Some(Hit::Nothing) => edit3d.anchor = None,
        _ => {}
    }
    if rotor.is_some() && frame.wheel_notches.abs() > f32::EPSILON {
        let step = match input::held(ui).step() {
            Step::Fine => STEP_FINE,
            Step::Normal => STEP,
            Step::Coarse => STEP_COARSE,
        };
        edit::rotate_picked(model, edit3d, step * f64::from(frame.wheel_notches));
    }
}

/// Labels over the viewer: picked atoms numbered in order with the measurement between them,
/// the fixed atom, clashes, and the atom under the pointer, each on a dark plate so it reads
/// over any atom colour and any background; and with `numbers` every atom's number, straight
/// on the model in that colour (one that reads on the background).
#[allow(clippy::too_many_arguments)]
fn overlay(
    ui: &egui::Ui,
    viewport: &Viewport3d,
    frame: &Frame3d,
    model: &Model3d,
    picked: &[usize],
    anchor: Option<usize>,
    clashes: &[Clash],
    terms: &[PeriodicTorsion],
    numbers: Option<Color32>,
) {
    let painter = ui.painter_at(frame.rect);
    let at = |i: usize| {
        model
            .atoms
            .get(i)
            .and_then(|a| viewport.project(frame.rect, a.pos))
    };
    let font = egui::FontId::proportional(11.0);
    let tag = |pos: Pos2, text: String, color: Color32| {
        let galley = painter.layout_no_wrap(text, font.clone(), color);
        let r = egui::Rect::from_min_size(pos, galley.size()).expand2(vec2(4.0, 1.0));
        painter.rect_filled(r, 3.0, LABEL_BACK);
        painter.galley(pos, galley, color);
    };

    if let Some(color) = numbers {
        for i in 0..model.atoms.len() {
            if let Some(p) = at(i) {
                let galley = painter.layout_no_wrap(
                    (i + 1).to_string(),
                    egui::FontId::proportional(9.5),
                    color,
                );
                painter.galley(p - galley.size() / 2.0, galley, color);
            }
        }
    }

    // Clashes: a dashed red line between the pair, the worst few with their distance.
    for (n, clash) in clashes.iter().enumerate().take(40) {
        if let (Some(p), Some(q)) = (at(clash.a), at(clash.b)) {
            painter.add(egui::Shape::dashed_line(
                &[p, q],
                Stroke::new(1.5, CLASH_STROKE),
                4.0,
                3.0,
            ));
            if n < 5 {
                tag(
                    p.lerp(q, 0.5) + vec2(4.0, -8.0),
                    format!("{:.2} Å", clash.distance),
                    CLASH_STROKE,
                );
            }
        }
    }

    // The dihedral interactions: their atoms in order, joined, with their number in the panel's
    // list and the dihedral now.
    let coords = edit::coords(model);
    for (n, term) in terms.iter().enumerate() {
        let points: Vec<Pos2> = term.atoms.iter().filter_map(|&i| at(i)).collect();
        let (true, Some(phi)) = (points.len() == 4, term.measure(&coords)) else {
            continue;
        };
        painter.add(egui::Shape::dashed_line(
            &points,
            Stroke::new(1.5, TERM_STROKE),
            2.0,
            3.0,
        ));
        let centre = points
            .iter()
            .fold(Pos2::ZERO, |acc, p| acc + p.to_vec2() / 4.0);
        tag(
            centre + vec2(6.0, -18.0),
            format!("φ{} {phi:.1}°", n + 1),
            TERM_STROKE,
        );
    }

    // The picked atoms in order, joined, with what they measure.
    let points: Vec<Pos2> = picked.iter().filter_map(|&i| at(i)).collect();
    if points.len() == picked.len() {
        if points.len() >= 2 {
            painter.add(egui::Shape::dashed_line(
                &points,
                Stroke::new(1.5, PICK_STROKE),
                5.0,
                3.0,
            ));
        }
        for (n, (&i, &p)) in picked.iter().zip(&points).enumerate() {
            tag(
                p + vec2(7.0, -16.0),
                format!("{} {}", n + 1, edit::atom_label(model, i)),
                PICK_STROKE,
            );
        }
        if let Some(measure) = Measure::of(picked, &edit::coords(model)) {
            let centre = points
                .iter()
                .fold(Pos2::ZERO, |acc, p| acc + p.to_vec2() / points.len() as f32);
            tag(centre + vec2(6.0, 6.0), measure.to_string(), Color32::WHITE);
        }
    }
    if let Some(p) = anchor.and_then(at) {
        tag(
            p + vec2(7.0, 4.0),
            t!("three_d.view.fixed").to_owned(),
            ANCHOR_STROKE,
        );
    }

    // The atom under the pointer, with its distance from the last one picked.
    if let Some(Hit::Atom(i)) = frame.hovered
        && let Some(pointer) = ui.ctx().pointer_hover_pos()
    {
        let mut text = edit::atom_label(model, i);
        if let Some(&last) = picked.last()
            && last != i
        {
            text.push_str(&format!("  {:.3} Å", model.distance(last, i)));
        }
        tag(pointer + vec2(14.0, 10.0), text, dark::TEXT);
    }
}

/// Undo/redo, deleting the selected atoms and clearing the selection from the keyboard while
/// the pointer is over the panel.
fn shortcuts(ui: &egui::Ui, doc: &mut Document) {
    if doc.three_d.is_running() {
        return;
    }
    // A push stops for an undo or a deletion, which then act on the model it leaves.
    let pushing = doc.is_pushing();
    let ViewerKeys {
        undo,
        redo,
        escape,
        delete,
    } = ViewerKeys::take(ui.ctx());
    if pushing && (undo || redo || delete) {
        doc.finish_push();
    }
    if let Some((model, edit3d)) = doc.three_d.model_and_edit() {
        if undo {
            history(model, edit3d, false);
        }
        if redo {
            history(model, edit3d, true);
        }
        if delete {
            let targets = edit3d.delete_targets();
            edit::delete_atoms(model, edit3d, &targets);
        }
        if escape {
            edit3d.clear_picks();
            edit3d.selected.clear();
        }
    }
}

/// The 外力 tab: the kind of push, its direction (Dryer) and strength, what it acts on, and
/// starting it (a running one is stopped above the tabs, see [`status`]). The strength and
/// direction steer a running push.
fn push_section(
    ui: &mut egui::Ui,
    doc: &Document,
    settings: &mut crate::push::Settings,
    ink: &Ink,
    out: &mut Vec<Command>,
) {
    use crate::three_d::push::MIN_STRENGTH;
    let running = doc.is_pushing();
    if let Some(run) = doc.push.as_ref().filter(|r| r.is_running()) {
        // A running push keeps its kind.
        settings.kind = run.kind;
    }
    ui.add_enabled_ui(!running, |ui| {
        ui.horizontal_wrapped(|ui| {
            for kind in PushKind::ALL {
                ui.selectable_value(&mut settings.kind, kind, kind.label())
                    .on_hover_text(kind.tip());
            }
        });
    });
    let kind = settings.kind;
    if kind == PushKind::Dryer {
        ui.horizontal(|ui| {
            direction_pad(ui, &mut settings.angle);
            ui.label(ink.muted(t!("three_d.push.direction_hint")));
        });
    }
    if kind == PushKind::Floor {
        ui.label(ink.muted(t!("three_d.push.plate_hint")));
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(ink.muted(t!("three_d.push.strength")));
        let unit = match kind {
            PushKind::Spin => " kcal/mol/Å²",
            PushKind::Dryer | PushKind::Floor => " kcal/mol/Å",
        };
        let strength = settings.strength_mut();
        *strength = strength.clamp(MIN_STRENGTH, kind.max_strength());
        ui.add(
            egui::Slider::new(strength, MIN_STRENGTH..=kind.max_strength())
                .logarithmic(true)
                .max_decimals(1)
                .suffix(unit),
        )
        .on_hover_text(t!("three_d.push.strength_tip"));
    });

    let edit3d = &doc.three_d.edit;
    let selected = edit3d.selected.len();
    let refusal =
        (selected == 0 && !kind.works_on_everything()).then(|| t!("three_d.push.select_first"));
    let targets = if selected > 0 {
        t!("three_d.push.targets_selected", count = selected)
    } else {
        t!("three_d.push.targets_all").to_owned()
    };
    match refusal {
        Some(why) => ui.label(RichText::new(why).size(11.0).color(ink.warn)),
        None => ui.label(ink.muted(&targets)),
    };
    if kind == PushKind::Spin
        && let Some(model) = doc.three_d.shown_model()
    {
        let centre = match edit3d.picked.last() {
            Some(&atom) => t!(
                "three_d.push.centre_atom",
                atom = edit::atom_label(model, atom)
            ),
            None => t!("three_d.push.centre_middle").to_owned(),
        };
        ui.label(ink.muted(&centre));
    }

    // While it runs, its Stop is above the tabs ([`status`]).
    if !running {
        let can = doc.three_d.model().is_some() && !doc.three_d.is_running();
        let button = ui
            .add_enabled(
                can && refusal.is_none(),
                Button::new(t!("three_d.push.start")),
            )
            .on_hover_text(kind.tip());
        let button = match refusal {
            Some(why) => button.on_disabled_hover_text(why),
            None => button,
        };
        if button.clicked() {
            out.push(Command::StartPush);
        }
    }
}

/// A dial for the Dryer's direction on the screen, `angle` degrees anticlockwise from the
/// right: a click or a drag points it at the pointer, in steps of 15°.
fn direction_pad(ui: &mut egui::Ui, angle: &mut f64) {
    let size = 44.0;
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), egui::Sense::click_and_drag());
    let centre = rect.center();
    if let Some(pointer) = response.interact_pointer_pos()
        && (response.clicked() || response.dragged())
    {
        let d = pointer - centre;
        if d.length() > 2.0 {
            let degrees = f64::from(-d.y).atan2(f64::from(d.x)).to_degrees();
            *angle = ((degrees / 15.0).round() * 15.0).rem_euclid(360.0);
        }
    }
    let visuals = ui.style().interact(&response);
    let painter = ui.painter_at(rect.expand(2.0));
    let radius = size / 2.0 - 2.0;
    painter.circle(centre, radius, visuals.bg_fill, visuals.bg_stroke);
    let radians = angle.to_radians();
    let tip = vec2(radians.cos() as f32, -radians.sin() as f32) * (radius - 4.0);
    painter.arrow(centre - tip * 0.6, tip * 1.6, Stroke::new(2.0, PUSH_STROKE));
    response.on_hover_text(t!("three_d.push.direction_tip"));
}

/// The push's own colour in the viewer, on any background.
const PUSH_STROKE: Color32 = Color32::from_rgb(0x4F, 0xD8, 0xC4);

/// Where the running push acts, drawn over the viewer: the Dryer's direction as an arrow from
/// the atoms it blows on, Spin's axis as a ring turning about its centre (Floor's plate is
/// drawn whenever Floor is chosen, see [`draw_plate`]).
fn push_overlay(
    painter: &egui::Painter,
    project: impl Fn([f64; 3]) -> Option<Pos2>,
    coords: &[[f64; 3]],
    run: &crate::push::Run,
    settings: &crate::push::Settings,
) {
    use crate::three_d::push::Pull;
    let stroke = Stroke::new(2.5, PUSH_STROKE);
    match run.params().pull {
        Pull::Dryer { .. } => {
            let (centre, _) = three_d::push::spread(coords, &run.pushed);
            let Some(from) = project(centre) else {
                return;
            };
            let [x, y] = settings.screen_direction();
            painter.arrow(from, vec2(x as f32, -y as f32) * 60.0, stroke);
        }
        Pull::Spin { centre, .. } => {
            let Some(at) = project(centre) else {
                return;
            };
            let radius = 22.0;
            painter.circle_stroke(at, radius, stroke);
            painter.circle_filled(at, 3.0, PUSH_STROKE);
            // The way it turns: an arrowhead on top of the ring, pointing left.
            let top = at - vec2(0.0, radius);
            painter.arrow(top + vec2(6.0, 0.0), vec2(-10.0, 0.0), stroke);
        }
        // Its plate is drawn whenever Floor is chosen (see `draw_plate`).
        Pull::Floor { .. } => {}
    }
}

/// Undo (or redo) a hand edit of the 3D model, saying what was undone in the panel's report:
/// Ctrl+Z / Ctrl+Y in the viewer and the toolbar's undo and redo. Returns that report.
pub fn history(model: &mut Model3d, edit3d: &mut three_d::Edit3d, redo: bool) -> String {
    let label = if redo {
        edit3d
            .redo(model)
            .map(|l| t!("three_d.view.redone", label = l))
    } else {
        edit3d
            .undo(model)
            .map(|l| t!("three_d.view.undone", label = l))
    };
    let report = label.unwrap_or_else(|| t!("three_d.view.no_history").to_owned());
    edit3d.report = Some((report.clone(), false));
    report
}

/// The 編集 tab: the tools for editing the model by hand. The atoms picked, what they measure
/// and what the last edit reported are above the tabs ([`status`]).
fn tools(ui: &mut egui::Ui, doc: &mut Document, view: &mut View3d, ink: &Ink) {
    let Some((model, edit3d)) = doc.three_d.model_and_edit() else {
        ui.label(ink.muted(t!("three_d.view.busy_optimizing")));
        return;
    };
    if edit3d.picked.is_empty() && edit3d.anchor.is_none() {
        ui.label(ink.muted(t!("three_d.view.pick_hint")));
    }
    if edit::separate_molecule(model, 0).is_some() {
        ui.label(ink.muted(t!("three_d.view.move_hint")));
    }
    delete_row(ui, model, edit3d, ink);
    value_row(ui, model, edit3d, &mut view.value, ink);
    constraints_section(ui, model, edit3d, ink);
    torsion_terms_section(ui, model, edit3d, &mut view.term_draft, ink);
    clash_row(ui, model, view, ink);
    contacts_rows(ui, model, edit3d, view);
}

/// The hydrogen bonds and π-stacks shown, counted and the nearest listed; clicking a hydrogen
/// bond picks D, H and A (so its angle is measured).
fn contacts_rows(
    ui: &mut egui::Ui,
    model: &Model3d,
    edit3d: &mut three_d::Edit3d,
    view: &mut View3d,
) {
    let show = view.interactions;
    if !show.any() {
        return;
    }
    let found = view.contacts_for(model);
    let clicked = contacts::list(ui, found, show, "", t!("three_d.view.hbond_hint"), |a| {
        edit::atom_label(model, a)
    });
    if let Some(contacts::Clicked::HBond(k)) = clicked
        && let Some(hb) = found.hbonds.get(k)
    {
        edit3d.picked = vec![hb.donor, hb.hydrogen, hb.acceptor];
        edit3d.report = None;
    }
}

/// The atoms picked and the fixed one, each with a button to let them go (nothing while there
/// are none).
fn selection_row(ui: &mut egui::Ui, model: &Model3d, edit3d: &mut three_d::Edit3d, ink: &Ink) {
    if edit3d.picked.is_empty() && edit3d.anchor.is_none() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        if !edit3d.picked.is_empty() {
            let names: Vec<String> = edit3d
                .picked
                .iter()
                .map(|&i| edit::atom_label(model, i))
                .collect();
            ui.label(
                RichText::new(t!("three_d.view.selection"))
                    .size(11.0)
                    .color(ink.muted),
            );
            ui.label(RichText::new(names.join(" – ")).size(12.0).color(ink.pick));
            if ui
                .add(Button::new(t!("three_d.view.clear")).small())
                .clicked()
            {
                edit3d.clear_picks();
                edit3d.report = None;
            }
        }
        if let Some(anchor) = edit3d.anchor {
            ui.label(
                RichText::new(t!("three_d.view.fixed"))
                    .size(11.0)
                    .color(ink.muted),
            );
            ui.label(
                RichText::new(edit::atom_label(model, anchor))
                    .size(12.0)
                    .color(ink.anchor),
            )
            .on_hover_text(t!("three_d.view.anchor_tip"));
            if ui
                .add(Button::new(t!("three_d.view.clear")).small())
                .clicked()
            {
                edit3d.anchor = None;
            }
        }
    });
}

/// The atoms Delete would remove — those selected for it, else the picked ones — with the
/// buttons that widen them to their whole molecules and delete them.
fn delete_row(ui: &mut egui::Ui, model: &mut Model3d, edit3d: &mut three_d::Edit3d, ink: &Ink) {
    let targets = edit3d.delete_targets();
    if targets.is_empty() {
        return;
    }
    let mut delete = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(tn!("three_d.view.marked", targets.len()))
                .size(11.0)
                .color(ink.select),
        );
        if ui
            .add(Button::new(t!("three_d.view.select_molecule")).small())
            .on_hover_text(t!("three_d.view.select_molecule_tip"))
            .clicked()
        {
            edit3d.selected = edit::molecules_of(model, targets.iter().copied());
        }
        if !edit3d.selected.is_empty()
            && ui
                .add(Button::new(t!("three_d.view.clear")).small())
                .clicked()
        {
            edit3d.selected.clear();
        }
        delete = ui
            .add(Button::new(t!("three_d.view.delete")).small())
            .on_hover_text(t!("three_d.view.delete_tip"))
            .clicked();
    });
    if delete {
        edit::delete_atoms(model, edit3d, &targets);
    }
}

/// What the picked atoms measure, if they measure anything: its name, the bond length, angle
/// or dihedral it is, and its unit.
fn measured(
    model: &Model3d,
    picked: &[usize],
) -> Option<(Target, Measure, &'static str, &'static str)> {
    let target = Target::of(picked, &edit::graph(model));
    let measure = Measure::of(picked, &edit::coords(model))?;
    let (name, unit) = match target {
        Target::BondLength(_) => (t!("three_d.view.bond_length"), "Å"),
        Target::Distance(_) => (t!("three_d.view.distance"), "Å"),
        Target::Angle(_) => (t!("three_d.view.bond_angle"), "°"),
        Target::Dihedral(_) => (t!("three_d.view.dihedral"), "°"),
        Target::Unbonded => match measure {
            Measure::Distance(_) => (t!("three_d.view.distance"), "Å"),
            Measure::Angle(_) => (t!("three_d.view.angle"), "°"),
            Measure::Dihedral(_) => (t!("three_d.view.dihedral"), "°"),
        },
        Target::None => return None,
    };
    Some((target, measure, name, unit))
}

/// What the picked atoms measure, above the tabs (nothing while they measure nothing).
fn measure_row(ui: &mut egui::Ui, model: &Model3d, picked: &[usize], ink: &Ink) {
    let Some((target, measure, name, _)) = measured(model, picked) else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(name).size(11.0).color(ink.muted));
        ui.label(RichText::new(measure.to_string()).size(13.0).strong());
        if target == Target::Unbonded {
            ui.label(ink.muted(t!("three_d.view.measure_only")));
        }
    });
}

/// In the 編集 tab: the box to set what the picked atoms measure (its value is above the tabs,
/// see [`measure_row`]), the bond-turning buttons, and restraining it as it is.
fn value_row(
    ui: &mut egui::Ui,
    model: &mut Model3d,
    edit3d: &mut three_d::Edit3d,
    value: &mut (Vec<usize>, String),
    ink: &Ink,
) {
    let muted = |text: &str| ink.muted(text);
    let graph = edit::graph(model);
    let Some((target, measure, name, unit)) = measured(model, &edit3d.picked) else {
        return;
    };
    // The box is refilled with the current value whenever the selection changes, and not
    // otherwise, so it never fights the user's typing.
    if value.0 != edit3d.picked {
        *value = (edit3d.picked.clone(), format_value(measure));
    }
    let mut apply: Option<f64> = None;
    // Atoms that are no bonded chain are only measured.
    if target != Target::Unbonded {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(name).size(11.0).color(ink.muted));
            ui.label(RichText::new("→").color(ink.muted));
            let field = ui.add(
                egui::TextEdit::singleline(&mut value.1)
                    .desired_width(56.0)
                    .align(egui::Align2::RIGHT_CENTER),
            );
            ui.label(RichText::new(unit).size(11.0));
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.add(Button::new(t!("three_d.view.set"))).clicked() || entered {
                match parse_value(&value.1) {
                    Some(v) => apply = Some(v),
                    None => {
                        edit3d.report = Some((t!("three_d.view.enter_number").to_owned(), true));
                    }
                }
            }
        });
    }
    let presets: Vec<(&str, f64)> = match target {
        Target::Angle(_) => vec![
            ("sp³ 109.5°", 109.5),
            ("sp² 120°", 120.0),
            (t!("three_d.view.preset_linear"), 180.0),
        ],
        Target::Dihedral(_) => vec![
            (t!("three_d.view.preset_cis"), 0.0),
            (t!("three_d.view.preset_gauche_plus"), 60.0),
            (t!("three_d.view.preset_gauche_minus"), -60.0),
            (t!("three_d.view.preset_anti"), 180.0),
        ],
        _ => Vec::new(),
    };
    if !presets.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for &(label, v) in &presets {
                if ui.add(Button::new(label).small()).clicked() {
                    value.1 = format!("{v}");
                    apply = Some(v);
                }
            }
        });
    }
    // Turning bonds cannot bring two molecules together or apart.
    if let Target::Distance([a, b]) = target
        && !edit::apart(model, a, b)
    {
        ui.horizontal_wrapped(|ui| {
            ui.label(muted(t!("three_d.view.turn_between")));
            if ui
                .add(Button::new(t!("three_d.view.farthest")).small())
                .clicked()
            {
                edit::solve(model, edit3d, a, b, Goal::Farthest);
            }
            if ui
                .add(Button::new(t!("three_d.view.closest")).small())
                .clicked()
            {
                edit::solve(model, edit3d, a, b, Goal::Closest);
            }
        });
    }
    if edit::picked_rotor(model, &edit3d.picked).is_some() {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(t!("three_d.view.rotate"))
                    .size(11.0)
                    .color(ink.muted),
            );
            for step in [-STEP_COARSE, -STEP, STEP, STEP_COARSE] {
                if ui.add(Button::new(format!("{step:+}°")).small()).clicked() {
                    edit::rotate_picked(model, edit3d, step);
                }
            }
            ui.label(muted(t!("three_d.view.wheel_hint")));
        });
    } else if let [b, c] = edit3d.picked[..]
        && graph.bonded(b, c)
        && let Err(reason) = geom::is_rotatable(&graph, b, c, edit::bond_order(model, b, c))
    {
        ui.label(muted(&t!("three_d.view.cannot_rotate", reason = reason)));
    }
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(
            &mut edit3d.lock_on_set,
            RichText::new(t!("three_d.view.lock_on_set")).size(11.0),
        )
        .on_hover_text(t!("three_d.view.lock_on_set_tip"));
        if ui
            .add(Button::new(t!("three_d.view.constrain_current")).small())
            .on_hover_text(t!("three_d.view.constrain_current_tip"))
            .clicked()
        {
            let picked = edit3d.picked.clone();
            edit3d.constrain(&picked, measure.value());
        }
    });
    if let Some(v) = apply {
        let changed = edit::set_value(model, edit3d, v);
        if changed {
            value.1 = format_value_like(measure, v);
        }
    }
}

fn constraints_section(
    ui: &mut egui::Ui,
    model: &Model3d,
    edit3d: &mut three_d::Edit3d,
    ink: &Ink,
) {
    if let [atom] = edit3d.picked[..]
        && ui
            .add(
                Button::new(t!(
                    "three_d.view.fix_atom",
                    atom = edit::atom_label(model, atom)
                ))
                .small(),
            )
            .clicked()
    {
        edit3d.constrain(&[atom], 0.0);
    }
    if edit3d.constraints.is_empty() {
        return;
    }
    let coords = edit::coords(model);
    egui::CollapsingHeader::new(
        RichText::new(t!(
            "three_d.view.constraints_header",
            count = edit3d.constraints.len()
        ))
        .size(12.0),
    )
    .default_open(true)
    .show(ui, |ui| {
        ui.checkbox(
            &mut edit3d.use_constraints,
            RichText::new(t!("three_d.view.use_constraints")).size(11.0),
        );
        let mut remove = None;
        for (n, c) in edit3d.constraints.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui
                    .small_button("×")
                    .on_hover_text(t!("three_d.view.remove_constraint"))
                    .clicked()
                {
                    remove = Some(n);
                }
                let atoms: Vec<String> = c
                    .atoms()
                    .iter()
                    .map(|&i| edit::atom_label(model, i))
                    .collect();
                ui.label(
                    RichText::new(format!("{} {}", c.kind_label(), atoms.join("–"))).size(11.0),
                );
                if let (Some(target), Some(now)) = (c.target(), c.measure(&coords)) {
                    let off = match c {
                        Constraint::Torsion(..) => geom::wrap_degrees(now - target).abs(),
                        _ => (now - target).abs(),
                    };
                    let tolerance = if matches!(c, Constraint::Distance(..)) {
                        0.02
                    } else {
                        1.0
                    };
                    let color = if off > tolerance { ink.warn } else { ink.muted };
                    ui.label(
                        RichText::new(t!(
                            "three_d.view.constraint_status",
                            target = format!("{target:.2}"),
                            now = format!("{now:.2}"),
                            unit = c.unit()
                        ))
                        .size(11.0)
                        .color(color),
                    );
                }
            });
        }
        if let Some(n) = remove {
            edit3d.constraints.remove(n);
        }
    });
}

/// The dihedral interactions in the model's energy ([`PeriodicTorsion`]): with four atoms picked
/// — a bonded chain or not — the fields to add one over them, and the list of those added, each
/// with its V, n and δ to change, where it has its minima, its dihedral and energy now, and a
/// button to remove it.
fn torsion_terms_section(
    ui: &mut egui::Ui,
    model: &Model3d,
    edit3d: &mut three_d::Edit3d,
    draft: &mut TermDraft,
    ink: &Ink,
) {
    let coords = edit::coords(model);
    let color = if ui.visuals().dark_mode {
        TERM_STROKE
    } else {
        TERM_ON_LIGHT
    };
    if let [a, b, c, d] = edit3d.picked[..]
        && [a, b, c, d].iter().all(|&i| i < coords.len())
    {
        let atoms = [a, b, c, d];
        let phi = geom::dihedral(coords[a], coords[b], coords[c], coords[d]);
        if draft.picked != edit3d.picked {
            *draft = TermDraft::new(atoms, phi);
        }
        let mut add = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(t!("three_d.view.torsion_term_new"))
                    .size(11.0)
                    .color(color),
            );
            term_fields(
                ui,
                (&mut draft.barrier, &mut draft.periodicity, &mut draft.phase),
            );
            if ui
                .add(Button::new(t!("three_d.view.torsion_term_hold_current")).small())
                .on_hover_text(t!("three_d.view.torsion_term_hold_current_tip"))
                .clicked()
            {
                let n = draft.periodicity;
                draft.phase = PeriodicTorsion::with_minimum_at(atoms, draft.barrier, n, phi).phase;
            }
            add = ui
                .add(Button::new(t!("three_d.view.torsion_term_add")))
                .on_hover_text(t!("three_d.view.torsion_term_add_tip"))
                .clicked();
        });
        let term = draft.term(atoms);
        ui.label(ink.muted(&t!(
            "three_d.view.torsion_term_minima",
            minima = format_minima(&term)
        )));
        if add {
            let mut terms = edit3d.torsion_terms.clone();
            terms.push(term);
            edit3d.set_torsion_terms(terms);
            edit3d.report = Some((t!("three_d.view.torsion_term_added").to_owned(), false));
        }
    }
    if edit3d.torsion_terms.is_empty() {
        return;
    }
    egui::CollapsingHeader::new(
        RichText::new(t!(
            "three_d.view.torsion_terms_header",
            count = edit3d.torsion_terms.len()
        ))
        .size(12.0),
    )
    .default_open(true)
    .show(ui, |ui| {
        if ui
            .checkbox(
                &mut edit3d.use_torsion_terms,
                RichText::new(t!("three_d.view.use_torsion_terms")).size(11.0),
            )
            .on_hover_text(t!("three_d.view.use_torsion_terms_tip"))
            .changed()
        {
            edit3d.torsion_terms_changed();
        }
        let mut terms = edit3d.torsion_terms.clone();
        let mut remove = None;
        for (n, term) in terms.iter_mut().enumerate() {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .small_button("×")
                    .on_hover_text(t!("three_d.view.remove_torsion_term"))
                    .clicked()
                {
                    remove = Some(n);
                }
                let atoms: Vec<String> = term
                    .atoms
                    .iter()
                    .map(|&i| edit::atom_label(model, i))
                    .collect();
                ui.label(
                    RichText::new(format!("φ{} {}", n + 1, atoms.join("–")))
                        .size(11.0)
                        .color(color),
                );
                term_fields(
                    ui,
                    (&mut term.barrier, &mut term.periodicity, &mut term.phase),
                );
            });
            if let (Some(now), Some(energy)) = (term.measure(&coords), term.energy(&coords)) {
                ui.label(ink.muted(&format!(
                    "{} · {}",
                    t!(
                        "three_d.view.torsion_term_status",
                        now = format!("{now:.1}"),
                        energy = format!("{energy:.2}")
                    ),
                    t!(
                        "three_d.view.torsion_term_minima",
                        minima = format_minima(term)
                    )
                )));
            }
        }
        if let Some(n) = remove {
            terms.remove(n);
        }
        edit3d.set_torsion_terms(terms);
    });
}

/// The fields for a dihedral interaction's V (kcal/mol), n and δ (degrees).
fn term_fields(ui: &mut egui::Ui, (barrier, periodicity, phase): (&mut f64, &mut u8, &mut f64)) {
    ui.add(
        egui::DragValue::new(barrier)
            .speed(0.1)
            .range(-1000.0..=1000.0)
            .max_decimals(2)
            .prefix("V ")
            .suffix(" kcal/mol"),
    )
    .on_hover_text(t!("three_d.view.torsion_term_barrier_tip"));
    ui.add(
        egui::DragValue::new(periodicity)
            .speed(0.05)
            .range(1..=edit::MAX_PERIODICITY)
            .prefix("n "),
    )
    .on_hover_text(t!("three_d.view.torsion_term_periodicity_tip"));
    ui.add(
        egui::DragValue::new(phase)
            .speed(1.0)
            .range(-180.0..=180.0)
            .max_decimals(1)
            .prefix("δ ")
            .suffix("°"),
    )
    .on_hover_text(t!("three_d.view.torsion_term_phase_tip"));
}

/// Where `term` has its minima, as "60°, 180°, −60°".
fn format_minima(term: &PeriodicTorsion) -> String {
    term.minima()
        .iter()
        .map(|m| format!("{m:.1}°"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn clash_row(ui: &mut egui::Ui, model: &Model3d, view: &mut View3d, ink: &Ink) {
    let clashes = view.clashes_for(model);
    match clashes.first() {
        None => {
            ui.label(ink.muted(t!("three_d.view.no_clashes")));
        }
        Some(worst) => {
            ui.label(
                RichText::new(tn!(
                    "three_d.view.clashes",
                    clashes.len(),
                    a = edit::atom_label(model, worst.a),
                    b = edit::atom_label(model, worst.b),
                    distance = format!("{:.2}", worst.distance)
                ))
                .size(11.0)
                .color(ink.clash),
            );
        }
    }
}

fn format_value(measure: Measure) -> String {
    match measure {
        Measure::Distance(v) => format!("{v:.3}"),
        Measure::Angle(v) | Measure::Dihedral(v) => format!("{v:.1}"),
    }
}

fn format_value_like(measure: Measure, v: f64) -> String {
    match measure {
        Measure::Distance(_) => format!("{v:.3}"),
        Measure::Angle(_) | Measure::Dihedral(_) => format!("{v:.1}"),
    }
}

/// A typed number, accepting full-width digits and minus signs as Japanese input gives them.
fn parse_value(text: &str) -> Option<f64> {
    let normal: String = text
        .trim()
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            '．' => '.',
            '－' | '−' | 'ー' => '-',
            '＋' => '+',
            _ => c,
        })
        .filter(|c| !matches!(c, '°' | 'Å' | ' '))
        .collect();
    normal.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The モデル tab: generating the model (構造最適化, 配座探索 and 2D へ are on the toolbar), and
/// what it is: force field, energy and formula. A running job, and whether the drawing has
/// changed since, are above the tabs ([`status`]).
fn model_section(ui: &mut egui::Ui, doc: Option<&Document>, ink: &Ink, out: &mut Vec<Command>) {
    let job = doc.map(|d| &d.three_d);
    let model = job.and_then(|j| j.shown_model());
    let running = job.is_some_and(|j| j.is_running());
    ui.add_enabled_ui(doc.is_some() && !running, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(t!("three_d.view.force_field"))
                    .size(11.0)
                    .color(ink.muted),
            );
            let current = job.map(|j| j.force_field).unwrap_or_default();
            let mut chosen = current;
            if force_field_picker(ui, "force_field", &mut chosen) {
                out.push(Command::SetForceField(chosen));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(t!("three_d.view.solvent"))
                    .size(11.0)
                    .color(ink.muted),
            );
            let force_field = job.map(|j| j.force_field).unwrap_or_default();
            let mut solvation = job.map(|j| j.solvation).unwrap_or_default();
            if solvation_picker(ui, "solvent", &mut solvation, force_field) {
                out.push(Command::SetSolvation(solvation));
            }
        });
    });
    // Not greyed out as a whole while it works: the button that started it then cancels it.
    ui.add_enabled_ui(doc.is_some(), |ui| {
        ui.horizontal_wrapped(|ui| {
            let generating = job.and_then(|j| j.task()) == Some(Task::Generate);
            let (button, run) = Button::new(t!("three_d.view.regenerate"))
                .enabled(!running)
                .stops(t!("common.cancel"), generating)
                .show(ui);
            button.on_hover_text(if generating {
                Task::Generate.running_label()
            } else {
                t!("three_d.view.regenerate_tip")
            });
            out.extend(run.map(|run| match run {
                Press::Start => Command::Generate3d,
                Press::Stop => Command::Cancel3d,
            }));
            let softcore_running = doc
                .and_then(|d| d.softcore.as_ref())
                .is_some_and(|r| r.is_running());
            let refused = match model {
                Some(m) if job.is_some_and(|j| j.model().is_some()) => {
                    crate::softcore::refusal(crate::softcore::molecule_count(m))
                }
                _ => Some(t!("conformer.window.no_model").to_owned()),
            };
            let button = ui
                .add_enabled(
                    refused.is_none() && !softcore_running,
                    Button::new(t!("softcore.model_button")),
                )
                .on_hover_text(t!("softcore.model_tip"));
            let button = match &refused {
                Some(why) => button.on_disabled_hover_text(why),
                None => button,
            };
            if button.clicked() {
                out.push(Command::SoftCore3d);
            }
        });
    });
    let Some(m) = model else {
        if !running {
            ui.label(ink.muted(t!("three_d.view.no_model_hint")));
        }
        return;
    };
    let pending = job.is_some_and(|j| j.energy_pending());
    let energy = if pending {
        t!(
            "three_d.view.energy_recalculating",
            energy = format!("{:.1}", m.energy),
            unit = m.energy_unit
        )
    } else {
        format!("E = {:.1} {}", m.energy, m.energy_unit)
    };
    // The solvent the energy is in, unless a vacuum (MMFF's own).
    let energy = if m.solvation.is_vacuum() {
        energy
    } else {
        format!("{energy} · {}", solvation_text(m.solvation))
    };
    let energy = match heat_of_formation(m.force_field) {
        Some(what) => format!("{energy} · {what}"),
        None => energy,
    };
    ui.label(RichText::new(energy).monospace().size(12.0));
    caveats_of_model(ui, m, m.force_field);
    let mut about = tn!(
        "three_d.view.about",
        m.atoms.len(),
        formula = m.formula,
        hydrogens = m.hydrogen_count()
    );
    if job.is_some_and(|j| j.scope().is_some()) {
        about += t!("three_d.view.about_part");
    }
    ui.label(ink.muted(&about));
}

/// What the energy of `force_field` is where it is not a molecular mechanics energy: AM1's is
/// the heat of formation.
fn heat_of_formation(force_field: ForceField) -> Option<&'static str> {
    (force_field == ForceField::Am1).then(|| t!("three_d.view.heat_of_formation"))
}

/// `solvent` as the solvent pickers show it: its name in the UI language and its ε, "water
/// (ε 78.4)".
fn solvent_text(solvent: Solvent) -> String {
    format!("{} (ε {})", solvent.name(), solvent.dielectric())
}

/// `solvation` as the model's info shows it: [`solvent_text`], with "·r" after the ε when it
/// is distance-dependent.
fn solvation_text(solvation: Solvation) -> String {
    let r = if solvation.distance_dependent {
        "·r"
    } else {
        ""
    };
    format!(
        "{} (ε {}{r})",
        solvation.solvent.name(),
        solvation.solvent.dielectric()
    )
}

/// The force field picker the 3D panel, the scan window and the conformer and dimer searches
/// share (`id_salt` tells this one apart). With MACE chosen, a button beside it picks MACE's
/// model file. Whether `force_field` was changed.
pub(crate) fn force_field_picker(
    ui: &mut egui::Ui,
    id_salt: &str,
    force_field: &mut ForceField,
) -> bool {
    let before = *force_field;
    let shown = egui::ComboBox::from_id_salt(id_salt)
        .selected_text(force_field.id())
        .show_ui(ui, |ui| {
            for ff in ForceField::offered() {
                ui.selectable_value(force_field, ff, ff.id());
            }
        })
        .response;
    match force_field {
        ForceField::Gaff | ForceField::Gaff2 => {
            shown.on_hover_text(t!("three_d.view.gaff_tip"));
        }
        ForceField::Am1 => {
            shown.on_hover_text(t!("three_d.view.am1_tip"));
        }
        _ => {}
    }
    #[cfg(feature = "mace")]
    if *force_field == ForceField::Mace {
        mace_model_button(ui);
    }
    *force_field != before
}

/// A structure and a force field, as [`show_caveats`] depends on them: not on where the atoms are,
/// so moving them does not have the structure typed again.
#[derive(Clone, Copy)]
struct Typed<'a> {
    atoms: &'a [three_d::Atom3d],
    bonds: &'a [three_d::Bond3d],
    force_field: ForceField,
    molfile: Option<&'a str>,
}

impl std::hash::Hash for Typed<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        for a in self.atoms {
            (&a.element, a.charge).hash(state);
        }
        for b in self.bonds {
            (b.begin, b.end, b.order, b.dative).hash(state);
        }
        self.force_field.id().hash(state);
        // The text is in the UI's language.
        crate::i18n::language().hash(state);
    }
}

#[derive(Default)]
struct Caveats;

impl egui::cache::ComputerMut<Typed<'_>, Vec<String>> for Caveats {
    fn compute(&mut self, of: Typed<'_>) -> Vec<String> {
        match of.molfile {
            Some(molfile) => crate::three_d::caveats(molfile, of.force_field),
            None => {
                let molfile = crate::scan::energy::molfile(of.atoms, of.bonds);
                crate::three_d::caveats(&molfile, of.force_field)
            }
        }
    }
}

/// What to know about `force_field`'s energies of `model` (see [`crate::three_d::caveats`]), a
/// line each, beside where they are shown or asked for.
pub(crate) fn caveats_of_model(ui: &mut egui::Ui, model: &Model3d, force_field: ForceField) {
    let of = Typed {
        atoms: &model.atoms,
        bonds: &model.bonds,
        force_field,
        molfile: Some(&model.molfile),
    };
    show_caveats(ui, [of]);
}

/// [`caveats_of_model`] for an assembly of `components`: its monomers', whatever the number of
/// their copies.
pub(crate) fn caveats_of_assembly(
    ui: &mut egui::Ui,
    components: &[crate::assembly::Component],
    force_field: ForceField,
) {
    let of = components.iter().map(|c| Typed {
        atoms: &c.atoms,
        bonds: &c.bonds,
        force_field,
        molfile: None,
    });
    show_caveats(ui, of);
}

fn show_caveats<'a>(ui: &mut egui::Ui, structures: impl IntoIterator<Item = Typed<'a>>) {
    let mut lines: Vec<String> = Vec::new();
    ui.memory_mut(|m| {
        let cache = m
            .caches
            .cache::<egui::cache::FrameCache<Vec<String>, Caveats>>();
        for of in structures {
            for line in cache.get(of) {
                if !lines.contains(line) {
                    lines.push(line.clone());
                }
            }
        }
    });
    let color = if ui.visuals().dark_mode {
        theme::ORANGE_ON_DARK
    } else {
        theme::ORANGE_TEXT
    };
    for line in lines {
        ui.label(RichText::new(line).size(11.0).color(color));
    }
}

/// The button that picks MACE's model file.
#[cfg(feature = "mace")]
fn mace_model_button(ui: &mut egui::Ui) {
    let button = ui
        .add(Button::new(t!("three_d.view.mace_model")))
        .on_hover_ui(|ui| {
            ui.label(t!("three_d.view.mace_model_tip"));
            if let Some(path) = crate::three_d::mace_model_path() {
                ui.label(path.display().to_string());
            }
        });
    if button.clicked()
        && let Some(path) = rfd::FileDialog::new()
            .add_filter("TorchScript", &["pt"])
            .pick_file()
        && let Err(e) = crate::three_d::set_mace_model_path(&path)
    {
        eprintln!("MACE model path not saved: {e}");
    }
}

/// The solvent picker the 3D panel, the scan window and the conformer search share: a list of
/// the solvents (`id_salt` tells this one apart) and the distance-dependent (ε·r) box, laid
/// out in `ui` as it lays out. Greyed out, saying why, where `force_field` has no use for it:
/// all of it without charges to screen (UFF, MACE, AM1), the box under GAFF. Whether
/// `solvation` was changed.
pub(crate) fn solvation_picker(
    ui: &mut egui::Ui,
    id_salt: &str,
    solvation: &mut Solvation,
    force_field: ForceField,
) -> bool {
    let before = *solvation;
    ui.add_enabled_ui(force_field.has_charges(), |ui| {
        egui::ComboBox::from_id_salt(id_salt)
            .selected_text(solvent_text(solvation.solvent))
            .show_ui(ui, |ui| {
                for solvent in Solvent::ALL {
                    ui.selectable_value(&mut solvation.solvent, solvent, solvent_text(solvent));
                }
            })
            .response
            .on_hover_text(t!("three_d.view.solvent_tip"))
            .on_disabled_hover_text(t!("three_d.view.solvent_uff_hint"));
        let usable = force_field.has_distance_dielectric();
        // Shown as it applies; the choice itself is kept for a force field that has it.
        let mut distance_dependent = solvation.distance_dependent && usable;
        let hint = if force_field.has_charges() {
            t!("three_d.view.distance_dependent_mmff_hint")
        } else {
            t!("three_d.view.solvent_uff_hint")
        };
        let changed = ui
            .add_enabled(
                usable,
                egui::Checkbox::new(
                    &mut distance_dependent,
                    t!("three_d.view.distance_dependent"),
                ),
            )
            .on_hover_text(t!("three_d.view.distance_dependent_tip"))
            .on_disabled_hover_text(hint)
            .changed();
        if changed {
            solvation.distance_dependent = distance_dependent;
        }
    });
    *solvation != before
}

/// The panel body when there is no model to show: why, and what to do.
fn summary(
    ui: &mut egui::Ui,
    state: Option<&JobState>,
    stale: bool,
    can_render: bool,
    ink: theme::OnGround,
) {
    let muted = |text: &str| RichText::new(text).size(11.0).color(ink.muted);
    match state {
        None | Some(JobState::Idle) => {
            ui.label(muted(t!("three_d.view.idle_hint")));
        }
        Some(JobState::Running(task)) => {
            ui.spinner();
            ui.label(muted(task.running_label()));
        }
        Some(JobState::Failed(message)) => {
            ui.label(RichText::new(message).size(13.0).color(ink.warn));
            ui.label(muted(t!("three_d.view.retry_hint")));
        }
        Some(JobState::Done(model)) => {
            let row = |ui: &mut egui::Ui, key: &str, value: String| {
                ui.label(RichText::new(key).size(12.0).color(ink.muted));
                ui.label(RichText::new(value).size(13.0));
                ui.end_row();
            };
            egui::Grid::new("model_summary")
                .num_columns(2)
                .spacing(vec2(16.0, 6.0))
                .show(ui, |ui| {
                    row(ui, t!("three_d.view.formula"), model.formula.clone());
                    row(
                        ui,
                        t!("three_d.view.atom_count"),
                        t!(
                            "three_d.view.atom_count_value",
                            atoms = model.atoms.len(),
                            hydrogens = model.hydrogen_count()
                        ),
                    );
                    row(
                        ui,
                        heat_of_formation(model.force_field).unwrap_or(t!("three_d.view.energy")),
                        format!("{:.1} {}", model.energy, model.energy_unit),
                    );
                    row(
                        ui,
                        t!("three_d.view.force_field"),
                        model.force_field.id().to_owned(),
                    );
                    if !model.solvation.is_vacuum() {
                        row(
                            ui,
                            t!("three_d.view.solvent"),
                            solvation_text(model.solvation),
                        );
                    }
                });
            ui.add_space(10.0);
            if stale {
                ui.label(
                    RichText::new(t!("three_d.view.stale_long"))
                        .size(12.0)
                        .color(ink.warn),
                );
            }
            if !can_render {
                ui.label(muted(t!("three_d.view.no_wgpu")));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Atoms 0–1 bonded (and, with `second`, 2–3 as another molecule).
    fn molecules(second: bool) -> Model3d {
        let count: usize = if second { 4 } else { 2 };
        Model3d {
            atoms: (0..count)
                .map(|i| three_d::Atom3d {
                    element: "C".to_owned(),
                    pos: [i as f64 * 1.5, 0.0, 0.0],
                    ..Default::default()
                })
                .collect(),
            bonds: (0..count / 2)
                .map(|i| three_d::Bond3d {
                    begin: 2 * i,
                    end: 2 * i + 1,
                    order: 1,
                    ..Default::default()
                })
                .collect(),
            force_field: ForceField::default(),
            solvation: crate::three_d::Solvation::default(),
            energy: 0.0,
            energy_unit: String::new(),
            formula: String::new(),
            molfile: String::new(),
        }
    }

    /// The keys of the 3D view with every modifier, on a model with an edit to undo and one to
    /// redo, an atom picked and another selected; and the turn a wheel notch gives a picked bond.
    #[test]
    fn the_keys_and_the_wheel_steps_do_as_recorded() {
        use crate::ui::tests::{chords, key_script};
        use chembuider_rs::feel::check;
        let mut traces = Vec::new();
        for (name, modifiers, key) in chords() {
            let mut doc = Document::new(&chembuider_rs::Config::default(), 1);
            doc.three_d = three_d::Job::with_model(pentane(), &doc.editor.molecule);
            let (model, edit3d) = doc.three_d.model_and_edit().expect("a model");
            for atom in [4, 3] {
                assert!(edit::delete_atoms(model, edit3d, &[atom]));
            }
            history(model, edit3d, false);
            edit3d.toggle_pick(0);
            edit3d.toggle_selected(1);
            let states = key_script(modifiers, key, |ui| {
                shortcuts(ui, &mut doc);
                let (model, edit3d) = doc.three_d.model_and_edit().expect("a model");
                format!(
                    "atoms {} picked {} selected {} undo {} redo {}",
                    model.atoms.len(),
                    edit3d.picked.len(),
                    edit3d.selected.len(),
                    edit3d.can_undo(),
                    edit3d.can_redo()
                )
            });
            traces.push((name, states));
        }
        for modifiers in held_keys() {
            for notches in [1.0, -2.0, 0.25] {
                let mut doc = Document::new(&chembuider_rs::Config::default(), 1);
                let mut model = molecules(true);
                model.bonds.push(three_d::Bond3d {
                    begin: 1,
                    end: 2,
                    order: 1,
                    ..Default::default()
                });
                model.atoms[0].pos[1] = 1.0;
                model.atoms[3].pos[1] = 1.0;
                doc.three_d = three_d::Job::with_model(model, &doc.editor.molecule);
                let (_, edit3d) = doc.three_d.model_and_edit().expect("a model");
                edit3d.picked = vec![1, 2];
                let states = key_script(modifiers, egui::Key::F35, |ui| {
                    let frame = Frame3d {
                        rect: ui.max_rect(),
                        primary: None,
                        secondary: None,
                        hovered: None,
                        wheel_notches: notches,
                        drag: None,
                    };
                    react(ui, &mut doc, &frame, Some((1, 2)), Vec::new());
                    let atoms = &doc.three_d.model().expect("a model").atoms;
                    let [_, y, z] = atoms[3].pos;
                    let [_, y0, z0] = atoms[0].pos;
                    format!("ends {y0:.4} {z0:.4} {y:.4} {z:.4}")
                });
                traces.push((format!("{modifiers:?} {notches} notches"), states));
            }
        }
        let file = "tests/data/feel/view3d_keys.txt";
        check(env!("CARGO_MANIFEST_DIR"), file, &traces);
    }

    /// [`super::grab_reach`] with these keys held.
    fn grab_reach(
        model: &Model3d,
        hover: Option<Hit>,
        modifiers: egui::Modifiers,
        selected: &[usize],
    ) -> Option<(usize, Vec<usize>)> {
        super::grab_reach(model, hover, input::map().held(modifiers), selected)
    }

    fn held_keys() -> Vec<egui::Modifiers> {
        use egui::Modifiers;
        vec![
            Modifiers::NONE,
            Modifiers::SHIFT,
            Modifiers::ALT,
            Modifiers::COMMAND,
            Modifiers::SHIFT | Modifiers::ALT,
            Modifiers::SHIFT | Modifiers::COMMAND,
            Modifiers::ALT | Modifiers::COMMAND,
        ]
    }

    /// A model of one molecule never hands a drag to the molecule under it, whatever is held:
    /// its drags stay the camera's and the selection rectangle's.
    #[test]
    fn a_single_molecule_is_never_taken_hold_of() {
        let single = molecules(false);
        for modifiers in held_keys() {
            for hover in [
                None,
                Some(Hit::Nothing),
                Some(Hit::Atom(0)),
                Some(Hit::Atom(1)),
                Some(Hit::Bond(0)),
            ] {
                assert_eq!(grab_reach(&single, hover, modifiers, &[]), None);
                assert_eq!(grab_reach(&single, hover, modifiers, &[0]), None);
            }
        }
    }

    /// The plate comes at the atoms from the pointer's side, across the screen however the
    /// camera is turned; with the pointer on their middle it stays as it is.
    #[test]
    fn the_plate_comes_from_the_pointer_s_side() {
        let basis = ScreenBasis {
            right: [0.0, 0.0, -1.0],
            up: [0.0, 1.0, 0.0],
            toward_viewer: [1.0, 0.0, 0.0],
            angstrom_per_point: 0.05,
        };
        // Right of the atoms on the screen, and above them (screen y grows down).
        assert_eq!(
            plate_toward(&basis, vec2(30.0, 0.0)),
            Some([0.0, 0.0, -1.0])
        );
        assert_eq!(
            plate_toward(&basis, vec2(0.0, -30.0)),
            Some([0.0, 1.0, 0.0])
        );
        assert_eq!(plate_toward(&basis, vec2(1.0, 1.0)), None);
    }

    /// A press inside the plate as drawn, or near its outline, takes hold of it; one further
    /// out, or with the plate behind the camera, does not.
    #[test]
    fn the_plate_is_under_the_pointer_inside_its_outline() {
        let plate = Plate {
            point: [0.0, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            half_side: 2.0,
        };
        // Seen straight down its normal, 10 points to the ångström about (100, 100).
        let project = |p: [f64; 3]| {
            Some(Pos2::new(
                100.0 + 10.0 * p[0] as f32,
                100.0 - 10.0 * p[1] as f32,
            ))
        };
        assert!(plate_contains(&plate, Pos2::new(100.0, 100.0), project));
        assert!(plate_contains(&plate, Pos2::new(118.0, 85.0), project));
        // Just outside its edge still takes it (an edge-on plate is a line).
        assert!(plate_contains(&plate, Pos2::new(125.0, 100.0), project));
        assert!(!plate_contains(&plate, Pos2::new(135.0, 100.0), project));
        assert!(!plate_contains(&plate, Pos2::new(100.0, 100.0), |_| None));
    }

    #[test]
    fn shift_or_alt_takes_hold_of_the_molecule_under_the_pointer() {
        use egui::Modifiers;
        let pair = molecules(true);
        for modifiers in held_keys() {
            let grabs = !modifiers.command && (modifiers.shift || modifiers.alt);
            // The molecule under the pointer, whatever is selected.
            for selected in [&[][..], &[0]] {
                assert_eq!(
                    grab_reach(&pair, Some(Hit::Atom(3)), modifiers, selected),
                    grabs.then(|| (3, vec![2, 3])),
                    "{modifiers:?}"
                );
            }
            // Empty space, and no pointer over the view, with nothing selected: nothing.
            assert_eq!(grab_reach(&pair, Some(Hit::Nothing), modifiers, &[]), None);
            assert_eq!(grab_reach(&pair, None, modifiers, &[]), None);
        }
        // A bond is a handle too, by its first atom.
        assert_eq!(
            grab_reach(&pair, Some(Hit::Bond(0)), Modifiers::SHIFT, &[]),
            Some((0, vec![0, 1]))
        );
        assert_eq!(
            grab_reach(&pair, Some(Hit::Bond(7)), Modifiers::SHIFT, &[]),
            None
        );
        assert_eq!(
            grab_reach(&pair, Some(Hit::Atom(9)), Modifiers::ALT, &[]),
            None
        );
    }

    /// Shift or Alt held, a drag from anywhere but a molecule takes hold of the molecules
    /// holding the selected atoms — never of the whole model, and never with Ctrl held.
    #[test]
    fn shift_or_alt_from_elsewhere_takes_hold_of_the_selected_molecules() {
        use egui::Modifiers;
        let pair = molecules(true);
        for modifiers in held_keys() {
            let grabs = !modifiers.command && (modifiers.shift || modifiers.alt);
            for hover in [None, Some(Hit::Nothing)] {
                assert_eq!(
                    grab_reach(&pair, hover, modifiers, &[3]),
                    grabs.then(|| (3, vec![2, 3])),
                    "{modifiers:?}"
                );
                // Both molecules: the whole model, which does not move against anything.
                assert_eq!(grab_reach(&pair, hover, modifiers, &[0, 3]), None);
            }
        }
        // Three molecules, two of them selected (an atom each): both move together.
        let mut three = molecules(true);
        three.atoms.push(three_d::Atom3d {
            element: "O".to_owned(),
            pos: [9.0, 0.0, 0.0],
            ..Default::default()
        });
        assert_eq!(
            grab_reach(&three, Some(Hit::Nothing), Modifiers::ALT, &[1, 4]),
            Some((1, vec![0, 1, 4]))
        );
        // Atoms the model no longer has are passed over.
        assert_eq!(
            grab_reach(&three, Some(Hit::Nothing), Modifiers::SHIFT, &[7, 2]),
            Some((2, vec![2, 3]))
        );
        assert_eq!(
            grab_reach(&three, Some(Hit::Nothing), Modifiers::SHIFT, &[7]),
            None
        );
    }

    /// Pentane as the 3D view generates it (C0–C4 in a chain, then the hydrogens).
    fn pentane() -> Model3d {
        let drawn = include_str!("../../tests/data/drawn/pentane.mol");
        three_d::generate_from_molfile(drawn, ForceField::Uff, crate::three_d::Solvation::default())
            .expect("pentane")
    }

    /// A molecule a deletion cut in two is taken hold of as either half; before the deletion
    /// and after undoing it there is nothing to take hold of.
    #[test]
    fn the_halves_of_a_molecule_cut_in_two_are_taken_hold_of() {
        use egui::Modifiers;
        let mut model = pentane();
        let mut edit3d = three_d::Edit3d::default();
        let hold = |model: &Model3d, hover| grab_reach(model, Some(hover), Modifiers::SHIFT, &[]);
        assert_eq!(hold(&model, Hit::Atom(0)), None);

        assert!(edit::delete_atoms(&mut model, &mut edit3d, &[2]));
        let (handle, left) = hold(&model, Hit::Atom(0)).expect("the left half");
        assert_eq!((handle, left.len()), (0, 8));
        let (_, right) = hold(&model, Hit::Atom(3)).expect("the right half");
        assert_eq!(right.len(), 8);
        assert!(left.iter().all(|a| !right.contains(a)));
        // By any of its atoms (the hydrogens put on the cut bonds too) and any of its bonds.
        for atom in 0..model.atoms.len() {
            let (_, held) = hold(&model, Hit::Atom(atom)).expect("a half");
            assert!(held == left || held == right, "atom {atom}");
        }
        for bond in 0..model.bonds.len() {
            let (handle, held) = hold(&model, Hit::Bond(bond)).expect("a half");
            assert!(held.contains(&handle) && held.len() == 8, "bond {bond}");
        }

        assert!(edit3d.undo(&mut model).is_some());
        assert_eq!(hold(&model, Hit::Atom(0)), None);
        assert!(edit3d.redo(&mut model).is_some());
        assert_eq!(hold(&model, Hit::Atom(0)), Some((0, left)));
    }

    /// The viewer on a real GPU target, fed pointer and key events a frame at a time.
    struct Rig {
        ctx: egui::Context,
        render_state: RenderState,
        view: View3d,
        doc: Document,
        time: f64,
        /// What the viewer asked the app to do.
        commands: Vec<Command>,
        /// The last frame's output, for finding a widget by its label.
        last: Option<egui::FullOutput>,
    }

    impl Rig {
        const SCREEN: egui::Rect = egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(800.0, 600.0));

        /// `None` on a machine without a GPU.
        fn showing(model: Model3d) -> Option<Rig> {
            fn block_on<F: std::future::Future>(future: F) -> F::Output {
                let mut future = std::pin::pin!(future);
                let mut context = std::task::Context::from_waker(std::task::Waker::noop());
                loop {
                    if let std::task::Poll::Ready(out) = future.as_mut().poll(&mut context) {
                        return out;
                    }
                    std::thread::yield_now();
                }
            }
            let render_state = block_on(RenderState::create(
                &eframe::egui_wgpu::WgpuConfiguration::default(),
                &eframe::wgpu::Instance::default(),
                None,
                eframe::egui_wgpu::RendererOptions::default(),
            ))
            .ok()?;
            let mut doc = Document::new(&chembuider_rs::Config::default(), 1);
            doc.three_d = three_d::Job::with_model(model, &doc.editor.molecule);
            let mut rig = Rig {
                ctx: egui::Context::default(),
                render_state,
                view: View3d::default(),
                doc,
                time: 0.0,
                commands: Vec::new(),
                last: None,
            };
            rig.ctx.enable_accesskit();
            rig.frame(Vec::new(), egui::Modifiers::NONE);
            Some(rig)
        }

        /// One frame of the viewer (and of the job's polling, as the app does).
        fn frame(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) {
            self.time += 0.05;
            while !self.view.compile_shaders(&self.render_state, &self.ctx) {
                std::thread::yield_now();
            }
            let raw = egui::RawInput {
                screen_rect: Some(Self::SCREEN),
                time: Some(self.time),
                events: std::iter::once(egui::Event::ModifiersChanged(modifiers))
                    .chain(events)
                    .collect(),
                ..Default::default()
            };
            let (doc, view, render_state) = (&mut self.doc, &mut self.view, &self.render_state);
            let commands = &mut self.commands;
            let mut output = self.ctx.run_ui(raw, |ui| {
                viewer_area(ui, "test", Some(doc), view, Some(render_state), commands);
            });
            output.textures_delta.clear();
            self.last = Some(output);
            self.doc.three_d.poll();
        }

        fn model(&self) -> &Model3d {
            self.doc.three_d.model().expect("a model")
        }

        /// Where `atom` is drawn.
        fn at(&self, atom: usize) -> Pos2 {
            let viewport = self.view.viewport.as_ref().expect("shown");
            viewport
                .project(Self::SCREEN, self.model().atoms[atom].pos)
                .expect("in front of the camera")
        }

        fn point(&mut self, pos: Pos2, modifiers: egui::Modifiers) {
            self.frame(vec![egui::Event::PointerMoved(pos)], modifiers);
            self.frame(Vec::new(), modifiers);
        }

        fn button(&mut self, pos: Pos2, pressed: bool, modifiers: egui::Modifiers) {
            let event = egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            };
            self.frame(vec![event], modifiers);
        }

        fn right_click(&mut self, pos: Pos2) {
            self.point(pos, egui::Modifiers::NONE);
            for pressed in [true, false] {
                let event = egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                self.frame(vec![event], egui::Modifiers::NONE);
            }
            self.frame(Vec::new(), egui::Modifiers::NONE);
        }

        fn click(&mut self, atom: usize, modifiers: egui::Modifiers) {
            let pos = self.at(atom);
            self.point(pos, modifiers);
            self.button(pos, true, modifiers);
            self.button(pos, false, modifiers);
            self.frame(Vec::new(), egui::Modifiers::NONE);
        }

        fn key(&mut self, key: egui::Key) {
            let event = egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![event], egui::Modifiers::NONE);
            self.frame(Vec::new(), egui::Modifiers::NONE);
        }

        /// Drag from `atom` with `modifiers` held; the atoms that moved.
        fn drag(&mut self, atom: usize, modifiers: egui::Modifiers) -> Vec<usize> {
            let from = self.at(atom);
            self.drag_from(from, modifiers)
        }

        /// Drag from `from` with `modifiers` held; the atoms that moved.
        fn drag_from(&mut self, from: Pos2, modifiers: egui::Modifiers) -> Vec<usize> {
            let before = edit::coords(self.model());
            self.point(from, modifiers);
            self.button(from, true, modifiers);
            for step in 1..=6 {
                self.point(from + vec2(8.0 * step as f32, 3.0 * step as f32), modifiers);
            }
            self.button(from + vec2(48.0, 18.0), false, modifiers);
            self.frame(Vec::new(), egui::Modifiers::NONE);
            let after = edit::coords(self.model());
            assert_eq!(before.len(), after.len());
            (0..after.len())
                .filter(|&i| before[i] != after[i])
                .collect()
        }
    }

    /// The whole path through the viewer: a molecule is cut in two with Ctrl+click and Delete,
    /// and each half then follows a Shift+drag (and turns with Alt) while the other stays —
    /// also after an optimisation, and not after the deletion is undone.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn a_molecule_cut_in_two_in_the_viewer_is_dragged_by_its_halves() {
        use egui::{Key, Modifiers};
        let Some(mut rig) = Rig::showing(pentane()) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        // One molecule: a Shift+drag moves nothing (nor the camera).
        assert_eq!(rig.drag(0, Modifiers::SHIFT), Vec::<usize>::new());

        rig.click(2, ctrl);
        assert_eq!(
            rig.doc.three_d.edit.selected.iter().collect::<Vec<_>>(),
            [&2]
        );
        rig.key(Key::Delete);
        assert_eq!(rig.model().formula, "C4H12");
        let half = |rig: &Rig, atom| edit::separate_molecule(rig.model(), atom).expect("a half");
        for (atom, modifiers) in [
            (0, Modifiers::SHIFT),
            (3, Modifiers::SHIFT),
            (1, Modifiers::ALT),
            (2, Modifiers::ALT),
        ] {
            assert_eq!(rig.drag(atom, modifiers), half(&rig, atom), "atom {atom}");
        }

        // An optimisation keeps them two.
        rig.doc.three_d.optimize();
        while rig.doc.three_d.is_running() {
            std::thread::sleep(std::time::Duration::from_millis(10));
            rig.frame(Vec::new(), Modifiers::NONE);
        }
        assert_eq!(rig.drag(0, Modifiers::SHIFT), half(&rig, 0));

        // The half holding the fixed atom stays; the other still moves.
        rig.doc.three_d.edit.anchor = Some(0);
        assert_eq!(rig.drag(1, Modifiers::SHIFT), Vec::<usize>::new());
        assert_eq!(rig.drag(3, Modifiers::SHIFT), half(&rig, 3));
        rig.doc.three_d.edit.anchor = None;

        // Undone back to one molecule, there is nothing to take hold of; redone, there is.
        while rig.model().formula != "C5H12" {
            let (model, edit3d) = rig.doc.three_d.model_and_edit().unwrap();
            edit3d.undo(model).expect("the deletion is in the history");
        }
        rig.frame(Vec::new(), Modifiers::NONE);
        assert_eq!(rig.drag(0, Modifiers::SHIFT), Vec::<usize>::new());
        let (model, edit3d) = rig.doc.three_d.model_and_edit().unwrap();
        edit3d.redo(model).expect("redo");
        rig.frame(Vec::new(), Modifiers::NONE);
        assert_eq!(rig.drag(0, Modifiers::SHIFT), half(&rig, 0));
    }

    /// Shift+drag and Alt+drag from empty space move and turn the molecules of the selected
    /// atoms (else of the picked ones); with nothing selected they do nothing: the camera
    /// neither pans nor orbits. A plain drag still orbits.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn a_shift_or_alt_drag_from_empty_space_moves_the_selection_or_nothing() {
        use egui::Modifiers;
        let Some(mut rig) = Rig::showing(molecules(true)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let corner = Pos2::new(20.0, 20.0);
        let camera = |rig: &Rig| rig.view.camera().expect("shown").0;
        for modifiers in [Modifiers::SHIFT, Modifiers::ALT] {
            let before = camera(&rig);
            assert_eq!(rig.drag_from(corner, modifiers), Vec::<usize>::new());
            assert_eq!(camera(&rig), before, "{modifiers:?}: the camera stays");
        }
        let before = camera(&rig);
        rig.drag_from(corner, Modifiers::NONE);
        assert_ne!(camera(&rig), before, "a plain drag orbits");

        rig.doc.three_d.edit.selected.insert(3);
        for modifiers in [Modifiers::SHIFT, Modifiers::ALT] {
            let before = camera(&rig);
            assert_eq!(
                rig.drag_from(corner, modifiers),
                vec![2, 3],
                "{modifiers:?}"
            );
            assert_eq!(camera(&rig), before);
        }
        rig.doc.three_d.edit.selected.clear();
        rig.doc.three_d.edit.picked = vec![0];
        assert_eq!(rig.drag_from(corner, Modifiers::SHIFT), vec![0, 1]);
        // The molecule holding the fixed atom stays where it is.
        rig.doc.three_d.edit.anchor = Some(1);
        assert_eq!(rig.drag_from(corner, Modifiers::SHIFT), Vec::<usize>::new());
    }

    /// A double-click on empty space frames the whole model exactly as 全体表示 (Ctrl+0) does.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn a_double_click_on_empty_space_fits_the_view_as_ctrl_0_does() {
        use egui::Modifiers;
        let Some(mut rig) = Rig::showing(molecules(true)) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let corner = Pos2::new(20.0, 20.0);
        let camera = |rig: &Rig| rig.view.camera().expect("shown").0;
        // Panned with the right button, which moves the centre the camera turns about.
        let turned = |rig: &mut Rig| {
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            rig.point(corner, Modifiers::NONE);
            rig.frame(vec![button(corner, true)], Modifiers::NONE);
            for step in 1..=6 {
                rig.point(
                    corner + vec2(10.0 * step as f32, 6.0 * step as f32),
                    Modifiers::NONE,
                );
            }
            rig.frame(
                vec![button(corner + vec2(60.0, 36.0), false)],
                Modifiers::NONE,
            );
            rig.frame(Vec::new(), Modifiers::NONE);
        };
        turned(&mut rig);
        let moved = camera(&rig);
        // The view glides there: it starts where it was.
        let glide = |rig: &mut Rig| {
            for _ in 0..12 {
                rig.frame(Vec::new(), Modifiers::NONE);
            }
        };
        rig.view.fit_view();
        rig.frame(Vec::new(), Modifiers::NONE);
        assert_eq!(camera(&rig), moved);
        rig.frame(Vec::new(), Modifiers::NONE);
        rig.frame(Vec::new(), Modifiers::NONE);
        let between = camera(&rig);
        glide(&mut rig);
        let fitted = camera(&rig);
        assert!(between != moved && between != fitted);
        glide(&mut rig);
        assert_eq!(camera(&rig), fitted, "it has arrived");
        assert_ne!(moved, fitted);

        turned(&mut rig);
        assert_ne!(camera(&rig), fitted);
        rig.point(corner, Modifiers::NONE);
        for _ in 0..2 {
            rig.button(corner, true, Modifiers::NONE);
            rig.button(corner, false, Modifiers::NONE);
        }
        glide(&mut rig);
        let clicked = camera(&rig);
        assert_eq!(clicked.center, fitted.center);
        assert_eq!(clicked.radius, fitted.radius);
    }

    /// A right click on an atom fixes it, as before; one on the background opens the menu with
    /// 配座を保ったまま2Dへ (greyed here: the model was not generated from the drawing).
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn a_right_click_on_the_background_opens_the_context_menu() {
        let Some(mut rig) = Rig::showing(pentane()) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let atom = rig.at(0);
        rig.right_click(atom);
        assert_eq!(rig.doc.three_d.edit.anchor, Some(0));
        assert!(rig.view.context_at.is_none(), "no menu on an atom");
        rig.right_click(Pos2::new(15.0, 15.0));
        assert_eq!(rig.doc.three_d.edit.anchor, None);
        assert!(rig.view.context_at.is_some(), "the menu is open");
        assert!(rig.commands.is_empty());
    }

    /// A right click on a bond opens the menu with Split segment here, which cuts the bond's
    /// part in two (one undoable step); with atoms selected, the menu on the background makes
    /// them a segment.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn the_context_menu_splits_at_a_bond_and_makes_a_segment_of_the_selection() {
        use crate::three_d::segments::Action;
        let Some(mut rig) = Rig::showing(pentane()) else {
            eprintln!("no GPU: skipped");
            return;
        };
        let bond = rig.model().bonds.iter().position(|b| {
            let element = |i: usize| rig.model().atoms[i].element.as_str();
            element(b.begin) == "C" && element(b.end) == "C"
        });
        let b = rig.model().bonds[bond.expect("a C–C bond")];
        let middle = rig.at(b.begin).lerp(rig.at(b.end), 0.5);
        rig.right_click(middle);
        assert_eq!(rig.view.context_bond, Some((b.begin, b.end)));
        assert!(rig.view.context_at.is_some(), "the menu is open");
        assert_eq!(rig.doc.three_d.edit.anchor, None, "nothing fixed");
        let split = t!("three_d.segments.split_here");
        let made = t!("three_d.segments.from_selection");
        assert!(
            crate::ui::appearance::tests::find(rig.last.as_ref().unwrap(), made).is_none(),
            "nothing selected"
        );
        let at = crate::ui::appearance::tests::find(rig.last.as_ref().unwrap(), split)
            .expect("Split segment here in the menu");
        rig.point(at, egui::Modifiers::NONE);
        rig.button(at, true, egui::Modifiers::NONE);
        rig.button(at, false, egui::Modifiers::NONE);
        assert_eq!(
            rig.commands,
            [Command::Segments(Action::Split(b.begin, b.end))]
        );

        // With atoms selected the background's menu makes them a segment.
        rig.commands.clear();
        rig.doc.three_d.edit.selected = [0, 1].into();
        rig.right_click(Pos2::new(15.0, 15.0));
        let made = t!("three_d.segments.from_selection");
        let at = crate::ui::appearance::tests::find(rig.last.as_ref().unwrap(), made)
            .expect("New segment from the selection in the menu");
        rig.point(at, egui::Modifiers::NONE);
        rig.button(at, true, egui::Modifiers::NONE);
        rig.button(at, false, egui::Modifiers::NONE);
        assert_eq!(rig.commands, [Command::Segments(Action::FromSelection)]);
    }

    #[test]
    fn a_drag_moves_the_molecule_with_the_pointer_or_turns_it() {
        // Looking down −z: twenty points to the ångström.
        let basis = ScreenBasis {
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            toward_viewer: [0.0, 0.0, 1.0],
            angstrom_per_point: 0.05,
        };
        // Right and down on the screen (y grows downward) is +x and −y in the scene.
        let Some(Motion::Move(by)) = drag_motion(&basis, vec2(20.0, 10.0), false) else {
            panic!("a move");
        };
        assert!(geom::distance(by, [1.0, -0.5, 0.0]) < 1e-12, "{by:?}");
        // A drag to the right swings the side facing the viewer to the right.
        let Some(Motion::Turn(rotation)) = drag_motion(&basis, vec2(60.0, 0.0), true) else {
            panic!("a turn");
        };
        let near = rotation.map(|row| geom::dot(row, [0.0, 0.0, 1.0]));
        let degrees = 60.0 * place::DEGREES_PER_POINT;
        let (sin, cos) = degrees.to_radians().sin_cos();
        assert!(geom::distance(near, [sin, 0.0, cos]) < 1e-12, "{near:?}");
        // A pointer that has not moved moves nothing.
        assert_eq!(drag_motion(&basis, vec2(0.0, 0.0), false), None);
        assert_eq!(drag_motion(&basis, vec2(0.0, 0.0), true), None);
    }

    /// Clashes are drawn unless the Display tab's toggle turns them off, which is remembered;
    /// settings saved before there was a toggle show them.
    #[test]
    fn clashes_are_shown_until_hidden_and_the_choice_is_remembered() {
        assert!(!View3d::default().hide_clashes);
        let older: View3d = serde_json::from_str(r#"{"numbers": true}"#).unwrap();
        assert!(!older.hide_clashes);
        let hidden = View3d {
            hide_clashes: true,
            ..Default::default()
        };
        let back: View3d = serde_json::from_str(&serde_json::to_string(&hidden).unwrap()).unwrap();
        assert!(back.hide_clashes);
    }

    #[test]
    fn a_rectangle_takes_in_the_atoms_drawn_inside_it() {
        let model = Model3d {
            atoms: [0.0, 1.0, 2.0, 3.0]
                .into_iter()
                .map(|x| three_d::Atom3d {
                    element: "C".to_owned(),
                    pos: [x, 0.0, 0.0],
                    ..Default::default()
                })
                .collect(),
            bonds: Vec::new(),
            force_field: ForceField::default(),
            solvation: crate::three_d::Solvation::default(),
            energy: 0.0,
            energy_unit: String::new(),
            formula: "C4".to_owned(),
            molfile: String::new(),
        };
        // Ten points to the ångström; the atom at x = 2 is behind the camera.
        let project = |p: [f64; 3]| (p[0] != 2.0).then(|| egui::pos2(p[0] as f32 * 10.0, 5.0));
        let area = egui::Rect::from_two_pos(egui::pos2(25.0, 10.0), egui::pos2(5.0, 0.0));
        assert_eq!(atoms_inside(&model.atoms, area, project), vec![1]);
        let all = egui::Rect::from_two_pos(egui::pos2(-5.0, 0.0), egui::pos2(35.0, 10.0));
        assert_eq!(atoms_inside(&model.atoms, all, project), vec![0, 1, 3]);
    }

    #[test]
    fn typed_values_accept_full_width_input() {
        assert_eq!(parse_value(" 1.54 "), Some(1.54));
        assert_eq!(parse_value("－６０"), Some(-60.0));
        assert_eq!(parse_value("１０９．５°"), Some(109.5));
        assert_eq!(parse_value("abc"), None);
        assert_eq!(parse_value("NaN"), None);
    }
}
