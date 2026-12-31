//! The assembly view (集合体): the built assembly in the central area ([`viewer_area`]) and, in
//! the right panel ([`panel`]), its monomers, the steps that copy them, how it is shown, and
//! exporting and saving it. The model is [`crate::assembly`]; this module only draws it and
//! turns clicks into edits.
//!
//! In the viewer: drag to orbit, right/middle drag to pan, wheel to zoom, double-click empty
//! space to reframe, click an atom to select its molecule; Ctrl+click adds a molecule to the
//! selection or takes it out, and Ctrl+drag a rectangle adds those with an atom inside it, as
//! the 3D view selects atoms. The selected molecules placed by hand turn with Alt+drag and move
//! with Shift+drag, started anywhere ([`place`]); with none selected those drags do nothing.
//! While a monomer is being oriented the viewer shows that monomer alone, and three clicks
//! pick its atoms. In measuring mode (M) clicks pick up to four atoms of any molecules instead
//! of selecting, for the distance, angle or dihedral between them ([`crate::assembly::measure`]).
//!
//! The view draws as the 3D view does (the style, look, outlines and background are one set for
//! both, [`Display3d`]), and each monomer's segments as the 3D view draws them ([`ColorMode`]).

mod contacts;
mod pipeline;
mod place;
mod style;

use crate::three_d::StructureFormat;
use eframe::egui_wgpu::RenderState;
use egui::{Color32, DragValue, Pos2, RichText, Stroke, vec2};
use serde::{Deserialize, Serialize};
use style::Look;

use super::panel;
use super::viewport3d::{
    CellImages, Display3d, Frame3d, Hit, Paint, Scene, Style3d, Viewport3d, exclusive_groups,
};
use super::{Command, ViewMode, view3d};
use crate::assembly::measure::{self, AtomRef, MeasurePick};
use crate::assembly::model::{
    Array, Bend, BendOrient, Lattice, Pivot, Ring, Stack, Transform, helix_radius,
};
use crate::assembly::symop::{self, SymOp};
use crate::assembly::{AssemblyState, Built, Component, Step};
use crate::document::Document;
use crate::input::{self, ViewerKeys};
use crate::theme::{self, dark};
use crate::three_d::Segments;
use crate::three_d::edit::Measure;
use crate::widgets::button::{Button, Press};

/// The selected molecule's highlight in the viewer, and its colour in labels.
const SELECTED_COLOR: (f32, f32, f32) = (0.98, 0.45, 0.22);
const PICK_STROKE: Color32 = Color32::from_rgb(0xF5, 0x8A, 0x4F);
const LABEL_BACK: Color32 = Color32::from_rgba_premultiplied(0x14, 0x12, 0x10, 0xD8);

/// How the atoms are coloured.
///
/// A monomer's segments ([`Component::segments`]) are drawn in every copy as the 3D view draws
/// them: a segment with a colour rule of its own (by element, its colour, its colour on the
/// carbons) keeps it whatever the mode, and one that follows the view takes the mode's colours,
/// as the atoms in no segment do. Its style, size, opacity and visibility hold in every mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ColorMode {
    /// By molecule: a different hue for each copy.
    Molecule,
    /// By monomer: one hue per component.
    Component,
    /// By element. Last, as serde requires of the catch-all.
    #[default]
    #[serde(other)]
    Element,
}

impl ColorMode {
    pub const ALL: [ColorMode; 3] = [
        ColorMode::Element,
        ColorMode::Molecule,
        ColorMode::Component,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ColorMode::Element => t!("assembly.view.color_element"),
            ColorMode::Molecule => t!("assembly.view.color_molecule"),
            ColorMode::Component => t!("assembly.view.color_component"),
        }
    }
}

/// How a crystal is shown: its unit cell's outline, and periodic images of the whole built
/// crystal (its supercell) around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CrystalDisplay {
    pub show_cell: bool,
    /// Copies drawn along a, b, c, the crystal itself included (1 = none).
    pub images: [u32; 3],
}

impl Default for CrystalDisplay {
    fn default() -> Self {
        Self {
            show_cell: true,
            images: [1, 1, 1],
        }
    }
}

/// The most periodic images along one axis (the renderer draws at most 729 in all).
const MAX_IMAGES: u32 = 9;

/// Three atoms being picked to orient a monomer.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OrientPick {
    component: usize,
    atoms: Vec<usize>,
}

/// What the `n`-th picked atom becomes (0, 1, 2).
fn orient_role(n: usize) -> &'static str {
    match n {
        0 => t!("assembly.view.role_origin"),
        1 => t!("assembly.view.role_x_axis"),
        _ => t!("assembly.view.role_xy_plane"),
    }
}

/// Atoms being picked to measure, in the assembly of the state with this id (the view is
/// shared by every document) while it has this design open ([`AssemblyState::lineage`]):
/// another file opened over it, or undo / redo across that, lets the picks go rather than
/// have the other design's ids name unrelated atoms. They stay gone on going back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Measuring {
    state: u64,
    lineage: u64,
    pick: MeasurePick,
}

/// The right panel's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PanelTab {
    /// 表示: how the assembly is shown, what it holds, exporting.
    Display,
    /// スキャン: the parameter scan of the assembly's design ([`super::scan::panel`]).
    Scan,
    /// 構築: the monomers, the steps and the hand placement. Last, as serde requires of the
    /// catch-all.
    #[default]
    #[serde(other)]
    Build,
}

/// The assembly view's state shared by every document: the viewer and the display options
/// of its own (remembered between runs), and the orientation being picked.
///
/// Its style, look, outlines and background are the 3D view's ([`Display3d`], kept in
/// [`view3d::View3d`]): one set for both views. Those an earlier version saved here, apart
/// from the 3D view's, are not read: the 3D view's are taken.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AssemblyView {
    pub color: ColorMode,
    pub crystal: CrystalDisplay,
    /// Which hydrogen bonds and π-stacks are drawn.
    pub interactions: super::interactions::ShowInteractions,
    /// The panel's tab.
    pub tab: PanelTab,
    /// The step whose card shows its parameters (one at most).
    pub expanded: Option<usize>,
    /// The monomer whose name is being edited, and whether its field still has to take focus.
    #[serde(skip)]
    renaming: Option<(usize, bool)>,
    #[serde(skip)]
    viewport: Option<Viewport3d>,
    #[serde(skip)]
    orient: Option<OrientPick>,
    /// The selection rectangle a Ctrl+drag is drawing: where it began and where the pointer is.
    #[serde(skip)]
    band: Option<(Pos2, Pos2)>,
    /// Measuring mode, with the atoms picked.
    #[serde(skip)]
    measure: Option<Measuring>,
    /// The last thing the panel did or could not do, and whether it is a problem.
    #[serde(skip)]
    pub report: Option<(String, bool)>,
    /// The component 配置 → 追加 places.
    #[serde(skip)]
    add_component: usize,
    /// Clashes between molecules, checked when the build changes.
    #[serde(skip)]
    clashes: place::ClashCheck,
    /// Hydrogen bonds and π-stacks, found when the build changes.
    #[serde(skip)]
    contacts: contacts::ContactCheck,
}

impl AssemblyView {
    /// Compile the shaders of `look`, unless they are: whether they are (see
    /// [`Viewport3d::compile_shaders`]).
    pub fn compile_shaders(
        &mut self,
        look: super::viewport3d::ViewLook,
        render_state: &RenderState,
        ctx: &egui::Context,
    ) -> bool {
        let viewport = self.viewport.get_or_insert_with(Viewport3d::new);
        viewport.set_look(look);
        viewport.compile_shaders(render_state, ctx)
    }

    pub fn free(&mut self, render_state: &RenderState) {
        if let Some(viewport) = &mut self.viewport {
            viewport.free(render_state);
        }
    }

    /// Frame the whole assembly, as 視点をリセット does (nothing before the viewer has shown it).
    pub fn fit_view(&mut self) {
        if let Some(viewport) = &mut self.viewport {
            viewport.fit_view();
        }
    }

    /// The view as last drawn, as a PNG with a transparent background (see
    /// [`Viewport3d::render_png`]).
    pub fn render_png(&mut self, render_state: &RenderState) -> Result<Vec<u8>, String> {
        match &mut self.viewport {
            Some(viewport) => viewport.render_png(render_state),
            None => Err(t!("three_d.error.not_shown").to_owned()),
        }
    }

    /// Whether three atoms are being picked to orient a monomer.
    pub fn is_orienting(&self) -> bool {
        self.orient.is_some()
    }

    /// Start picking the orientation atoms of `component` (which ends measuring).
    pub fn start_orienting(&mut self, component: usize) {
        self.orient = Some(OrientPick {
            component,
            atoms: Vec::new(),
        });
        self.measure = None;
        self.report = None;
    }

    /// Whether clicks in the viewer pick atoms to measure.
    pub fn is_measuring(&self) -> bool {
        self.measure.is_some()
    }

    /// Switch measuring on (not while orienting a monomer) or off, letting the picks go.
    pub fn set_measuring(&mut self, on: bool) {
        if !on {
            self.measure = None;
        } else if self.measure.is_none() && self.orient.is_none() {
            self.measure = Some(Measuring::default());
        }
    }
}

/// Bring the monomer that follows the document's 3D model up to date with it, as one undo step
/// ([`Document::follow_3d_model`]), and the atoms picked in `view` (to measure, or to orient
/// it) with its atoms: those found again follow them, the others are let go. The status bar's
/// message when the monomer was taken again, saying what no longer fits.
pub fn follow_model(doc: &mut Document, view: &mut AssemblyView) -> Option<String> {
    let followed = doc.follow_3d_model()?;
    let state = &doc.assembly;
    let name = state.design.components[followed.component].name.clone();
    let map = &followed.atoms;
    let mut picks_lost = false;
    if let Some(measuring) = &mut view.measure
        && (measuring.state, measuring.lineage) == (state.id(), state.lineage())
    {
        picks_lost |= measuring
            .pick
            .renumber(followed.component_id, |i| map.get(i));
    }
    if let Some(pick) = view
        .orient
        .as_mut()
        .filter(|o| o.component == followed.component)
    {
        let before = pick.atoms.len();
        pick.atoms = pick.atoms.iter().filter_map(|&i| map.get(i)).collect();
        picks_lost |= pick.atoms.len() < before;
    }
    let mut message = if followed.orient_reset {
        t!("assembly.view.followed_orient_reset", name = name)
    } else {
        t!("assembly.view.followed", name = name)
    };
    if picks_lost {
        message.push(' ');
        message.push_str(t!("assembly.view.followed_picks_reset"));
    }
    Some(message)
}

/// What each atom is coloured by in `mode`: its element, or its molecule's or its monomer's
/// unit. The viewer takes the colours from the look's palette (moleucle_3dview_rs's unit
/// colouring: a unit's carbons in its colour, hydrogens lighter, heteroatoms by element).
pub fn atom_paints(built: &Built, mode: ColorMode) -> Vec<Paint> {
    match mode {
        ColorMode::Element => vec![Paint::Element; built.atoms.len()],
        ColorMode::Molecule => built
            .molecule_of_atom
            .iter()
            .map(|&m| Paint::Unit(m))
            .collect(),
        ColorMode::Component => built
            .molecule_of_atom
            .iter()
            .map(|&m| Paint::Unit(built.component_of_molecule[m]))
            .collect(),
    }
}

/// The central area in the assembly view, drawn as `display` says (the settings it shares
/// with the 3D view), on its background (the look's own, or the colour picked): what is drawn
/// on it takes the colours that read on it.
pub fn viewer_area(
    ui: &mut egui::Ui,
    _title: &str,
    doc: Option<&mut Document>,
    view: &mut AssemblyView,
    display: &Display3d,
    render_state: Option<&RenderState>,
) {
    // The look's own background, or the one picked.
    let ground = super::background::color(display.screen_background());
    let ink = theme::OnGround::of(ground);
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, ground);
    *ui.visuals_mut() = ink.visuals();
    ui.visuals_mut().override_text_color = Some(ink.text);

    let Some(doc) = doc else { return };
    if ui.ctx().memory(|m| m.focused().is_none()) {
        shortcuts(ui, &mut doc.assembly, view);
    }
    // An orientation in progress for a monomer that has gone (undo) is dropped.
    if view
        .orient
        .as_ref()
        .is_some_and(|o| o.component >= doc.assembly.design.components.len())
    {
        view.orient = None;
    }
    orient_prompt(ui, &doc.assembly, view);
    if !view.is_orienting() && !doc.assembly.is_empty() {
        let images_hidden = doc
            .assembly
            .built()
            .is_ok_and(|built| hides_images(view, &built));
        measure_bar(ui, view, images_hidden, ink.muted);
    }

    let message = if doc.assembly.is_empty() {
        Some(t!("assembly.view.no_monomers").to_owned())
    } else if let Err(e) = doc.assembly.built() {
        Some(e.to_string())
    } else if render_state.is_none() {
        Some(t!("assembly.view.no_renderer").to_owned())
    } else {
        None
    };
    match (message, render_state) {
        (None, Some(render_state)) => {
            viewer(
                ui,
                &mut doc.assembly,
                view,
                display,
                render_state,
                (ground, ink),
            );
        }
        (message, _) => {
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new(message.unwrap_or_default())
                        .size(12.0)
                        .color(ink.muted),
                );
            });
        }
    }
}

/// While orienting a monomer, the prompt for the next atom and a cancel button (nothing
/// otherwise: the viewer has no header bar).
fn orient_prompt(ui: &mut egui::Ui, state: &AssemblyState, view: &mut AssemblyView) {
    let Some(pick) = &view.orient else { return };
    let mut cancel = false;
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        let name = state
            .design
            .components
            .get(pick.component)
            .map_or("", |c| c.name.as_str());
        let next = pick.atoms.len().min(2);
        ui.label(
            RichText::new(t!(
                "assembly.view.orient_prompt",
                name = name,
                role = orient_role(next),
                step = pick.atoms.len() + 1
            ))
            .size(12.0)
            .color(PICK_STROKE),
        );
        cancel = ui
            .add(Button::new(t!("assembly.view.orient_stop")).small())
            .on_hover_text(t!("assembly.view.orient_stop_tip"))
            .clicked();
    });
    if cancel {
        view.orient = None;
    }
}

/// Over the viewer: the measuring switch and, while measuring, what to click (and that the
/// crystal's periodic images are hidden, when they are, in `muted`).
fn measure_bar(ui: &mut egui::Ui, view: &mut AssemblyView, images_hidden: bool, muted: Color32) {
    let mut on = view.is_measuring();
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        let toggle = ui
            .selectable_label(on, RichText::new(t!("assembly.measure.tool")).size(12.0))
            .on_hover_text(t!("assembly.measure.tool_tip"));
        if toggle.clicked() {
            on = !on;
        }
        if on {
            ui.label(
                RichText::new(t!("assembly.measure.prompt"))
                    .size(12.0)
                    .color(PICK_STROKE),
            );
            if images_hidden {
                ui.label(
                    RichText::new(t!("assembly.measure.images_hidden"))
                        .size(12.0)
                        .color(muted),
                );
            }
        }
    });
    if on != view.is_measuring() {
        view.set_measuring(on);
    }
}

/// Undo, redo, M (measure), Escape (stop orienting or measuring, clear the selection) and
/// Delete or Backspace (remove the selected molecules) from the keyboard.
fn shortcuts(ui: &egui::Ui, state: &mut AssemblyState, view: &mut AssemblyView) {
    let keys = ViewerKeys::take(ui.ctx());
    if keys.undo {
        history(state, view, false);
    }
    if keys.redo {
        history(state, view, true);
    }
    if input::take_measure_key(ui.ctx()) {
        view.set_measuring(!view.is_measuring());
    }
    if keys.escape {
        escape(state, view);
    }
    if keys.delete {
        remove_selected(state, view);
    }
}

/// Delete: remove the selected molecules as one undo step, each as the 配置 section's 削除
/// button removes it — a hand-placed molecule is deleted, one the steps made is taken out of
/// the steps (手順に戻す brings those back). Not while measuring or orienting a monomer, which
/// show no selection.
fn remove_selected(state: &mut AssemblyState, view: &mut AssemblyView) {
    if view.orient.is_some() || view.measure.is_some() {
        return;
    }
    let count = state.built().map_or(0, |b| b.molecule_count());
    let mut molecules: Vec<usize> = state
        .selection()
        .iter()
        .copied()
        .filter(|&m| m < count)
        .collect();
    // From the last: removing a molecule renumbers only those after it.
    molecules.sort_unstable_by(|a, b| b.cmp(a));
    let removed = match molecules.as_slice() {
        [] => return,
        &[m] => state
            .edit(|d| d.remove_molecule(m))
            .then(|| t!("assembly.place.report.removed", molecule = m + 1)),
        many => {
            let n = state.edit(|d| many.iter().filter(|&&m| d.remove_molecule(m)).count());
            (n > 0).then(|| tn!("assembly.place.report.removed_many", n))
        }
    };
    if let Some(text) = removed {
        state.select(None);
        view.report = Some((text, false));
    }
}

/// Escape: stop orienting, else stop measuring, else clear the selection.
fn escape(state: &mut AssemblyState, view: &mut AssemblyView) {
    if view.orient.take().is_none() && view.measure.take().is_none() {
        state.select(None);
    }
}

fn history(state: &mut AssemblyState, view: &mut AssemblyView, redo: bool) {
    let done = if redo { state.redo() } else { state.undo() };
    view.report = Some(match (done, redo) {
        (true, false) => (t!("assembly.view.undone").to_owned(), false),
        (true, true) => (t!("assembly.view.redone").to_owned(), false),
        (false, false) => (t!("assembly.view.nothing_to_undo").to_owned(), false),
        (false, true) => (t!("assembly.view.nothing_to_redo").to_owned(), false),
    });
}

/// The viewer: the built assembly (or, while orienting, the one monomer) with picking.
fn viewer(
    ui: &mut egui::Ui,
    state: &mut AssemblyState,
    view: &mut AssemblyView,
    display: &Display3d,
    render_state: &RenderState,
    (ground, ink): (Color32, theme::OnGround),
) {
    let viewport = view.viewport.get_or_insert_with(Viewport3d::new);
    viewport.set_display(display, ground);
    if viewport.show_compiling(ui, render_state) {
        return;
    }

    if let Some(pick) = view.orient.clone() {
        view.band = None;
        let Some(component) = state.design.components.get(pick.component) else {
            return;
        };
        viewport.set_cell(None, None);
        viewport.sync_scene(
            Some(Scene {
                // One source per monomer of each document, apart from the assembly's.
                source: (state.id() << 16) | (pick.component as u64 + 1),
                revision: state.revision(),
                atoms: &component.atoms,
                bonds: &component.bonds,
                // Its segments, as every copy of it is drawn.
                segments: component.atom_segments().unwrap_or(Segments::none()),
            }),
            0,
            || vec![Paint::Element; component.atoms.len()],
        );
        viewport.set_highlights(
            vec![moleucle_3dview_rs::AtomGroup {
                atom_indices: pick.atoms.clone(),
                color: SELECTED_COLOR,
            }],
            Vec::new(),
        );
        let frame = match viewport.show(ui, render_state, false) {
            Ok(frame) => frame,
            Err(e) => return failed(ui, &e, ink.warn),
        };
        orient_overlay(ui, viewport, &frame, component, &pick.atoms);
        if let Some(Hit::Atom(i)) = frame.primary {
            pick_orient_atom(state, view, i);
        }
        return;
    }

    let Ok(built) = state.built() else { return };
    let color = view.color;
    viewport.sync_scene(
        Some(Scene {
            source: state.id() << 16,
            revision: built.revision,
            atoms: &built.atoms,
            bonds: &built.bonds,
            segments: &built.segments,
        }),
        color as u64,
        || atom_paints(&built, color),
    );
    // A crystal: the unit cell's outline and periodic images of the whole build (clicking an
    // image selects the molecule it is a copy of: the renderer reports primary indices; while
    // measuring there are none, see `shown_images`).
    viewport.set_cell(
        built
            .crystal
            .as_ref()
            .filter(|_| view.crystal.show_cell)
            .map(|c| c.cell.vectors()),
        shown_images(view.measure.is_some(), &view.crystal, &built),
    );
    let measuring = view.measure.is_some();
    let picked = measured(&mut view.measure, state, &built);
    // While measuring, clicks do not select, so the selection is not shown either.
    let selected: Vec<usize> = state
        .selection()
        .iter()
        .filter(|&&m| !measuring && m < built.molecule_count())
        .flat_map(|&m| built.molecule_atoms(m))
        .collect();
    let clashes = view.clashes.get(ui.ctx(), state.id(), &built).map(|c| c.0);
    let clashing = clashes
        .as_deref()
        .map(place::clash_atoms)
        .unwrap_or_default();
    viewport.set_highlights(
        exclusive_groups(&[
            (&picked, SELECTED_COLOR),
            (&selected, SELECTED_COLOR),
            (&clashing, place::CLASH_HIGHLIGHT),
        ]),
        Vec::new(),
    );
    // Ctrl: the drag draws a rectangle that selects the molecules it takes in. Alt or Shift
    // with a hand-placed molecule selected: the drag moves the selected ones, not the camera
    // (with none it does nothing). Neither while measuring, which selects nothing.
    let movable = !measuring
        && state
            .selection()
            .iter()
            .any(|&m| state.design.manual_index(m).is_some());
    let held = input::held(ui);
    if measuring {
        view.band = None;
    }
    let banding = view.band.is_some() || (held.select && !measuring);
    viewport.claim_drag(banding || movable && held.moves_or_turns());
    let frame = match viewport.show(ui, render_state, false) {
        Ok(frame) => frame,
        Err(e) => return failed(ui, &e, ink.warn),
    };
    let show = view.interactions;
    if let Some((found, _)) = view.contacts.get(ui.ctx(), state.id(), &built, show) {
        contacts::overlay(ui, viewport, &frame, &built, &found, show);
    }
    place::overlay(ui, viewport, &frame, state, &built, clashes.as_deref());
    assembly_overlay(ui, &frame, state, &built);
    if measuring {
        measure_overlay(ui, viewport, &frame, &built, &picked);
    } else if let Some(delta) = frame.drag {
        if banding {
            let (origin, pointer) =
                ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos()));
            view.band = match view.band {
                Some((start, end)) => Some((start, pointer.unwrap_or(end + delta))),
                None => origin.map(|start| (start, pointer.unwrap_or(start + delta))),
            };
        } else {
            place::drag_selected(state, viewport, &frame, delta, held.turn);
        }
    } else if let Some((start, end)) = view.band.take() {
        let area = egui::Rect::from_two_pos(start, end);
        let inside = view3d::atoms_inside(&built.atoms, area, |p| viewport.project(frame.rect, p));
        state.add_to_selection(molecules_of(&built, inside));
    }
    if let Some(band) = view.band {
        view3d::draw_band(ui, frame.rect, band);
    }
    if let Some(hit) = frame.primary {
        click(state, view, &built, hit, held.select);
    }
}

/// The molecules of `built` that `atoms` belong to, each once, in the order of the atoms.
fn molecules_of(built: &Built, atoms: impl IntoIterator<Item = usize>) -> Vec<usize> {
    let mut molecules = Vec::new();
    for m in atoms
        .into_iter()
        .filter_map(|a| built.molecule_of_atom.get(a).copied())
    {
        if !molecules.contains(&m) {
            molecules.push(m);
        }
    }
    molecules
}

/// The periodic images drawn around `built`'s crystal. None while measuring: the renderer
/// reports a click on an image as the atom it repeats, so a measurement would silently use
/// that atom's place instead of the image's — only the atoms themselves can be picked.
fn shown_images(measuring: bool, display: &CrystalDisplay, built: &Built) -> Option<CellImages> {
    let images = if measuring { [1; 3] } else { display.images };
    built.cell.map(|c| (c.vectors(), images))
}

/// Whether measuring hides periodic images that would otherwise be drawn around `built`.
fn hides_images(view: &AssemblyView, built: &Built) -> bool {
    view.is_measuring() && built.cell.is_some() && view.crystal.images.iter().any(|&n| n > 1)
}

/// A click in the viewer on `hit` of `built`: while measuring it picks atoms (a bond, its two
/// ends; empty space lets them go), otherwise it selects the molecule hit — with Ctrl (`add`)
/// it adds it to the selection or takes it out, as a Ctrl+click on an atom does in the 3D view.
fn click(state: &mut AssemblyState, view: &mut AssemblyView, built: &Built, hit: Hit, add: bool) {
    if let Some(pick) = measure_pick(&mut view.measure, state) {
        let atom = |a: usize| AtomRef::of(&state.design, built, a);
        match hit {
            Hit::Atom(a) => {
                if let Some(a) = atom(a) {
                    pick.click(a);
                }
            }
            Hit::Bond(b) => {
                if let Some(b) = built.bonds.get(b)
                    && let (Some(begin), Some(end)) = (atom(b.begin), atom(b.end))
                {
                    pick.pick_pair(begin, end);
                }
            }
            Hit::Nothing => pick.clear(),
        }
        return;
    }
    let molecule = match hit {
        Hit::Atom(a) => built.molecule_of_atom.get(a).copied(),
        Hit::Bond(b) => built
            .bonds
            .get(b)
            .and_then(|b| built.molecule_of_atom.get(b.begin).copied()),
        Hit::Nothing => None,
    };
    match (add, molecule) {
        (true, Some(m)) => state.toggle_selected(m),
        // A Ctrl+click on empty space keeps the selection.
        (true, None) => {}
        (false, m) => state.select(m),
    }
}

/// The atoms being measured in `state`'s assembly: none yet if they were picked in another
/// document's, or in another design of this one's.
fn measure_pick<'a>(
    measure: &'a mut Option<Measuring>,
    state: &AssemblyState,
) -> Option<&'a mut MeasurePick> {
    let measuring = measure.as_mut()?;
    if (measuring.state, measuring.lineage) != (state.id(), state.lineage()) {
        *measuring = Measuring {
            state: state.id(),
            lineage: state.lineage(),
            pick: MeasurePick::default(),
        };
    }
    Some(&mut measuring.pick)
}

/// The measured atoms' indices in `built` (`state`'s build), letting go of those it no longer
/// has.
fn measured(measure: &mut Option<Measuring>, state: &AssemblyState, built: &Built) -> Vec<usize> {
    measure_pick(measure, state)
        .map(|pick| pick.follow(&state.design, built))
        .unwrap_or_default()
}

#[cfg(test)]
fn measured_atoms(state: &AssemblyState, view: &mut AssemblyView, built: &Built) -> Vec<usize> {
    measured(&mut view.measure, state, built)
}

/// Atom `a` of `built` named for the measurement: its element and number in its monomer, and
/// its molecule.
fn measured_atom_name(built: &Built, a: usize) -> String {
    let m = built.molecule_of_atom[a];
    t!(
        "assembly.measure.atom",
        atom = format!(
            "{}{}",
            built.atoms[a].element,
            a - built.molecule_start[m] + 1
        ),
        n = m + 1
    )
}

/// The measured atoms numbered in order and joined, with what they measure.
fn measure_overlay(
    ui: &egui::Ui,
    viewport: &Viewport3d,
    frame: &Frame3d,
    built: &Built,
    picked: &[usize],
) {
    let painter = ui.painter_at(frame.rect);
    let at = |i: usize| {
        built
            .atoms
            .get(i)
            .and_then(|a| viewport.project(frame.rect, a.pos))
    };
    let points: Vec<Pos2> = picked.iter().filter_map(|&i| at(i)).collect();
    if points.len() != picked.len() {
        return;
    }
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
            &painter,
            p + vec2(7.0, -16.0),
            format!("{} {}", n + 1, measured_atom_name(built, i)),
            PICK_STROKE,
        );
    }
    if let Some(value) = measure::measure(built, picked) {
        let centre = points
            .iter()
            .fold(Pos2::ZERO, |acc, p| acc + p.to_vec2() / points.len() as f32);
        tag(
            &painter,
            centre + vec2(6.0, 6.0),
            value.to_string(),
            Color32::WHITE,
        );
    }
}

fn failed(ui: &mut egui::Ui, e: &str, warn: Color32) {
    ui.label(RichText::new(t!("assembly.view.render_failed", error = e)).color(warn));
}

/// Add atom `i` to the orientation being picked; the third one sets the orientation.
fn pick_orient_atom(state: &mut AssemblyState, view: &mut AssemblyView, i: usize) {
    let Some(pick) = &mut view.orient else { return };
    if let Some(at) = pick.atoms.iter().position(|&a| a == i) {
        // Clicking a picked atom again takes it (and those after it) back.
        pick.atoms.truncate(at);
        return;
    }
    pick.atoms.push(i);
    if pick.atoms.len() < 3 {
        return;
    }
    let (component, atoms) = (
        pick.component,
        [pick.atoms[0], pick.atoms[1], pick.atoms[2]],
    );
    view.orient = None;
    let Some(c) = state.design.components.get(component) else {
        return;
    };
    match crate::assembly::model::orientation(&c.atoms, atoms) {
        Ok(_) => {
            let name = c.name.clone();
            state.edit(|d| d.components[component].orient = Some(atoms));
            view.report = Some((
                t!(
                    "assembly.view.oriented",
                    name = name,
                    a = atoms[0] + 1,
                    b = atoms[1] + 1,
                    c = atoms[2] + 1
                ),
                false,
            ));
        }
        Err(e) => view.report = Some((e.to_string(), true)),
    }
}

/// A label on a dark plate, so it reads over any atom colour.
fn tag(painter: &egui::Painter, pos: Pos2, text: String, color: Color32) {
    let galley = painter.layout_no_wrap(text, egui::FontId::proportional(11.0), color);
    let r = egui::Rect::from_min_size(pos, galley.size()).expand2(vec2(4.0, 1.0));
    painter.rect_filled(r, 3.0, LABEL_BACK);
    painter.galley(pos, galley, color);
}

fn orient_overlay(
    ui: &egui::Ui,
    viewport: &Viewport3d,
    frame: &Frame3d,
    component: &Component,
    picked: &[usize],
) {
    let painter = ui.painter_at(frame.rect);
    let at = |i: usize| {
        component
            .atoms
            .get(i)
            .and_then(|a| viewport.project(frame.rect, a.pos))
    };
    let points: Vec<Pos2> = picked.iter().filter_map(|&i| at(i)).collect();
    if points.len() >= 2 {
        painter.add(egui::Shape::dashed_line(
            &points,
            Stroke::new(1.5, PICK_STROKE),
            5.0,
            3.0,
        ));
    }
    for (n, &i) in picked.iter().enumerate() {
        if let Some(p) = at(i) {
            tag(
                &painter,
                p + vec2(7.0, -16.0),
                format!("{} {}{}", orient_role(n), component.atoms[i].element, i + 1),
                PICK_STROKE,
            );
        }
    }
    if let Some(Hit::Atom(i)) = frame.hovered
        && let Some(pointer) = ui.ctx().pointer_hover_pos()
        && let Some(atom) = component.atoms.get(i)
    {
        tag(
            &painter,
            pointer + vec2(14.0, 10.0),
            format!("{}{}", atom.element, i + 1),
            dark::TEXT,
        );
    }
}

/// The molecule under the pointer, named.
fn assembly_overlay(ui: &egui::Ui, frame: &Frame3d, state: &AssemblyState, built: &Built) {
    let painter = ui.painter_at(frame.rect);
    if let Some(Hit::Atom(a)) = frame.hovered
        && let Some(pointer) = ui.ctx().pointer_hover_pos()
        && let Some(&m) = built.molecule_of_atom.get(a)
    {
        let name = state
            .design
            .components
            .get(built.component_of_molecule[m])
            .map_or("", |c| c.name.as_str());
        let k = a - built.molecule_start[m];
        let how = if state.design.manual_index(m).is_some() {
            t!("assembly.view.placed_manually")
        } else {
            t!("assembly.view.placed_by_steps")
        };
        tag(
            &painter,
            pointer + vec2(14.0, 10.0),
            t!(
                "assembly.view.hover_molecule",
                n = m + 1,
                name = name,
                how = how,
                atom = format!("{}{}", built.atoms[a].element, k + 1)
            ),
            dark::TEXT,
        );
    }
}

/// Text colours for the panel on the light and the dark theme.
struct Ink {
    muted: Color32,
    warn: Color32,
}

impl Ink {
    fn of(ui: &egui::Ui) -> Self {
        if ui.visuals().dark_mode {
            Self {
                muted: dark::MUTED,
                warn: theme::ORANGE_ON_DARK,
            }
        } else {
            Self {
                muted: theme::light::MUTED,
                warn: theme::ORANGE_TEXT,
            }
        }
    }

    fn muted(&self, text: impl Into<String>) -> RichText {
        RichText::new(text).size(11.0).color(self.muted)
    }
}

/// A structural change to the design, applied once the panel has let go of it.
enum Change {
    AddModel,
    RemoveComponent(usize),
    SetBase(usize),
    ClearOrient(usize),
    AddStep(Step),
    RemoveStep(usize),
    /// Move the step at the first index to the second (the others close up).
    MoveStep(usize, usize),
    /// Insert a copy of the step right after it.
    DuplicateStep(usize),
    /// Switch the step on or off.
    ToggleStep(usize),
}

/// The right panel's contents in the assembly view, under its title: while measuring, what is
/// measured (above the tabs, so it stays in sight), the tabs, the tab's contents (scrolling),
/// and a footer with the counts and undo / redo. The スキャン tab draws the parameter scan with
/// `scan`'s state. Returns a message for the status bar when a point of the scan was applied.
pub fn panel(
    ui: &mut egui::Ui,
    doc: Option<&mut Document>,
    view: &mut AssemblyView,
    display: &mut Display3d,
    scan: &mut super::scan::ScanPanel,
    out: &mut Vec<Command>,
) -> Option<String> {
    let ink = Ink::of(ui);
    let look = Look::of(ui);
    let Some(doc) = doc else {
        ui.label(ink.muted(t!("assembly.view.no_document")));
        return None;
    };
    if view.is_measuring() {
        measure_section(ui, &mut doc.assembly, view, &look, &ink);
    }
    let tabs = [
        panel::Tab::new(PanelTab::Build, t!("assembly.view.tab_build")),
        panel::Tab::new(PanelTab::Display, t!("assembly.view.tab_display")),
        panel::Tab::new(PanelTab::Scan, t!("assembly.view.tab_scan")),
    ];
    if let Some(tab) = panel::tabs(ui, view.tab, &tabs) {
        view.tab = tab;
    }
    let model_name = model_name(doc);
    let has_model = doc.three_d.model().is_some();
    let softcore = SoftCoreStatus::of(doc);
    let mut changes = Vec::new();

    panel::footer(ui, |ui| footer(ui, &mut doc.assembly, view, &look, &ink));
    let tab = view.tab;
    if tab == PanelTab::Scan {
        return panel::scroll(ui, tab, |ui| {
            super::scan::panel(ui, scan, Some(doc), ViewMode::Assembly, out)
        });
    }
    panel::scroll(ui, tab, |ui| {
        let state = &mut doc.assembly;
        match tab {
            PanelTab::Build => {
                build_tab(
                    ui,
                    state,
                    view,
                    (&look, &ink),
                    has_model,
                    &softcore,
                    out,
                    &mut changes,
                );
            }
            PanelTab::Display => {
                display_tab(ui, state, view, display, (&look, &ink), out);
            }
            PanelTab::Scan => {}
        }
    });

    for change in changes {
        apply(change, doc, &model_name, view);
    }
    None
}

/// While measuring, above the tabs: the atoms picked, what they measure, and buttons to copy it
/// and to let the atoms go.
fn measure_section(
    ui: &mut egui::Ui,
    state: &mut AssemblyState,
    view: &mut AssemblyView,
    look: &Look,
    ink: &Ink,
) {
    panel::caption(ui, t!("assembly.measure.title"));
    let Ok(built) = state.built() else { return };
    let picked = measured(&mut view.measure, state, &built);
    if picked.is_empty() {
        ui.label(ink.muted(t!("assembly.measure.prompt")));
        return;
    }
    let atoms = picked
        .iter()
        .map(|&a| measured_atom_name(&built, a))
        .collect::<Vec<_>>()
        .join(" – ");
    ui.label(RichText::new(&atoms).size(12.0).color(look.accent));
    let value = measure::measure(&built, &picked);
    let mut clear = false;
    ui.horizontal_wrapped(|ui| {
        if let Some(value) = value {
            let name = match value {
                Measure::Distance(_) => t!("three_d.view.distance"),
                Measure::Angle(_) => t!("three_d.view.angle"),
                Measure::Dihedral(_) => t!("three_d.view.dihedral"),
            };
            ui.label(ink.muted(name));
            ui.label(RichText::new(value.to_string()).size(13.0).strong());
            if ui
                .add(Button::new(t!("assembly.measure.copy")).small())
                .on_hover_text(t!("assembly.measure.copy_tip"))
                .clicked()
            {
                ui.ctx().copy_text(format!("{atoms}: {value}"));
                view.report = Some((t!("assembly.measure.copied").to_owned(), false));
            }
        }
        clear = ui
            .add(Button::new(t!("assembly.measure.clear")).small())
            .clicked();
    });
    if clear && let Some(pick) = measure_pick(&mut view.measure, state) {
        pick.clear();
    }
    ui.add_space(4.0);
}

/// The 構築 tab: the monomers, the steps' pipeline and the box adding one, and the hand
/// placement.
#[allow(clippy::too_many_arguments)]
fn build_tab(
    ui: &mut egui::Ui,
    state: &mut AssemblyState,
    view: &mut AssemblyView,
    (look, ink): (&Look, &Ink),
    has_model: bool,
    softcore: &SoftCoreStatus,
    out: &mut Vec<Command>,
    changes: &mut Vec<Change>,
) {
    panel::caption(ui, t!("assembly.view.section_monomers"));
    components_section(ui, state, view, look, has_model, out, changes);
    if !state.is_empty() {
        ui.add_space(8.0);
        pipeline::pipeline(ui, state, view, look, ink, changes);
        ui.add_space(8.0);
        pipeline::add_box(ui, look, state, changes);
        ui.add_space(8.0);
        if ui
            .add(Button::new(t!("assembly.view.scan")))
            .on_hover_text(t!("assembly.view.scan_tip"))
            .clicked()
        {
            out.push(Command::OpenScan);
        }
        softcore_row(ui, state, softcore, ink, out);
    }
    panel::caption(ui, t!("assembly.view.section_placement"));
    style::card(ui, look, false, 0.0, |ui| {
        place::section(ui, state, view, ink)
    });
}

/// Whether a soft-core build of the document runs, and of what.
struct SoftCoreStatus {
    /// Any build of the document (the 3D model's too) runs.
    busy: bool,
    /// The stage of the assembly's build, while one runs.
    assembly: Option<String>,
}

impl SoftCoreStatus {
    fn of(doc: &Document) -> Self {
        let run = doc.softcore.as_ref().filter(|r| r.is_running());
        Self {
            busy: run.is_some(),
            assembly: run
                .filter(|r| r.target == crate::softcore::Target::Assembly)
                .map(|r| r.stage_label()),
        }
    }
}

/// ソフトコア最適化 of the assembly: the button (its result opens as a new document), or the
/// build's progress and Cancel while it runs.
fn softcore_row(
    ui: &mut egui::Ui,
    state: &mut AssemblyState,
    softcore: &SoftCoreStatus,
    ink: &Ink,
    out: &mut Vec<Command>,
) {
    let refused = match state.built() {
        Ok(built) => crate::softcore::refusal(built.molecule_count()),
        Err(e) => Some(e.to_string()),
    };
    ui.horizontal_wrapped(|ui| {
        let (button, run) = Button::new(t!("softcore.assembly_button"))
            .enabled(refused.is_none() && !softcore.busy)
            .stops(t!("common.cancel"), softcore.assembly.is_some())
            .show(ui);
        if let Some(stage) = &softcore.assembly {
            ui.spinner();
            ui.label(ink.muted(stage));
        } else {
            let button = button.on_hover_text(t!("softcore.assembly_tip"));
            if let Some(why) = &refused {
                button.on_disabled_hover_text(why);
            }
        }
        out.extend(run.map(|run| match run {
            Press::Start => Command::SoftCoreAssembly,
            Press::Stop => Command::CancelSoftCore,
        }));
    });
}

/// The 表示 tab: how the assembly is shown (its style, look, outline and background, which the
/// 3D view shares, and its colours), what it holds, and writing it out.
fn display_tab(
    ui: &mut egui::Ui,
    state: &mut AssemblyState,
    view: &mut AssemblyView,
    display: &mut Display3d,
    (look, ink): (&Look, &Ink),
    out: &mut Vec<Command>,
) {
    let has_crystal = state.built().is_ok_and(|b| b.crystal.is_some());
    panel::caption(ui, t!("assembly.view.section_appearance"));
    style::card(ui, look, false, 0.0, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(ink.muted(t!("assembly.view.style")));
            egui::ComboBox::from_id_salt("assembly_style")
                .selected_text(display.style.label())
                .show_ui(ui, |ui| {
                    for style in Style3d::ALL {
                        ui.selectable_value(&mut display.style, style, style.label());
                    }
                });
            if let Some(on) =
                super::look_picker::outline(ui, display.outline(), display.takes_outline())
            {
                display.set_outline(on);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(ink.muted(t!("three_d.look.label")));
            if let Some(look) = super::look_picker::show(ui, "assembly_look", display.look) {
                display.look = look;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(ink.muted(t!("assembly.view.color")));
            for mode in ColorMode::ALL {
                ui.selectable_value(&mut view.color, mode, mode.label());
            }
        });
        super::background::row(ui, display.background, display.look, ink.muted, out);
        crystal_display(ui, &mut view.crystal, has_crystal, ink);
        if ui
            .add_enabled(
                view.viewport.is_some(),
                Button::new(t!("assembly.view.reset_view")),
            )
            .on_hover_text(t!("assembly.view.reset_view_tip"))
            .clicked()
            && let Some(viewport) = &mut view.viewport
        {
            viewport.fit_view();
        }
    });

    panel::caption(ui, t!("assembly.view.section_interactions"));
    style::card(ui, look, false, 0.0, |ui| {
        contacts::toggles(ui, &mut view.interactions);
    });

    panel::caption(ui, t!("assembly.view.section_info"));
    style::card(ui, look, false, 0.0, |ui| {
        info_section(ui, state, ink);
        place::clash_info(ui, state, view, ink);
        contacts::info(ui, state, view, ink);
    });

    panel::caption(ui, t!("assembly.view.section_export"));
    style::card(ui, look, false, 0.0, |ui| {
        let can_export = state.built().is_ok_and(|b| !b.is_empty());
        ui.horizontal_wrapped(|ui| {
            for export in StructureFormat::ASSEMBLY
                .into_iter()
                .chain(StructureFormat::CRYSTAL)
            {
                let enabled = can_export && (!export.needs_crystal() || has_crystal);
                if ui
                    .add_enabled(enabled, Button::new(format!(".{}", export.extension())))
                    .on_hover_text(if export.needs_crystal() {
                        t!(
                            "assembly.export.to_format_crystal",
                            format = export.description()
                        )
                    } else {
                        t!("assembly.export.to_format", format = export.description())
                    })
                    .on_disabled_hover_text(if !can_export {
                        t!("assembly.export.nothing")
                    } else {
                        t!("assembly.export.needs_crystal")
                    })
                    .clicked()
                {
                    out.push(Command::AssemblyExport(export));
                }
            }
            if ui
                .add_enabled(can_export, Button::new(".png"))
                .on_hover_text(t!("three_d.view.export_image_tip"))
                .on_disabled_hover_text(t!("assembly.export.nothing"))
                .clicked()
            {
                out.push(Command::AssemblyImage);
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!state.is_empty(), Button::new(t!("assembly.export.save")))
                .on_hover_text(t!("assembly.export.save_tip"))
                .clicked()
            {
                out.push(Command::AssemblySave);
            }
            if ui
                .add(Button::new(t!("assembly.export.open")))
                .on_hover_text(t!("assembly.export.open_tip"))
                .clicked()
            {
                out.push(Command::AssemblyOpen);
            }
        });
    });
}

/// The footer under both tabs: the last report, the molecule, atom and bond counts, and undo /
/// redo.
fn footer(
    ui: &mut egui::Ui,
    state: &mut AssemblyState,
    view: &mut AssemblyView,
    look: &Look,
    ink: &Ink,
) {
    if let Some((text, problem)) = &view.report {
        let color = if *problem { ink.warn } else { ink.muted };
        ui.label(RichText::new(text).size(11.0).color(color));
    }
    let (molecules, atoms, bonds) = match state.built() {
        Ok(b) => (b.molecule_count(), b.atoms.len(), Some(b.bonds.len())),
        Err(_) => (
            state.design.molecule_count(),
            state.design.atom_count(),
            None,
        ),
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        // The unit follows the bold count; an unknown count reads as "—" with the plural unit.
        let counts = [
            (
                Some(molecules),
                tn!("assembly.view.unit_molecules", molecules),
            ),
            (Some(atoms), tn!("assembly.view.unit_atoms", atoms)),
            (bonds, tn!("assembly.view.unit_bonds", bonds.unwrap_or(0))),
        ];
        for (k, (n, unit)) in counts.into_iter().enumerate() {
            if k > 0 {
                ui.add_space(8.0);
            }
            let n = n.map_or_else(|| "—".to_owned(), |n| n.to_string());
            ui.label(RichText::new(n).size(12.5).strong().color(look.ink));
            ui.label(look.muted(unit));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            use crate::widgets::icons::Icon;
            let redo = style::tool(
                ui,
                look,
                Icon::Redo,
                t!("assembly.view.redo_tip"),
                state.can_redo(),
                false,
                false,
            );
            if redo.clicked() {
                history(state, view, true);
            }
            let undo = style::tool(
                ui,
                look,
                Icon::Undo,
                t!("assembly.view.undo_tip"),
                state.can_undo(),
                false,
                false,
            );
            if undo.clicked() {
                history(state, view, false);
            }
        });
    });
}

/// The name a monomer made from the document's 3D model gets: the file's name, or the
/// model's formula for a document never saved.
pub fn model_name(doc: &Document) -> String {
    doc.path
        .as_deref()
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .or_else(|| doc.three_d.model().map(|m| m.formula.clone()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "monomer".to_owned())
}

/// A monomer's molecular formula in Hill order (C, H, then the rest alphabetically; all
/// alphabetically without carbon), e.g. "C10H8".
fn formula(c: &Component) -> String {
    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    for a in &c.atoms {
        *counts.entry(a.element.as_str()).or_default() += 1;
    }
    let mut order: Vec<&str> = Vec::new();
    if counts.contains_key("C") {
        order.push("C");
        if counts.contains_key("H") {
            order.push("H");
        }
    }
    let rest: Vec<&str> = counts
        .keys()
        .copied()
        .filter(|e| !order.contains(e))
        .collect();
    order.extend(rest);
    order
        .iter()
        .map(|e| match counts[e] {
            1 => (*e).to_owned(),
            n => format!("{e}{n}"),
        })
        .collect()
}

fn apply(change: Change, doc: &mut Document, model_name: &str, view: &mut AssemblyView) {
    let state = &mut doc.assembly;
    match change {
        Change::AddModel => {
            if let Some(model) = doc.three_d.model() {
                let component =
                    Component::with_segments(model_name, model, &doc.three_d.edit.segments);
                view.report = Some((
                    tn!(
                        "assembly.view.monomer_added",
                        component.atoms.len(),
                        name = component.name
                    ),
                    false,
                ));
                // It follows the model from now on (and the one before it no more).
                state.edit(|d| d.add_model_component(component));
                doc.follow_3d_model();
            }
        }
        Change::RemoveComponent(i) => {
            state.edit(|d| d.remove_component(i));
            view.orient = None;
            view.renaming = None;
        }
        Change::SetBase(i) => state.edit(|d| d.base = i),
        Change::ClearOrient(i) => state.edit(|d| d.components[i].orient = None),
        Change::AddStep(step) => {
            let at = state.edit(|d| {
                d.steps.push(step);
                d.steps.len() - 1
            });
            view.expanded = Some(at);
        }
        Change::RemoveStep(i) => {
            state.edit(|d| d.steps.remove(i));
            view.expanded = match view.expanded {
                Some(e) if e == i => None,
                Some(e) if e > i => Some(e - 1),
                e => e,
            };
        }
        Change::MoveStep(from, to) => {
            if from == to || from.max(to) >= state.design.steps.len() {
                return;
            }
            state.edit(|d| {
                let step = d.steps.remove(from);
                d.steps.insert(to, step);
            });
            view.expanded = view
                .expanded
                .map(|e| pipeline::index_after_move(e, from, to));
        }
        Change::DuplicateStep(i) => {
            if let Some(step) = state.design.steps.get(i).cloned() {
                state.edit(|d| d.steps.insert(i + 1, step));
                view.expanded = Some(i + 1);
            }
        }
        Change::ToggleStep(i) => {
            if i < state.design.steps.len() {
                state.edit(|d| {
                    let on = d.steps[i].enabled_mut();
                    *on = !*on;
                });
            }
        }
    }
}

/// The monomers, one card each with its actions in a 「…」 menu; with none, how to add one.
fn components_section(
    ui: &mut egui::Ui,
    state: &mut AssemblyState,
    view: &mut AssemblyView,
    look: &Look,
    has_model: bool,
    out: &mut Vec<Command>,
    changes: &mut Vec<Change>,
) {
    if state.design.components.is_empty() {
        let inner = egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(look.muted(t!("assembly.view.no_monomers_short")));
                ui.horizontal_wrapped(|ui| {
                    add_buttons(ui, has_model, out, changes);
                });
            });
        style::dashed_box(ui, inner.response.rect, look.line);
        return;
    }
    let several = state.design.components.len() > 1;
    let base = state.design.base;
    let mut renamed = false;
    let mut stop_renaming = false;
    for (i, c) in state.design.components.iter_mut().enumerate() {
        ui.push_id(("component", i), |ui| {
            style::card(ui, look, false, 0.0, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(24.0);
                    match &mut view.renaming {
                        Some((k, focus)) if *k == i => {
                            let field = ui
                                .add(
                                    egui::TextEdit::singleline(&mut c.name)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(130.0),
                                )
                                .on_hover_text(t!("assembly.view.name_tip"));
                            if std::mem::take(focus) {
                                field.request_focus();
                            } else if field.lost_focus() {
                                stop_renaming = true;
                            }
                            renamed |= field.changed();
                        }
                        _ => {
                            let name = ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(&c.name)
                                            .monospace()
                                            .size(13.0)
                                            .color(look.ink),
                                    )
                                    .truncate()
                                    .sense(egui::Sense::click()),
                                )
                                .on_hover_text(tn!(
                                    "assembly.view.atoms_rename_tip",
                                    c.atoms.len()
                                ));
                            if name.double_clicked() {
                                view.renaming = Some((i, true));
                            }
                        }
                    }
                    if several && base == i {
                        ui.label(
                            RichText::new(t!("assembly.view.base"))
                                .size(10.5)
                                .color(look.accent),
                        )
                        .on_hover_text(t!("assembly.view.base_tip"));
                    }
                    if c.from_document_model {
                        ui.label(
                            RichText::new(t!("assembly.view.follows_model"))
                                .size(10.5)
                                .color(look.muted),
                        )
                        .on_hover_text(t!("assembly.view.follows_model_tip"));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let more = style::tool(
                            ui,
                            look,
                            crate::widgets::icons::Icon::More,
                            t!("assembly.view.monomer_actions"),
                            true,
                            false,
                            false,
                        );
                        egui::Popup::menu(&more).show(|ui| {
                            add_buttons(ui, has_model, out, changes);
                            ui.separator();
                            let picking = view.orient.as_ref().is_some_and(|o| o.component == i);
                            if ui
                                .add_enabled(!picking, Button::new(t!("assembly.view.orient")))
                                .on_hover_text(t!("assembly.view.orient_tip"))
                                .clicked()
                            {
                                view.start_orienting(i);
                            }
                            if ui
                                .add_enabled(
                                    c.orient.is_some(),
                                    Button::new(t!("assembly.view.clear_orient")),
                                )
                                .on_hover_text(t!("assembly.view.clear_orient_tip"))
                                .clicked()
                            {
                                changes.push(Change::ClearOrient(i));
                            }
                            if ui.add(Button::new(t!("assembly.view.rename"))).clicked() {
                                view.renaming = Some((i, true));
                            }
                            if ui
                                .add_enabled(
                                    several && base != i,
                                    Button::new(t!("assembly.view.set_base")),
                                )
                                .on_hover_text(t!("assembly.view.set_base_tip"))
                                .clicked()
                            {
                                changes.push(Change::SetBase(i));
                            }
                            ui.separator();
                            if ui
                                .add(Button::new(t!("assembly.view.remove")))
                                .on_hover_text(t!("assembly.view.remove_tip"))
                                .clicked()
                            {
                                changes.push(Change::RemoveComponent(i));
                            }
                        });
                        let formula = formula(c);
                        if formula != c.name {
                            ui.label(look.mono(formula, look.muted));
                        }
                    });
                });
                let picking = view.orient.as_ref().is_some_and(|o| o.component == i);
                if picking {
                    ui.label(
                        RichText::new(t!("assembly.view.orienting"))
                            .size(11.0)
                            .color(look.accent),
                    );
                } else if let Some([a, b, o]) = c.orient {
                    ui.label(look.muted(t!(
                        "assembly.view.orientation",
                        a = a + 1,
                        b = b + 1,
                        c = o + 1
                    )));
                }
            });
        });
    }
    if renamed {
        state.touch();
    }
    if stop_renaming {
        view.renaming = None;
    }
}

/// 今の 3D モデルを追加 and ファイルから追加….
fn add_buttons(
    ui: &mut egui::Ui,
    has_model: bool,
    out: &mut Vec<Command>,
    changes: &mut Vec<Change>,
) {
    if ui
        .add_enabled(has_model, Button::new(t!("assembly.view.add_model")))
        .on_hover_text(t!("assembly.view.add_model_tip"))
        .on_disabled_hover_text(t!("assembly.view.add_model_none"))
        .clicked()
    {
        changes.push(Change::AddModel);
    }
    if ui
        .add(Button::new(t!("assembly.view.add_file")))
        .on_hover_text(t!("assembly.view.add_file_tip"))
        .clicked()
    {
        out.push(Command::AssemblyAddFile);
    }
}

/// Width of the parameters' label column.
const LABEL_WIDTH: f32 = 56.0;
const FIELD_HEIGHT: f32 = 22.0;

/// One parameter row: the label, then `field` filling the rest of the width.
fn field_row(
    ui: &mut egui::Ui,
    label: &str,
    tip: &str,
    field: impl FnOnce(&mut egui::Ui) -> bool,
) -> bool {
    ui.horizontal(|ui| {
        let muted = theme::muted(ui.visuals().dark_mode);
        ui.allocate_ui_with_layout(
            vec2(LABEL_WIDTH, FIELD_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(LABEL_WIDTH);
                ui.label(RichText::new(label).size(12.0).color(muted))
                    .on_hover_text(tip);
            },
        );
        field(ui)
    })
    .inner
}

/// The width of each of `n` fields sharing the rest of the row.
fn share(ui: &egui::Ui, n: usize) -> f32 {
    let gaps = ui.spacing().item_spacing.x * (n.saturating_sub(1)) as f32;
    ((ui.available_width() - gaps) / n as f32).max(30.0)
}

/// A labelled number with a tooltip; returns whether it changed.
fn number(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f64,
    speed: f64,
    range: std::ops::RangeInclusive<f64>,
    suffix: &str,
    tip: &str,
) -> bool {
    field_row(ui, label, tip, |ui| {
        ui.add_sized(
            vec2(share(ui, 1), FIELD_HEIGHT),
            DragValue::new(value)
                .speed(speed)
                .range(range)
                .max_decimals(3)
                .suffix(suffix),
        )
        .on_hover_text(tip)
        .changed()
    })
}

fn count(ui: &mut egui::Ui, label: &str, value: &mut u32, tip: &str) -> bool {
    field_row(ui, label, tip, |ui| {
        ui.add_sized(
            vec2(share(ui, 1), FIELD_HEIGHT),
            DragValue::new(value)
                .speed(0.1)
                .range(1..=crate::assembly::model::MAX_STEP_COPIES),
        )
        .on_hover_text(tip)
        .changed()
    })
}

fn vector(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut [f64; 3],
    speed: f64,
    suffix: &str,
    tip: &str,
) -> bool {
    field_row(ui, label, tip, |ui| {
        let width = share(ui, 3);
        let mut changed = false;
        for (axis, v) in ["x", "y", "z"].iter().zip(value.iter_mut()) {
            changed |= ui
                .add_sized(
                    vec2(width, FIELD_HEIGHT),
                    DragValue::new(v)
                        .speed(speed)
                        .max_decimals(2)
                        .prefix(format!("{axis} "))
                        .suffix(suffix),
                )
                .on_hover_text(tip)
                .changed();
        }
        changed
    })
}

/// How sharply an arc of radius `radius` (Å) turns: degrees per ångström along it and the
/// length of a whole circle, or that it stays straight.
fn bend_curvature_text(radius: f64) -> String {
    if radius.is_nan() || radius <= 1e-6 {
        return t!("assembly.model.bend.straight").to_owned();
    }
    t!(
        "assembly.model.bend.curvature_value",
        per_angstrom = format!("{:.2}", (1.0 / radius).to_degrees()),
        circle = format!("{:.1}", std::f64::consts::TAU * radius)
    )
}

/// The step's parameters. Returns whether any changed.
fn step_params(ui: &mut egui::Ui, step: &mut Step, ink: &Ink) -> bool {
    if let Step::Lattice(lattice) = step {
        return lattice_params(ui, lattice, ink);
    }
    let mut changed = false;
    ui.spacing_mut().item_spacing.y = 4.0;
    match step {
        Step::Ring(Ring {
            n,
            radius,
            tilt_deg,
            ..
        }) => {
            changed |= count(
                ui,
                t!("assembly.model.ring.count"),
                n,
                t!("assembly.model.ring.count_tip"),
            );
            changed |= number(
                ui,
                t!("assembly.model.ring.radius"),
                radius,
                0.05,
                0.0..=1000.0,
                " Å",
                t!("assembly.model.ring.radius_tip"),
            );
            changed |= number(
                ui,
                t!("assembly.model.ring.tilt"),
                tilt_deg,
                0.5,
                -180.0..=180.0,
                "°",
                t!("assembly.model.ring.tilt_tip"),
            );
        }
        Step::Stack(Stack {
            n,
            rise,
            twist_deg,
            slip,
            ..
        }) => {
            changed |= count(
                ui,
                t!("assembly.model.stack.layers"),
                n,
                t!("assembly.model.stack.layers_tip"),
            );
            changed |= number(
                ui,
                t!("assembly.model.stack.rise"),
                rise,
                0.02,
                -1000.0..=1000.0,
                " Å",
                t!("assembly.model.stack.rise_tip"),
            );
            changed |= number(
                ui,
                t!("assembly.model.stack.twist"),
                twist_deg,
                0.5,
                -360.0..=360.0,
                "°",
                t!("assembly.model.stack.twist_tip"),
            );
            changed |= number(
                ui,
                t!("assembly.model.stack.slip"),
                slip,
                0.02,
                -100.0..=100.0,
                " Å",
                t!("assembly.model.stack.slip_tip"),
            );
            let radius = helix_radius(*slip, *twist_deg);
            field_row(
                ui,
                t!("assembly.model.stack.helix_radius"),
                t!("assembly.model.stack.helix_radius_tip"),
                |ui| {
                    ui.label(ink.muted(match radius {
                        Some(r) => format!("{:.3} Å", r.abs()),
                        None if *slip != 0.0 => {
                            t!("assembly.model.stack.no_helix_straight").to_owned()
                        }
                        None => t!("assembly.model.stack.no_helix_no_slip").to_owned(),
                    }));
                    false
                },
            );
        }
        Step::Array(Array {
            n,
            offset,
            euler_deg,
            ..
        }) => {
            changed |= count(
                ui,
                t!("assembly.model.array.count"),
                n,
                t!("assembly.model.array.count_tip"),
            );
            changed |= vector(
                ui,
                t!("assembly.model.array.offset"),
                offset,
                0.05,
                " Å",
                t!("assembly.model.array.offset_tip"),
            );
            changed |= vector(
                ui,
                t!("assembly.model.array.rotation"),
                euler_deg,
                0.5,
                "°",
                t!("assembly.model.array.rotation_tip"),
            );
        }
        Step::Transform(Transform {
            offset,
            euler_deg,
            pivot,
            ..
        }) => {
            changed |= vector(
                ui,
                t!("assembly.model.transform.offset"),
                offset,
                0.05,
                " Å",
                t!("assembly.model.transform.offset_tip"),
            );
            changed |= vector(
                ui,
                t!("assembly.model.transform.rotation"),
                euler_deg,
                0.5,
                "°",
                t!("assembly.model.transform.rotation_tip"),
            );
            changed |= field_row(
                ui,
                t!("assembly.model.transform.pivot"),
                t!("assembly.model.transform.pivot_tip"),
                |ui| {
                    let mut changed = false;
                    for (value, name) in [
                        (
                            Pivot::Centroid,
                            t!("assembly.model.transform.pivot_centroid"),
                        ),
                        (Pivot::Origin, t!("assembly.model.transform.pivot_origin")),
                    ] {
                        changed |= ui.selectable_value(pivot, value, name).changed();
                    }
                    changed
                },
            );
        }
        Step::Bend(Bend {
            radius,
            direction_deg,
            pivot,
            orient,
            ..
        }) => {
            changed |= number(
                ui,
                t!("assembly.model.bend.radius"),
                radius,
                0.05,
                0.0..=10000.0,
                " Å",
                t!("assembly.model.bend.radius_tip"),
            );
            changed |= number(
                ui,
                t!("assembly.model.bend.direction"),
                direction_deg,
                0.5,
                -180.0..=180.0,
                "°",
                t!("assembly.model.bend.direction_tip"),
            );
            changed |= field_row(
                ui,
                t!("assembly.model.bend.pivot"),
                t!("assembly.model.bend.pivot_tip"),
                |ui| {
                    let mut changed = false;
                    for (value, name) in [
                        (Pivot::Centroid, t!("assembly.model.bend.pivot_centroid")),
                        (Pivot::Origin, t!("assembly.model.bend.pivot_origin")),
                    ] {
                        changed |= ui.selectable_value(pivot, value, name).changed();
                    }
                    changed
                },
            );
            changed |= field_row(
                ui,
                t!("assembly.model.bend.orient"),
                t!("assembly.model.bend.orient_tip"),
                |ui| {
                    let mut changed = false;
                    for (value, name) in [
                        (
                            BendOrient::Tangent,
                            t!("assembly.model.bend.orient_tangent"),
                        ),
                        (BendOrient::Keep, t!("assembly.model.bend.orient_keep")),
                    ] {
                        changed |= ui.selectable_value(orient, value, name).changed();
                    }
                    changed
                },
            );
            let r = *radius;
            field_row(
                ui,
                t!("assembly.model.bend.curvature"),
                t!("assembly.model.bend.curvature_tip"),
                |ui| {
                    ui.label(ink.muted(bend_curvature_text(r)));
                    false
                },
            );
        }
        Step::Lattice(_) => unreachable!("edited by lattice_params"),
    }
    changed
}

/// The operations text being edited, and the operations it was last made from or turned
/// into: when the step's operations differ from those (undo, a preset, an opened file) the
/// text is made anew; otherwise it is kept, even while it does not parse.
#[derive(Debug, Clone)]
struct OpsText {
    text: String,
    synced: Vec<SymOp>,
}

/// The text to edit for the step's operations `ops`: the `previous` text while the step still
/// has the operations it was synced with, otherwise `ops` written out afresh.
fn ops_buffer(previous: Option<OpsText>, ops: &[SymOp]) -> OpsText {
    previous
        .filter(|b| b.synced == ops)
        .unwrap_or_else(|| OpsText {
            text: symop::format_list(ops),
            synced: ops.to_vec(),
        })
}

/// The crystal step's editor: space group, cell constants, repeats and the operations as
/// text. Returns whether the step changed.
fn lattice_params(ui: &mut egui::Ui, l: &mut Lattice, ink: &Ink) -> bool {
    let mut changed = false;
    let preset = symop::matching_preset(&l.symops);
    ui.horizontal_wrapped(|ui| {
        ui.label(ink.muted(t!("assembly.model.lattice.space_group")))
            .on_hover_text(t!("assembly.model.lattice.space_group_tip"));
        egui::ComboBox::from_id_salt("space_group")
            .selected_text(preset.map_or(t!("assembly.model.lattice.custom_ops"), |p| p.name))
            .show_ui(ui, |ui| {
                for p in symop::PRESETS {
                    if ui
                        .selectable_label(preset == Some(p), format!("{}  {}", p.name, p.hm))
                        .on_hover_text(p.system.label())
                        .clicked()
                    {
                        l.symops = p.symops();
                        changed = true;
                    }
                }
            });
        if let Some(p) = preset {
            ui.label(ink.muted(p.system.label()));
        }
    });
    ui.spacing_mut().item_spacing.y = 4.0;
    {
        let c = &mut l.cell;
        for (name, value) in [("a", &mut c.a), ("b", &mut c.b), ("c", &mut c.c)] {
            changed |= number(
                ui,
                name,
                value,
                0.02,
                0.1..=1000.0,
                " Å",
                t!("assembly.model.lattice.length_tip"),
            );
        }
        for (name, value, tip) in [
            ("α", &mut c.alpha, t!("assembly.model.lattice.alpha_tip")),
            ("β", &mut c.beta, t!("assembly.model.lattice.beta_tip")),
            ("γ", &mut c.gamma, t!("assembly.model.lattice.gamma_tip")),
        ] {
            changed |= number(ui, name, value, 0.1, 1.0..=179.0, "°", tip);
        }
        let tip = t!("assembly.model.lattice.repeats_tip");
        changed |= field_row(ui, t!("assembly.model.lattice.repeats"), tip, |ui| {
            let width = share(ui, 3);
            let mut changed = false;
            for (axis, n) in ["a", "b", "c"].iter().zip(l.reps.iter_mut()) {
                changed |= ui
                    .add_sized(
                        vec2(width, FIELD_HEIGHT),
                        DragValue::new(n)
                            .speed(0.05)
                            .range(1..=crate::assembly::model::MAX_REPEATS)
                            .prefix(format!("{axis} ")),
                    )
                    .on_hover_text(tip)
                    .changed();
            }
            changed
        });
    }

    ui.label(ink.muted(t!("assembly.model.lattice.symops")))
        .on_hover_text(t!("assembly.model.lattice.symops_tip"));
    let id = ui.make_persistent_id("symops");
    let mut buffer = ops_buffer(ui.data_mut(|d| d.get_temp::<OpsText>(id)), &l.symops);
    let edited = ui
        .add(
            egui::TextEdit::multiline(&mut buffer.text)
                .font(egui::TextStyle::Monospace)
                .desired_rows(4)
                .desired_width(f32::INFINITY),
        )
        .changed();
    let parsed = symop::parse_list(&buffer.text);
    if edited
        && let Ok(ops) = &parsed
        && *ops != l.symops
    {
        l.symops = ops.clone();
        buffer.synced = ops.clone();
        changed = true;
    }
    let problem = match &parsed {
        Err(e) => Some(e.clone()),
        Ok(_) => l.check().err(),
    };
    ui.data_mut(|d| d.insert_temp(id, buffer));
    if let Some(problem) = problem {
        ui.label(RichText::new(problem).size(11.0).color(ink.warn));
    } else {
        ui.label(ink.muted(t!(
            "assembly.model.lattice.summary",
            ops = l.symops.len(),
            cells = l.cell_count()
        )));
    }
    changed
}

/// The crystal's display options in the 表示 section.
fn crystal_display(ui: &mut egui::Ui, display: &mut CrystalDisplay, has_crystal: bool, ink: &Ink) {
    ui.add_enabled_ui(has_crystal, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut display.show_cell, t!("assembly.view.show_cell"))
                .on_hover_text(t!("assembly.view.show_cell_tip"))
                .on_disabled_hover_text(t!("assembly.view.needs_crystal"));
        });
        ui.horizontal_wrapped(|ui| {
            let tip = t!("assembly.view.images_tip");
            ui.label(ink.muted(t!("assembly.view.images")))
                .on_hover_text(tip);
            for (axis, n) in ["a", "b", "c"].iter().zip(display.images.iter_mut()) {
                ui.add(
                    DragValue::new(n)
                        .speed(0.05)
                        .range(1..=MAX_IMAGES)
                        .prefix(format!("{axis} ")),
                )
                .on_hover_text(tip)
                .on_disabled_hover_text(t!("assembly.view.needs_crystal"));
            }
        });
    });
}

fn info_section(ui: &mut egui::Ui, state: &mut AssemblyState, ink: &Ink) {
    match state.built() {
        Ok(built) => {
            egui::Grid::new("assembly_info")
                .num_columns(2)
                .spacing(vec2(16.0, 3.0))
                .show(ui, |ui| {
                    // The counts are in the footer; a crystal adds its cell here.
                    if let Some(crystal) = &built.crystal {
                        ui.label(ink.muted(t!("assembly.view.info_cell")))
                            .on_hover_text(t!("assembly.view.info_cell_tip"));
                        ui.label(format!("{:.1} Å³", crystal.cell.volume()));
                        ui.end_row();
                        ui.label(ink.muted("Z"))
                            .on_hover_text(t!("assembly.view.info_z_tip"));
                        ui.label(if crystal.asymmetric.len() == 1 {
                            crystal.z.to_string()
                        } else {
                            tn!(
                                "assembly.view.info_z_asymmetric",
                                crystal.asymmetric.len(),
                                z = crystal.z
                            )
                        });
                        ui.end_row();
                        ui.label(ink.muted(t!("assembly.view.info_density")))
                            .on_hover_text(t!("assembly.view.info_density_tip"));
                        ui.label(match built.density() {
                            Some(d) => format!("{d:.3} g/cm³"),
                            None => t!("assembly.view.info_density_unknown").to_owned(),
                        });
                        ui.end_row();
                    }
                });
            match state.selected() {
                Some(m) if m < built.molecule_count() => {
                    let name = state
                        .design
                        .components
                        .get(built.component_of_molecule[m])
                        .map_or("", |c| c.name.as_str());
                    ui.label(
                        RichText::new(t!(
                            "assembly.view.selected",
                            n = m + 1,
                            name = name,
                            first = built.molecule_start[m] + 1,
                            last = built.molecule_start[m + 1]
                        ))
                        .size(12.0),
                    );
                }
                _ => {
                    ui.label(ink.muted(t!("assembly.view.select_hint")));
                }
            }
        }
        Err(e) => {
            ui.label(RichText::new(e.to_string()).size(12.0).color(ink.warn));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembly::Design;
    use crate::assembly::model::Instance;
    use crate::three_d::{Atom3d, Bond3d};

    fn water() -> Component {
        Component {
            name: "water".into(),
            atoms: vec![
                Atom3d {
                    element: "O".into(),
                    pos: [0.0; 3],
                    ..Default::default()
                },
                Atom3d {
                    element: "H".into(),
                    pos: [0.96, 0.0, 0.0],
                    ..Default::default()
                },
                Atom3d {
                    element: "H".into(),
                    pos: [-0.24, 0.93, 0.0],
                    ..Default::default()
                },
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
        }
    }

    #[test]
    fn colours_follow_the_mode() {
        let mut state = AssemblyState::with_design(Design {
            components: vec![water()],
            steps: vec![Step::new_ring()],
            ..Default::default()
        });
        let built = state.built().unwrap();
        let by_element = atom_paints(&built, ColorMode::Element);
        assert!(by_element.iter().all(|p| *p == Paint::Element));
        assert_eq!(by_element.len(), built.atoms.len());
        let by_molecule = atom_paints(&built, ColorMode::Molecule);
        assert_eq!(by_molecule[0], by_molecule[2], "one molecule, one unit");
        assert_ne!(
            by_molecule[0], by_molecule[3],
            "the next molecule is another"
        );
        assert_eq!(by_molecule[0], Paint::Unit(0));
        let by_component = atom_paints(&built, ColorMode::Component);
        assert!(
            by_component.iter().all(|c| *c == Paint::Unit(0)),
            "one monomer"
        );
    }

    /// Every molecule's atoms are drawn as its monomer's segments say, through the 3D view's
    /// per-atom path: a segment's own colour rule wins over the colour mode, one that follows
    /// the view takes the mode's colours; its size, style, opacity and visibility hold in every
    /// copy. Without segments the assembly is drawn as before.
    #[test]
    fn segments_are_drawn_in_every_molecule() {
        use crate::three_d::segments::{SegmentColor, SegmentStyle};
        use moleucle_3dview_rs::{AtomMode, AtomStyle};
        let ring = |component: Component| {
            let mut state = AssemblyState::with_design(Design {
                components: vec![component],
                steps: vec![Step::new_ring()],
                ..Default::default()
            });
            state.built().unwrap()
        };
        let draw = |view: &mut Viewport3d, built: &Built, mode: ColorMode, source: u64| {
            view.sync_scene(
                Some(Scene {
                    source,
                    revision: built.revision,
                    atoms: &built.atoms,
                    bonds: &built.bonds,
                    segments: &built.segments,
                }),
                mode as u64,
                || atom_paints(built, mode),
            );
            view.drawn_atoms()
        };
        let plain = ring(water());
        assert!(plain.segments.is_empty());
        let mut view = Viewport3d::new();
        let before = draw(&mut view, &plain, ColorMode::Molecule, 1);
        assert_eq!((before.2.clone(), before.3.clone()), (None, None));

        // The oxygen red and twice as large, the first hydrogen half clear spheres.
        let red = [220, 20, 20];
        let mut component = water();
        let (segments, o) = Segments::default().with_new(&[0], 3).unwrap();
        let (mut segments, h) = segments.with_new(&[1], 3).unwrap();
        let s = segments.segment_mut(o).unwrap();
        (s.color, s.rgb, s.scale) = (SegmentColor::Uniform, red, 2.0);
        let s = segments.segment_mut(h).unwrap();
        (s.style, s.opacity) = (SegmentStyle::Spheres, 0.5);
        component.segments = segments;
        let built = ring(component.clone());
        assert_eq!(built.segments.of_atom.len(), built.atoms.len());
        let (colors, radii, visible, styles) = draw(&mut view, &built, ColorMode::Molecule, 2);
        let (colors, radii, styles) = (colors.unwrap(), radii.unwrap(), styles.unwrap());
        let (old_colors, old_radii) = (before.0.clone().unwrap(), before.1.clone().unwrap());
        assert!(visible.is_none());
        let starts = built.molecule_start.iter().take(built.molecule_count());
        for (m, &start) in starts.enumerate() {
            let [ox, h1, h2] = [0, 1, 2].map(|k| start + k);
            assert_eq!(colors[ox], [220.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0]);
            assert_eq!(radii[ox], old_radii[ox] * 2.0);
            // Following the view: the molecule's colour, as without segments.
            assert_eq!(colors[h1], old_colors[h1], "molecule {m}");
            assert_eq!((colors[h2], radii[h2]), (old_colors[h2], old_radii[h2]));
            assert_eq!(styles[h1], AtomStyle::new(AtomMode::Spheres, 0.5));
            assert_eq!(styles[ox], AtomStyle::opaque(AtomMode::BallStick));
            assert_eq!(styles[h2], AtomStyle::opaque(AtomMode::BallStick));
        }
        // Another colour mode: the red stays, the rest follows the mode.
        let (colors, ..) = draw(&mut view, &built, ColorMode::Element, 2);
        let colors = colors.unwrap();
        let (by_element, ..) = draw(&mut Viewport3d::new(), &plain, ColorMode::Element, 1);
        let by_element = by_element.unwrap();
        assert_eq!(colors[3], [220.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0, 1.0]);
        assert_eq!(colors[4], by_element[4]);

        // A hidden segment is hidden in every copy.
        component.segments.segment_mut(o).unwrap().visible = false;
        let built = ring(component);
        let (_, _, visible, _) = draw(&mut view, &built, ColorMode::Molecule, 3);
        let visible = visible.unwrap();
        for &start in built.molecule_start.iter().take(built.molecule_count()) {
            assert_eq!(visible[start..start + 3], [false, true, true]);
        }
        // And back to an assembly without: as before.
        assert_eq!(draw(&mut view, &plain, ColorMode::Molecule, 1), before);
    }

    /// When the monomer follows a change of the document's model, the atoms picked to measure
    /// stay on its atoms when only the geometry changed; when its atoms changed, those that
    /// cannot be found again are let go, and the status bar says so.
    #[test]
    fn following_the_model_keeps_the_picks_or_lets_them_go() {
        let component = water();
        let model = crate::three_d::Model3d {
            atoms: component.atoms.clone(),
            bonds: component.bonds.clone(),
            force_field: crate::three_d::ForceField::Uff,
            energy: 0.0,
            energy_unit: String::new(),
            solvation: Default::default(),
            formula: "H2O".into(),
            name: String::new(),
        };
        let mut doc = Document::new(&chembuider_rs::Config::default(), 1);
        doc.three_d = crate::three_d::Job::with_model(model.clone(), &doc.editor.molecule.clone());
        doc.assembly.edit(|d| {
            d.add_model_component(component);
            d.steps.push(Step::new_ring());
        });
        let mut view = AssemblyView::default();
        assert_eq!(follow_model(&mut doc, &mut view), None);
        view.set_measuring(true);
        let built = doc.assembly.built().unwrap();
        // A hydrogen of the first molecule, the other hydrogen of the second.
        for a in [1, 5] {
            click(&mut doc.assembly, &mut view, &built, Hit::Atom(a), false);
        }

        // Moved atoms: the picks stay.
        {
            let (model, edit) = doc.three_d.model_and_edit().unwrap();
            let mut coords: Vec<_> = model.atoms.iter().map(|a| a.pos).collect();
            coords[0][2] = 0.1;
            edit.apply(model, coords, "move");
        }
        let message = follow_model(&mut doc, &mut view).unwrap();
        assert!(!message.contains("let go"), "{message}");
        let built = doc.assembly.built().unwrap();
        assert_eq!(measured_atoms(&doc.assembly, &mut view, &built), [1, 5]);

        // The second hydrogen deleted: its pick goes, and the status bar says so.
        {
            let (model, edit) = doc.three_d.model_and_edit().unwrap();
            let mut next = model.clone();
            next.atoms.pop();
            next.bonds.pop();
            edit.restructure(model, next, &[Some(0), Some(1), None], "delete");
        }
        let message = follow_model(&mut doc, &mut view).unwrap();
        assert!(message.contains("let go"), "{message}");
        let built = doc.assembly.built().unwrap();
        assert_eq!(built.molecule_atoms(0).len(), 2);
        // Without the drawing atoms nothing says where atoms went: every pick of it is let go.
        assert!(measured_atoms(&doc.assembly, &mut view, &built).is_empty());
    }

    #[test]
    fn three_picks_orient_the_monomer() {
        let mut state = AssemblyState::with_design(Design {
            components: vec![water()],
            ..Default::default()
        });
        let mut view = AssemblyView::default();
        view.start_orienting(0);
        pick_orient_atom(&mut state, &mut view, 1);
        pick_orient_atom(&mut state, &mut view, 0);
        // Clicking a picked atom takes it back.
        pick_orient_atom(&mut state, &mut view, 0);
        assert_eq!(view.orient.as_ref().unwrap().atoms, vec![1]);
        pick_orient_atom(&mut state, &mut view, 0);
        pick_orient_atom(&mut state, &mut view, 2);
        assert!(!view.is_orienting());
        assert_eq!(state.design.components[0].orient, Some([1, 0, 2]));
        assert!(state.can_undo());
        assert!(view.report.as_ref().is_some_and(|(_, problem)| !problem));
    }

    fn ring_of_water() -> AssemblyState {
        AssemblyState::with_design(Design {
            components: vec![water()],
            steps: vec![Step::new_ring()],
            ..Default::default()
        })
    }

    /// The keys of the assembly view with every modifier, on an assembly with an edit to undo
    /// and one to redo and a molecule selected.
    #[test]
    fn the_keys_do_as_recorded() {
        use crate::ui::tests::{chords, key_script};
        use chembuider_rs::feel::check;
        let mut traces = Vec::new();
        for (name, modifiers, key) in chords() {
            let mut state = ring_of_water();
            let mut view = AssemblyView::default();
            for _ in 0..2 {
                state.select(Some(0));
                remove_selected(&mut state, &mut view);
            }
            history(&mut state, &mut view, false);
            state.select(Some(1));
            let states = key_script(modifiers, key, |ui| {
                shortcuts(ui, &mut state, &mut view);
                format!(
                    "molecules {} selected {} undo {} redo {} measuring {}",
                    state.built().map_or(0, |b| b.molecule_count()),
                    state.selection().len(),
                    state.can_undo(),
                    state.can_redo(),
                    view.is_measuring()
                )
            });
            traces.push((name, states));
        }
        let file = "tests/data/feel/assembly_keys.txt";
        check(env!("CARGO_MANIFEST_DIR"), file, &traces);
    }

    #[test]
    fn outside_measuring_a_click_selects_the_molecule() {
        let mut state = ring_of_water();
        let built = state.built().unwrap();
        let mut view = AssemblyView::default();
        click(&mut state, &mut view, &built, Hit::Atom(4), false);
        assert_eq!(state.selected(), Some(1));
        click(&mut state, &mut view, &built, Hit::Bond(4), false);
        assert_eq!(state.selected(), Some(2), "a bond's molecule");
        click(&mut state, &mut view, &built, Hit::Nothing, false);
        assert_eq!(state.selected(), None);
    }

    /// Ctrl+click adds the molecule hit to the selection or takes it out; a Ctrl+click on
    /// empty space keeps the selection, a plain one clears it.
    #[test]
    fn ctrl_click_adds_a_molecule_to_the_selection_or_takes_it_out() {
        let mut state = ring_of_water();
        let mut view = AssemblyView::default();
        let built = state.built().unwrap();
        click(&mut state, &mut view, &built, Hit::Atom(4), false);
        assert_eq!(state.selection(), [1]);
        click(&mut state, &mut view, &built, Hit::Atom(7), true);
        click(&mut state, &mut view, &built, Hit::Bond(0), true);
        assert_eq!(state.selection(), [1, 2, 0]);
        click(&mut state, &mut view, &built, Hit::Atom(4), true);
        assert_eq!(state.selection(), [2, 0]);
        click(&mut state, &mut view, &built, Hit::Nothing, true);
        assert_eq!(state.selection(), [2, 0]);
        click(&mut state, &mut view, &built, Hit::Nothing, false);
        assert!(state.selection().is_empty());
    }

    /// The viewer on a GPU: a Ctrl+drag draws a rectangle that adds the molecules inside it
    /// to the selection; a Shift+drag or Alt+drag with no hand-placed molecule selected does
    /// nothing (no pan, no orbit, no change); a plain drag orbits.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn ctrl_drag_selects_and_shift_drag_moves_nothing_without_a_placed_molecule() {
        use crate::ui::viewport3d::tests::headless_render_state;
        use egui::{Modifiers, PointerButton, pos2};
        let Some(render_state) = headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let ctx = egui::Context::default();
        let mut doc = Document::new(&chembuider_rs::Config::default(), 1);
        doc.assembly = ring_of_water();
        let mut view = AssemblyView::default();
        let time = std::cell::Cell::new(0.0);
        let frame = |doc: &mut Document, view: &mut AssemblyView, events: Vec<egui::Event>| {
            time.set(time.get() + 0.05);
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                time: Some(time.get()),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| {
                viewer_area(
                    ui,
                    "test",
                    Some(doc),
                    view,
                    &Display3d::default(),
                    Some(&render_state),
                );
            });
            output.textures_delta.clear();
        };
        let drag = |doc: &mut Document, view: &mut AssemblyView, modifiers: Modifiers| {
            let (from, to) = (pos2(5.0, 40.0), pos2(795.0, 595.0));
            let held = egui::Event::ModifiersChanged(modifiers);
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers,
            };
            frame(
                doc,
                view,
                vec![held.clone(), egui::Event::PointerMoved(from)],
            );
            frame(doc, view, vec![held.clone(), button(from, true)]);
            for step in 1..=6 {
                let at = from + (to - from) * (step as f32 / 6.0);
                frame(doc, view, vec![held.clone(), egui::Event::PointerMoved(at)]);
            }
            frame(doc, view, vec![held, button(to, false)]);
            frame(
                doc,
                view,
                vec![egui::Event::ModifiersChanged(Modifiers::NONE)],
            );
        };
        let camera = |view: &AssemblyView| view.viewport.as_ref().unwrap().camera_state();
        while !view.compile_shaders(Display3d::default().look, &render_state, &ctx) {
            std::thread::yield_now();
        }
        drag(&mut doc, &mut view, Modifiers::NONE);
        frame(&mut doc, &mut view, Vec::new());
        let revision = doc.assembly.revision();

        // Nothing selected, then a molecule the steps made: nothing moves.
        for selected in [None, Some(1)] {
            doc.assembly.select(selected);
            for modifiers in [Modifiers::SHIFT, Modifiers::ALT] {
                let before = camera(&view);
                drag(&mut doc, &mut view, modifiers);
                assert_eq!(camera(&view), before, "{selected:?} {modifiers:?}");
                assert_eq!(doc.assembly.revision(), revision);
            }
        }

        // A rectangle over the whole view takes in every molecule, the selected one first.
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        let before = camera(&view);
        drag(&mut doc, &mut view, ctrl);
        assert_eq!(
            camera(&view),
            before,
            "the rectangle does not turn the view"
        );
        let count = doc.assembly.built().unwrap().molecule_count();
        assert_eq!(doc.assembly.selection().len(), count);
        assert_eq!(doc.assembly.selection()[0], 1);

        let before = camera(&view);
        drag(&mut doc, &mut view, Modifiers::NONE);
        assert_ne!(camera(&view), before, "a plain drag orbits");
    }

    /// A rectangle takes in each molecule with an atom inside it, once.
    #[test]
    fn a_rectangle_selects_the_molecules_with_an_atom_inside_it() {
        let mut state = ring_of_water();
        let built = state.built().unwrap();
        let atoms: Vec<usize> = (0..built.atoms.len()).collect();
        let first = built.molecule_of_atom[atoms[0]];
        let last = built.molecule_of_atom[*atoms.last().unwrap()];
        assert_eq!(molecules_of(&built, [0, 1, 2]), [first]);
        assert_eq!(
            molecules_of(&built, atoms.iter().copied().rev()).first(),
            Some(&last)
        );
        assert_eq!(
            molecules_of(&built, atoms).len(),
            built.molecule_count(),
            "each molecule once"
        );
    }

    #[test]
    fn measuring_picks_atoms_across_molecules_and_selects_none() {
        let mut state = ring_of_water();
        let built = state.built().unwrap();
        let mut view = AssemblyView::default();
        state.select(Some(5));
        view.set_measuring(true);
        assert!(view.is_measuring());
        click(&mut state, &mut view, &built, Hit::Atom(0), false);
        click(&mut state, &mut view, &built, Hit::Atom(3), false);
        assert_eq!(state.selected(), Some(5), "the selection is left alone");
        let picked = measured_atoms(&state, &mut view, &built);
        assert_eq!(picked, vec![0, 3]);
        let value = crate::assembly::measure::measure(&built, &picked).unwrap();
        // Neighbouring oxygens of the 5 Å rosette are a chord, 5 Å, apart.
        assert_eq!(value.to_string(), "5.000 Å");
        // A bond picks its two ends; empty space lets go.
        click(&mut state, &mut view, &built, Hit::Bond(2), false);
        assert_eq!(measured_atoms(&state, &mut view, &built), vec![3, 4]);
        click(&mut state, &mut view, &built, Hit::Nothing, false);
        assert!(measured_atoms(&state, &mut view, &built).is_empty());
        assert_eq!(state.selected(), Some(5));
        // Off again: clicks select as before.
        view.set_measuring(false);
        click(&mut state, &mut view, &built, Hit::Atom(0), false);
        assert_eq!(state.selected(), Some(0));
    }

    #[test]
    fn a_rebuild_keeps_the_measured_atoms_that_remain() {
        let mut state = ring_of_water();
        let mut view = AssemblyView::default();
        view.set_measuring(true);
        let built = state.built().unwrap();
        for a in [3, 15] {
            click(&mut state, &mut view, &built, Hit::Atom(a), false);
        }
        // Deleting the first copy moves both picked atoms down by a molecule.
        state.edit(|d| d.remove_molecule(0));
        let built = state.built().unwrap();
        assert_eq!(measured_atoms(&state, &mut view, &built), vec![0, 12]);
        // Deleting the copy of the second pick lets it go.
        state.edit(|d| d.remove_molecule(4));
        let built = state.built().unwrap();
        assert_eq!(measured_atoms(&state, &mut view, &built), vec![0]);
        // Another document's assembly does not inherit the picks.
        let mut other = ring_of_water();
        let built = other.built().unwrap();
        assert!(measured_atoms(&other, &mut view, &built).is_empty());
        click(&mut other, &mut view, &built, Hit::Atom(1), false);
        assert_eq!(measured_atoms(&other, &mut view, &built), vec![1]);
    }

    /// Opening another assembly over this one lets the picks go: its atoms' ids are its own,
    /// and the same ids would name unrelated atoms. Undo and redo back across the opening do
    /// not bring picks onto the other design either, while edits within one design keep them.
    #[test]
    fn opening_another_assembly_lets_the_picks_go() {
        let mut state = ring_of_water();
        let mut view = AssemblyView::default();
        view.set_measuring(true);
        let built = state.built().unwrap();
        for a in [0, 3] {
            click(&mut state, &mut view, &built, Hit::Atom(a), false);
        }
        // Another file: the same atoms by id, named differently.
        let mut other = ring_of_water().design;
        other.components[0].name = "other".into();
        state.replace(other);
        let built = state.built().unwrap();
        assert!(measured_atoms(&state, &mut view, &built).is_empty());
        // Picked in the opened design, the atoms do not carry back onto the one undone to,
        // nor forward again on redo.
        click(&mut state, &mut view, &built, Hit::Atom(0), false);
        click(&mut state, &mut view, &built, Hit::Atom(3), false);
        assert!(state.undo());
        let built = state.built().unwrap();
        assert!(measured_atoms(&state, &mut view, &built).is_empty());
        click(&mut state, &mut view, &built, Hit::Atom(0), false);
        click(&mut state, &mut view, &built, Hit::Atom(3), false);
        assert!(state.redo());
        let built = state.built().unwrap();
        assert!(measured_atoms(&state, &mut view, &built).is_empty());
        // An ordinary edit, and its undo, keep them.
        click(&mut state, &mut view, &built, Hit::Atom(3), false);
        click(&mut state, &mut view, &built, Hit::Atom(15), false);
        state.edit(|d| d.remove_molecule(0));
        let built = state.built().unwrap();
        assert_eq!(measured_atoms(&state, &mut view, &built), vec![0, 12]);
        assert!(state.undo());
        let built = state.built().unwrap();
        assert_eq!(measured_atoms(&state, &mut view, &built), vec![3, 15]);
    }

    #[test]
    fn measuring_and_orienting_exclude_each_other() {
        let mut state = ring_of_water();
        let built = state.built().unwrap();
        let mut view = AssemblyView::default();
        view.set_measuring(true);
        click(&mut state, &mut view, &built, Hit::Atom(0), false);
        view.start_orienting(0);
        assert!(view.is_orienting());
        assert!(!view.is_measuring(), "orienting ends the measurement");
        view.set_measuring(true);
        assert!(!view.is_measuring(), "no measuring while orienting");
        // Orienting picks as before.
        pick_orient_atom(&mut state, &mut view, 1);
        assert_eq!(view.orient.as_ref().unwrap().atoms, vec![1]);
    }

    /// The renderer reports a click on a periodic image as the atom it repeats, so measuring
    /// shows the crystal without its images: every atom that can be clicked is where it is
    /// measured. They come back when measuring stops.
    #[test]
    fn measuring_hides_the_periodic_images() {
        let mut state = AssemblyState::with_design(Design {
            components: vec![water()],
            steps: vec![Step::new_lattice()],
            ..Default::default()
        });
        let built = state.built().unwrap();
        let cell = built.cell.expect("a crystal").vectors();
        let mut view = AssemblyView::default();
        view.crystal.images = [3, 1, 2];
        assert_eq!(
            shown_images(view.is_measuring(), &view.crystal, &built),
            Some((cell, [3, 1, 2]))
        );
        assert!(!hides_images(&view, &built));
        view.set_measuring(true);
        assert_eq!(
            shown_images(view.is_measuring(), &view.crystal, &built),
            Some((cell, [1, 1, 1]))
        );
        assert!(hides_images(&view, &built), "the bar says so");
        // Without images to hide there is nothing to say.
        view.crystal.images = [1, 1, 1];
        assert!(!hides_images(&view, &built));
        view.crystal.images = [3, 1, 2];
        view.set_measuring(false);
        assert_eq!(
            shown_images(view.is_measuring(), &view.crystal, &built),
            Some((cell, [3, 1, 2]))
        );
        // No crystal, no images either way.
        let plain = ring_of_water().built().unwrap();
        view.set_measuring(true);
        assert_eq!(
            shown_images(view.is_measuring(), &view.crystal, &plain),
            None
        );
        assert!(!hides_images(&view, &plain));
    }

    /// Removing a monomer from the panel keeps the picks on the other monomers' molecules and
    /// drops those on its own.
    #[test]
    fn removing_a_monomer_drops_only_its_picks() {
        let mut doc = Document::new(&chembuider_rs::Config::default(), 1);
        let mut dot = water();
        dot.name = "dot".into();
        dot.atoms.truncate(1);
        dot.bonds.clear();
        doc.assembly = AssemblyState::with_design(Design {
            components: vec![water(), dot.clone(), dot],
            manual: vec![
                Instance {
                    component: 1,
                    transform: crate::geometry::math::Rigid::translation([10.0, 0.0, 0.0]),
                },
                Instance {
                    component: 2,
                    transform: crate::geometry::math::Rigid::translation([20.0, 0.0, 0.0]),
                },
            ],
            ..Default::default()
        });
        let mut view = AssemblyView::default();
        view.set_measuring(true);
        let built = doc.assembly.built().unwrap();
        for a in [0, 3, 4] {
            click(&mut doc.assembly, &mut view, &built, Hit::Atom(a), false);
        }
        apply(Change::RemoveComponent(1), &mut doc, "", &mut view);
        let built = doc.assembly.built().unwrap();
        let picked = measured_atoms(&doc.assembly, &mut view, &built);
        let places: Vec<_> = picked.iter().map(|&a| built.atoms[a].pos).collect();
        assert_eq!(places, vec![[0.0; 3], [20.0, 0.0, 0.0]]);
    }

    /// Delete removes the selected molecules as one undo step, each as the 削除 button does: a
    /// hand-placed one is deleted, a step's is taken out of the steps (and can be put back).
    /// Nothing while measuring; nothing without a selection.
    #[test]
    fn delete_removes_the_selected_molecules_as_one_step() {
        let mut state = ring_of_water();
        let mut view = AssemblyView::default();
        state.edit(|d| {
            for x in [20.0, 30.0] {
                d.manual.push(Instance {
                    component: 0,
                    transform: crate::geometry::math::Rigid::translation([x, 0.0, 0.0]),
                });
            }
        });
        let count = state.built().unwrap().molecule_count();
        let steps = state.design.step_molecule_count();
        assert_eq!(count, steps + 2);

        remove_selected(&mut state, &mut view);
        assert_eq!(
            state.built().unwrap().molecule_count(),
            count,
            "nothing selected"
        );

        // A step's molecule and the first hand-placed one.
        state.select(Some(1));
        state.add_to_selection([steps]);
        view.set_measuring(true);
        remove_selected(&mut state, &mut view);
        assert_eq!(
            state.built().unwrap().molecule_count(),
            count,
            "not while measuring"
        );
        view.set_measuring(false);
        remove_selected(&mut state, &mut view);
        assert_eq!(state.built().unwrap().molecule_count(), count - 2);
        assert_eq!(state.design.manual.len(), 1);
        assert_eq!(state.design.excluded, [1]);
        assert!(state.selection().is_empty());
        assert!(view.report.as_ref().is_some_and(|(_, problem)| !problem));

        assert!(state.undo());
        assert_eq!(state.built().unwrap().molecule_count(), count, "one step");

        // One alone says which.
        state.select(Some(steps + 1));
        remove_selected(&mut state, &mut view);
        assert_eq!(state.design.manual.len(), 1);
        let said = t!("assembly.place.report.removed", molecule = steps + 2);
        assert_eq!(view.report, Some((said, false)));
    }

    #[test]
    fn escape_stops_orienting_then_measuring_then_clears_the_selection() {
        let mut state = ring_of_water();
        let built = state.built().unwrap();
        let mut view = AssemblyView::default();
        state.select(Some(2));
        view.start_orienting(0);
        escape(&mut state, &mut view);
        assert!(!view.is_orienting());
        assert_eq!(state.selected(), Some(2));
        view.set_measuring(true);
        click(&mut state, &mut view, &built, Hit::Atom(0), false);
        escape(&mut state, &mut view);
        assert!(!view.is_measuring());
        assert_eq!(state.selected(), Some(2));
        view.set_measuring(true);
        assert!(
            measured_atoms(&state, &mut view, &built).is_empty(),
            "Esc let the picks go"
        );
        view.set_measuring(false);
        escape(&mut state, &mut view);
        assert_eq!(state.selected(), None);
    }

    /// The measurement in the panel and the bar over the viewer draw headless.
    #[test]
    fn the_measurement_draws_headless() {
        let ctx = egui::Context::default();
        let mut doc = Document::new(&chembuider_rs::Config::default(), 1);
        doc.assembly = ring_of_water();
        let built = doc.assembly.built().unwrap();
        let mut view = AssemblyView::default();
        view.set_measuring(true);
        let mut commands = Vec::new();
        for atoms in [0, 3, 6, 9] {
            click(
                &mut doc.assembly,
                &mut view,
                &built,
                Hit::Atom(atoms),
                false,
            );
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                panel(
                    ui,
                    Some(&mut doc),
                    &mut view,
                    &mut Display3d::default(),
                    &mut crate::ui::scan::ScanPanel::default(),
                    &mut commands,
                );
                viewer_area(
                    ui,
                    "test",
                    Some(&mut doc),
                    &mut view,
                    &Display3d::default(),
                    None,
                );
            });
            output.textures_delta.clear();
        }
        assert!(view.is_measuring());
        assert!(commands.is_empty());
    }

    /// One headless frame of the panel and the viewer area, with and without a monomer.
    #[test]
    fn the_panel_and_viewer_draw_headless() {
        let ctx = egui::Context::default();
        let mut doc = Document::new(&chembuider_rs::Config::default(), 1);
        let mut view = AssemblyView::default();
        let mut commands = Vec::new();
        for round in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                panel(
                    ui,
                    Some(&mut doc),
                    &mut view,
                    &mut Display3d::default(),
                    &mut crate::ui::scan::ScanPanel::default(),
                    &mut commands,
                );
                viewer_area(
                    ui,
                    "test",
                    Some(&mut doc),
                    &mut view,
                    &Display3d::default(),
                    None,
                );
            });
            output.textures_delta.clear();
            if round == 0 {
                doc.assembly.edit(|d| {
                    d.components.push(water());
                    d.steps.push(Step::new_stack());
                });
            }
        }
        assert!(commands.is_empty());
    }

    /// The crystal editor and the crystal's display options draw, a bad cell included, and
    /// the operations text follows the step when it changes from outside (undo).
    #[test]
    fn the_crystal_editor_draws_headless_and_follows_undo() {
        let ctx = egui::Context::default();
        let mut doc = Document::new(&chembuider_rs::Config::default(), 1);
        doc.assembly.edit(|d| {
            d.components.push(water());
            d.steps.push(Step::new_lattice());
        });
        let mut view = AssemblyView::default();
        let mut commands = Vec::new();
        let mut frame = |doc: &mut Document, view: &mut AssemblyView| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                panel(
                    ui,
                    Some(doc),
                    view,
                    &mut Display3d::default(),
                    &mut crate::ui::scan::ScanPanel::default(),
                    &mut commands,
                );
                viewer_area(ui, "test", Some(doc), view, &Display3d::default(), None);
            });
            output.textures_delta.clear();
        };
        frame(&mut doc, &mut view);
        let p21c = symop::PRESETS.iter().find(|p| p.name == "P2₁/c").unwrap();
        doc.assembly.edit(|d| {
            if let Step::Lattice(l) = &mut d.steps[0] {
                l.symops = p21c.symops();
                // Each angle in its field's range, but α ≥ β + γ: no such cell.
                l.cell.alpha = 150.0;
                l.cell.beta = 40.0;
                l.cell.gamma = 100.0;
            }
        });
        frame(&mut doc, &mut view);
        assert!(doc.assembly.built().is_err(), "an impossible cell");
        doc.assembly.undo();
        frame(&mut doc, &mut view);
        assert!(doc.assembly.built().unwrap().crystal.is_some());
        assert!(commands.is_empty());

        // Text that does not parse is kept while the step is unchanged; a step changed from
        // outside replaces it.
        let p1 = symop::PRESETS[0].symops();
        let typing = OpsText {
            text: "x,y,z\n-x,".to_owned(),
            synced: p1.clone(),
        };
        assert_eq!(ops_buffer(Some(typing.clone()), &p1).text, typing.text);
        let undone = ops_buffer(Some(typing), &p21c.symops());
        assert_eq!(undone.text, symop::format_list(&p21c.symops()));
        assert_eq!(ops_buffer(None, &p1).text, "x,y,z");
    }

    fn array(n: u32, z: f64) -> Step {
        Step::Array(Array {
            enabled: true,
            n,
            offset: [0.0, 0.0, z],
            euler_deg: [0.0; 3],
        })
    }

    fn doc_with(steps: Vec<Step>) -> Document {
        let mut doc = Document::new(&chembuider_rs::Config::default(), 1);
        doc.assembly.edit(|d| {
            d.components.push(water());
            d.steps = steps;
        });
        doc
    }

    #[test]
    fn the_pipeline_shows_each_steps_count_and_summary() {
        let _lang = crate::i18n::ScopedLanguage::new(crate::i18n::Lang::Ja);
        let steps = vec![array(7, 3.2), Step::new_ring()];
        let doc = doc_with(steps.clone());
        let counts = doc.assembly.design.running_counts();
        assert_eq!(counts, vec![7, 42]);
        assert_eq!(
            pipeline::count_text(&steps[0], 1, counts[0]),
            "× 7 → 7 分子"
        );
        assert_eq!(
            pipeline::count_text(&steps[1], counts[0], counts[1]),
            "× 6 → 42 分子"
        );
        assert_eq!(pipeline::summary(&steps[0]), "7個 · z 3.20Å");
        assert_eq!(pipeline::summary(&steps[1]), "6個 · r 5.00Å");
        assert_eq!(pipeline::summary(&Step::new_lattice()), "P1 · 1×1×1");
        let mut off = steps[1].clone();
        *off.enabled_mut() = false;
        assert_eq!(pipeline::count_text(&off, 7, 7), "飛ばす → 7 分子");

        // A move copies nothing: no factor, and the count stays.
        let mut transform = Step::new_transform();
        assert_eq!(pipeline::summary(&transform), "移動なし");
        assert_eq!(pipeline::count_text(&transform, 7, 7), "→ 7 分子");
        if let Step::Transform(t) = &mut transform {
            t.offset = [0.0, 0.0, 2.5];
            t.euler_deg = [0.0, 90.0, 0.0];
        }
        assert_eq!(pipeline::summary(&transform), "z 2.50Å · 重心まわりに回転");
        let doc = doc_with(vec![array(7, 3.2), transform, Step::new_ring()]);
        assert_eq!(doc.assembly.design.running_counts(), vec![7, 7, 42]);
        assert_eq!(formula(&water()), "H2O");

        // An arc moves the molecules and copies nothing either.
        let mut bend = Step::new_bend();
        assert_eq!(pipeline::summary(&bend), "r 20.00Å · φ 0°");
        assert_eq!(pipeline::count_text(&bend, 7, 7), "→ 7 分子");
        if let Step::Bend(b) = &mut bend {
            b.direction_deg = 90.0;
            b.orient = BendOrient::Keep;
        }
        assert_eq!(pipeline::summary(&bend), "r 20.00Å · φ 90° · 向き維持");
        let doc = doc_with(vec![array(7, 3.2), bend]);
        assert_eq!(doc.assembly.design.running_counts(), vec![7, 7]);
        assert_eq!(bend_curvature_text(20.0), "2.86°/Å · 一周 125.7 Å");
        assert_eq!(bend_curvature_text(0.0), "—（まっすぐ）");
    }

    #[test]
    fn a_dropped_card_moves_its_step_as_one_undo_step() {
        let _lang = crate::i18n::ScopedLanguage::new(crate::i18n::Lang::Ja);
        // Dropping in the gap a card is next to does not move it.
        assert_eq!(pipeline::drop_target(1, 1), None);
        assert_eq!(pipeline::drop_target(1, 2), None);
        assert_eq!(pipeline::drop_target(0, 3), Some(2));
        assert_eq!(pipeline::drop_target(2, 0), Some(0));
        let cards: Vec<egui::Rect> = (0..3)
            .map(|k| egui::Rect::from_min_size(egui::pos2(0.0, 50.0 * k as f32), vec2(100.0, 40.0)))
            .collect();
        assert_eq!(pipeline::gap_at(&cards, 5.0), 0);
        assert_eq!(pipeline::gap_at(&cards, 30.0), 1);
        assert_eq!(pipeline::gap_at(&cards, 500.0), 3);

        let mut doc = doc_with(vec![array(2, 3.0), Step::new_ring(), Step::new_stack()]);
        let mut view = AssemblyView {
            expanded: Some(0),
            ..Default::default()
        };
        let before = doc.assembly.design.steps.clone();
        apply(Change::MoveStep(0, 2), &mut doc, "m", &mut view);
        let labels: Vec<_> = doc.assembly.design.steps.iter().map(Step::label).collect();
        assert_eq!(labels, ["環状", "積層・らせん", "配列"]);
        assert_eq!(view.expanded, Some(2), "the open card moves with its step");
        assert!(doc.assembly.undo());
        assert_eq!(doc.assembly.design.steps, before, "one undo step");
        assert_eq!(pipeline::index_after_move(1, 0, 2), 0);
        assert_eq!(pipeline::index_after_move(1, 2, 0), 2);
        assert_eq!(pipeline::index_after_move(0, 2, 1), 0);
    }

    #[test]
    fn duplicate_delete_and_toggle_are_undoable() {
        let mut doc = doc_with(vec![array(2, 3.0), Step::new_ring()]);
        let mut view = AssemblyView::default();
        let start = doc.assembly.design.steps.clone();

        apply(Change::DuplicateStep(0), &mut doc, "m", &mut view);
        assert_eq!(doc.assembly.design.steps.len(), 3);
        assert_eq!(doc.assembly.design.steps[1], start[0]);
        assert_eq!(view.expanded, Some(1));
        assert_eq!(doc.assembly.design.running_counts(), vec![2, 4, 24]);

        apply(Change::ToggleStep(1), &mut doc, "m", &mut view);
        assert!(!doc.assembly.design.steps[1].enabled());
        assert_eq!(doc.assembly.design.running_counts(), vec![2, 2, 12]);

        apply(Change::RemoveStep(1), &mut doc, "m", &mut view);
        assert_eq!(doc.assembly.design.steps, start);
        assert_eq!(view.expanded, None, "the open card was deleted");

        // Undo walks back through delete, toggle and duplicate one at a time.
        assert!(doc.assembly.undo());
        assert!(!doc.assembly.design.steps[1].enabled());
        assert!(doc.assembly.undo());
        assert!(doc.assembly.design.steps[1].enabled());
        assert_eq!(doc.assembly.design.steps.len(), 3);
        assert!(doc.assembly.undo());
        assert_eq!(doc.assembly.design.steps, start);
    }

    /// Both tabs, with every card open in turn (the crystal's included), draw headless.
    #[test]
    fn both_tabs_draw_headless_with_each_card_open() {
        let ctx = egui::Context::default();
        let mut doc = doc_with(vec![
            array(7, 3.2),
            Step::new_ring(),
            Step::new_stack(),
            Step::new_lattice(),
            Step::new_transform(),
        ]);
        doc.assembly.edit(|d| d.components.push(water()));
        let mut view = AssemblyView::default();
        let mut commands = Vec::new();
        for (tab, expanded) in [
            (PanelTab::Build, None),
            (PanelTab::Build, Some(0)),
            (PanelTab::Build, Some(1)),
            (PanelTab::Build, Some(2)),
            (PanelTab::Build, Some(3)),
            (PanelTab::Build, Some(4)),
            (PanelTab::Display, None),
        ] {
            view.tab = tab;
            view.expanded = expanded;
            view.renaming = Some((1, true));
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                panel(
                    ui,
                    Some(&mut doc),
                    &mut view,
                    &mut Display3d::default(),
                    &mut crate::ui::scan::ScanPanel::default(),
                    &mut commands,
                );
            });
            output.textures_delta.clear();
            assert_eq!(view.expanded, expanded);
        }
        assert!(commands.is_empty());
    }
}
