//! Comparing structures side by side: the 3D view's central area split into a grid of panes,
//! each showing one structure of a list (dimers of the dimer search, conformers of the
//! conformational search) read-only under its label, the cameras turning together unless
//! unlinked.
//!
//! A search panel asks for a comparison by building a [`CompareSet`] (which structures, under
//! which labels) and leaving it in its `compare` field; the 3D panel hands it to the view's
//! [`CompareView`] ([`super::view3d::edit_panel`]), which [`super::view3d::viewer_area`] then
//! draws instead of the model until it is closed. The structures of one search are superposed
//! on the model already (the searches do it), so they are shown in the frame they come in.
//!
//! Each pane is a [`Viewport3d`] of its own: its own offscreen target and egui texture, drawn
//! each frame. The panes share the area one view had, so they draw as many pixels together as
//! it did.

use std::collections::BTreeSet;

use eframe::egui_wgpu::RenderState;
use egui::{Color32, Rect, RichText, Stroke, UiBuilder, vec2};

use super::viewport3d::{CameraState, Display3d, Viewport3d};
use crate::document::Document;
use crate::theme::OnGround;
use crate::three_d::{ENERGY_UNIT, Model3d};

/// The most panes shown at once (4 × 3): more are left out, the first ones kept.
pub const MAX_PANES: usize = 12;

/// How many of a list a Compare button with nothing ticked compares: the lowest ones.
pub const DEFAULT_COUNT: usize = 4;

/// The space between panes, in points.
const GAP: f32 = 4.0;

/// The height of the strip over each pane with its label, in points.
const LABEL_HEIGHT: f32 = 22.0;

/// The height of the bar over the panes, in points.
const BAR_HEIGHT: f32 = 32.0;

/// Where the structures compared come from: which search of the document, by its run's id. The
/// comparison is shown only while that run is the document's (another document, or a new
/// search, hides it), and an item's [`CompareItem::rank`] indexes its list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The dimer search with this [`crate::dimer::Run::id`].
    Dimers(u64),
    /// The conformational search with this [`crate::conformer::Run::id`].
    Conformers(u64),
}

impl Origin {
    /// Whether the run is `doc`'s.
    fn is_of(self, doc: &Document) -> bool {
        match self {
            Origin::Dimers(id) => doc.dimers.as_ref().is_some_and(|r| r.id() == id),
            Origin::Conformers(id) => doc.conformers.as_ref().is_some_and(|r| r.id() == id),
        }
    }

    /// Whether a structure of the run can be put into `doc`'s 3D model now (it is still the
    /// structure searched).
    pub fn fits(self, doc: &Document) -> bool {
        let Some(model) = doc.three_d.model() else {
            return false;
        };
        match self {
            Origin::Dimers(_) => doc.dimers.as_ref().is_some_and(|r| r.fits(model)),
            Origin::Conformers(_) => doc.conformers.as_ref().is_some_and(|r| r.fits(model)),
        }
    }
}

/// One structure compared.
#[derive(Debug, Clone)]
pub struct CompareItem {
    /// Shown over its pane, e.g. `#3 · ΔE bind −12.30 kcal/mol` (a caller may add to it, such
    /// as the structure's cluster).
    pub label: String,
    /// Its index in its search's list.
    pub rank: usize,
    pub model: Model3d,
}

/// The structures to compare, in the order shown (left to right, then down).
#[derive(Debug, Clone)]
pub struct CompareSet {
    pub origin: Origin,
    pub items: Vec<CompareItem>,
    /// How many were asked for: more than [`MAX_PANES`] are left out.
    pub asked: usize,
}

impl CompareSet {
    /// The structures `items` of `origin`, the first [`MAX_PANES`] of them. `None` when there
    /// are none.
    pub fn new(origin: Origin, mut items: Vec<CompareItem>) -> Option<Self> {
        if items.is_empty() {
            return None;
        }
        let asked = items.len();
        items.truncate(MAX_PANES);
        Some(Self {
            origin,
            items,
            asked,
        })
    }

    /// The dimers of `run` at `ranks` (indices into [`crate::dimer::Run::dimers`], in the
    /// order given; those out of range and repeats left out), each labelled with its number and
    /// binding energy. `None` when none is left.
    pub fn of_dimers(run: &crate::dimer::Run, ranks: &[usize]) -> Option<Self> {
        let items = unique(ranks)
            .filter_map(|rank| {
                let found = run.dimers.get(rank)?;
                let binding = run.binding(found);
                let energy = if binding.is_finite() {
                    format!("{binding:.2}")
                } else {
                    "…".to_owned()
                };
                Some(CompareItem {
                    label: t!(
                        "compare.label.dimer",
                        rank = rank + 1,
                        energy = energy,
                        unit = ENERGY_UNIT
                    ),
                    rank,
                    model: run.model_of(found),
                })
            })
            .collect();
        Self::new(Origin::Dimers(run.id()), items)
    }

    /// The conformers of `run` at `ranks` (as [`CompareSet::of_dimers`] takes them), each as
    /// `model` (the structure searched) with its coordinates, labelled with its number and its
    /// energy above the lowest. `None` when none is left or `model` is not the structure
    /// searched.
    pub fn of_conformers(
        run: &crate::conformer::Run,
        model: &Model3d,
        ranks: &[usize],
    ) -> Option<Self> {
        if !run.fits(model) {
            return None;
        }
        let lowest = run.lowest().unwrap_or(0.0);
        let items = unique(ranks)
            .filter_map(|rank| {
                let found = run.conformers.get(rank)?;
                let mut shown = model.clone();
                for (atom, &pos) in shown.atoms.iter_mut().zip(&found.coords) {
                    atom.pos = pos;
                }
                shown.energy = found.energy;
                Some(CompareItem {
                    label: t!(
                        "compare.label.conformer",
                        rank = rank + 1,
                        energy = format!("{:.2}", found.energy - lowest),
                        unit = ENERGY_UNIT
                    ),
                    rank,
                    model: shown,
                })
            })
            .collect();
        Self::new(Origin::Conformers(run.id()), items)
    }

    /// Whether it is of `doc`'s search (see [`Origin`]).
    pub fn is_of(&self, doc: &Document) -> bool {
        self.origin.is_of(doc)
    }
}

/// `ranks` in order, each once.
fn unique(ranks: &[usize]) -> impl Iterator<Item = usize> + '_ {
    let mut seen = BTreeSet::new();
    ranks.iter().copied().filter(move |r| seen.insert(*r))
}

/// The columns and rows `n` panes are laid out in over `size`: the layout whose panes are
/// largest on their shorter side (a molecule is framed to fit that side), then the one with
/// fewer cells left empty.
pub fn grid(n: usize, size: egui::Vec2) -> (usize, usize) {
    let n = n.max(1);
    let mut best = (n, 1);
    let mut best_side = f32::NEG_INFINITY;
    let mut best_empty = usize::MAX;
    for cols in 1..=n {
        let rows = n.div_ceil(cols);
        let side = (size.x / cols as f32).min(size.y / rows as f32);
        let empty = cols * rows - n;
        let larger = side > best_side + 0.5;
        let as_large = (side - best_side).abs() <= 0.5;
        if larger || as_large && empty < best_empty {
            (best, best_side, best_empty) = ((cols, rows), side.max(best_side), empty);
        }
    }
    best
}

/// The rectangles of `n` panes over `area`, row by row, `gap` apart (see [`grid`]).
pub fn pane_rects(n: usize, area: Rect, gap: f32) -> Vec<Rect> {
    let (cols, rows) = grid(n, area.size());
    let width = ((area.width() - gap * (cols - 1) as f32) / cols as f32).max(1.0);
    let height = ((area.height() - gap * (rows - 1) as f32) / rows as f32).max(1.0);
    (0..n)
        .map(|i| {
            let (col, row) = (i % cols, i / cols);
            let min = area.min + vec2(col as f32 * (width + gap), row as f32 * (height + gap));
            Rect::from_min_size(min, vec2(width, height))
        })
        .collect()
}

/// What the user asked of the comparison this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Leave it.
    Close,
    /// Put the structure of this rank (of [`CompareSet::origin`]) into the model, and leave.
    Use(usize),
}

/// The comparison shown in the 3D view's central area, and its panes' viewers. Not saved.
pub struct CompareView {
    set: Option<CompareSet>,
    panes: Vec<Viewport3d>,
    /// Viewers no longer shown, whose textures go where the GPU is at hand.
    retired: Vec<Viewport3d>,
    /// The panes' cameras move together.
    pub linked: bool,
    /// The linked panes' camera, `None` until the first pane decides it.
    camera: Option<CameraState>,
    /// Frame the structures anew on the next draw.
    frame: bool,
}

impl Default for CompareView {
    fn default() -> Self {
        Self {
            set: None,
            panes: Vec::new(),
            retired: Vec::new(),
            linked: true,
            camera: None,
            frame: false,
        }
    }
}

impl CompareView {
    /// Compare `set`, instead of what was compared, framed anew.
    pub fn open(&mut self, set: CompareSet) {
        let extra = self.panes.len().saturating_sub(set.items.len());
        let gone = self.panes.split_off(self.panes.len() - extra);
        self.retired.extend(gone);
        self.set = Some(set);
        self.camera = None;
        self.frame = true;
    }

    /// Leave the comparison.
    pub fn close(&mut self) {
        self.set = None;
        self.camera = None;
        self.retired.append(&mut self.panes);
    }

    /// What is compared, while it is open.
    pub fn set(&self) -> Option<&CompareSet> {
        self.set.as_ref()
    }

    /// Whether a comparison of `doc`'s search is open.
    pub fn is_open_for(&self, doc: &Document) -> bool {
        self.set.as_ref().is_some_and(|s| s.is_of(doc))
    }

    /// The cameras of the panes, as last shown (tests).
    #[cfg(test)]
    pub(crate) fn cameras(&self) -> Vec<CameraState> {
        self.panes.iter().map(Viewport3d::camera_state).collect()
    }

    /// Let the textures of the viewers no longer shown go.
    pub fn free_retired(&mut self, render_state: &RenderState) {
        for mut pane in self.retired.drain(..) {
            pane.free(render_state);
        }
    }

    /// Free every viewer's texture (at exit).
    pub fn free(&mut self, render_state: &RenderState) {
        self.free_retired(render_state);
        for pane in &mut self.panes {
            pane.free(render_state);
        }
    }

    /// Draw the comparison into the space left in `ui`: a bar (what is compared, Link cameras,
    /// Fit, Close) over the grid of panes, each with its label and Use. `can_use` says whether
    /// a structure can be put into the model now. `None` while it is not open.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        render_state: &RenderState,
        display: &Display3d,
        (ground, ink): (Color32, OnGround),
        can_use: bool,
    ) -> Option<Action> {
        self.free_retired(render_state);
        let set = self.set.as_ref()?;
        let n = set.items.len();
        while self.panes.len() < n {
            self.panes.push(Viewport3d::new());
        }
        let mut action = None;
        if ui.ctx().memory(|m| m.focused().is_none())
            && ui.input(|i| i.key_pressed(egui::Key::Escape))
        {
            action = Some(Action::Close);
        }

        let full = ui.max_rect();
        let bar = Rect::from_min_size(full.min, vec2(full.width(), BAR_HEIGHT));
        let was_linked = self.linked;
        let mut fit = false;
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(bar.shrink2(vec2(8.0, 4.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.label(RichText::new(t!("compare.view.heading")).strong());
                if set.asked > n {
                    ui.label(
                        RichText::new(t!("compare.view.truncated", shown = n, count = set.asked))
                            .color(ink.muted),
                    );
                }
                ui.toggle_value(&mut self.linked, t!("compare.view.link"))
                    .on_hover_text(t!("compare.view.link_tip"));
                fit = ui
                    .button(t!("compare.view.fit"))
                    .on_hover_text(t!("compare.view.fit_tip"))
                    .clicked();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(t!("compare.view.close"))
                        .on_hover_text(t!("compare.view.close_tip"))
                        .clicked()
                    {
                        action = Some(Action::Close);
                    }
                });
            },
        );
        if fit || self.linked != was_linked {
            // Linked again, the first pane's camera becomes every pane's.
            self.camera = None;
        }
        if fit {
            self.frame = true;
        }

        let area = Rect::from_min_max(egui::pos2(full.min.x, bar.max.y), full.max).shrink(GAP);
        let rects = pane_rects(n, area, GAP);
        let frame = std::mem::take(&mut self.frame);
        let mut shared = if self.linked { self.camera } else { None };
        let mut lagging = false;
        let border = Stroke::new(1.0, ink.muted.gamma_multiply(0.6));
        for (i, ((item, rect), pane)) in
            set.items.iter().zip(rects).zip(&mut self.panes).enumerate()
        {
            pane.set_display(display, ground);
            pane.sync(Some(&item.model));
            // A pane framed anew lands on the shared camera when there is one.
            pane.prefer_camera(if self.linked { shared } else { None });
            if frame {
                pane.frame_on_next_show();
            }
            if self.linked
                && let Some(camera) = &shared
            {
                pane.set_camera_state(camera);
            }
            let before = pane.camera_state();

            let label = Rect::from_min_size(rect.min, vec2(rect.width(), LABEL_HEIGHT));
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt(("compare_label", i))
                    .max_rect(label.shrink2(vec2(6.0, 1.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(can_use, egui::Button::new(t!("compare.view.use")).small())
                            .on_hover_text(t!("compare.view.use_tip"))
                            .clicked()
                        {
                            action = Some(Action::Use(item.rank));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&item.label).size(12.0).color(ink.text),
                                )
                                .truncate(),
                            );
                        });
                    });
                },
            );
            let image = Rect::from_min_max(rect.min + vec2(0.0, LABEL_HEIGHT), rect.max);
            let shown = ui
                .scope_builder(
                    UiBuilder::new()
                        .id_salt(("compare_pane", i))
                        .max_rect(image),
                    |ui| pane.show(ui, render_state, false),
                )
                .inner;
            if let Err(e) = shown {
                ui.painter().text(
                    image.center(),
                    egui::Align2::CENTER_CENTER,
                    e,
                    egui::FontId::proportional(12.0),
                    ink.warn,
                );
            }
            ui.painter()
                .rect_stroke(rect, 2.0, border, egui::StrokeKind::Inside);

            let after = pane.camera_state();
            if self.linked && (shared.is_none() || after != before) {
                // This pane was turned (or decides the camera first): the others follow, those
                // drawn already on the next frame.
                lagging |= i > 0 && shared.is_some();
                shared = Some(after);
            }
        }
        if self.linked {
            self.camera = shared;
        }
        if lagging {
            ui.ctx().request_repaint();
        }
        action
    }
}

/// The checkbox ticking the structure of `rank` for comparing, in a search's list.
pub fn check_box(ui: &mut egui::Ui, checked: &mut BTreeSet<usize>, rank: usize) {
    let mut on = checked.contains(&rank);
    if ui
        .checkbox(&mut on, "")
        .on_hover_text(t!("compare.list.check_tip"))
        .changed()
    {
        if on {
            checked.insert(rank);
        } else {
            checked.remove(&rank);
        }
    }
}

/// The ranks a search's Compare button compares: those `checked` (of the `found` listed), else
/// the lowest [`DEFAULT_COUNT`].
pub fn ranks_to_compare(checked: &BTreeSet<usize>, found: usize) -> Vec<usize> {
    let ticked: Vec<usize> = checked.iter().copied().filter(|&r| r < found).collect();
    if ticked.is_empty() {
        (0..found.min(DEFAULT_COUNT)).collect()
    } else {
        ticked
    }
}

/// A search's Compare button, for a list of `found` structures with those `checked`: the ranks
/// to compare when it is clicked (see [`ranks_to_compare`]).
pub fn list_button(
    ui: &mut egui::Ui,
    checked: &BTreeSet<usize>,
    found: usize,
    enabled: bool,
) -> Option<Vec<usize>> {
    let ranks = ranks_to_compare(checked, found);
    let tip = if checked.iter().any(|&r| r < found) {
        t!("compare.list.checked_tip").to_owned()
    } else {
        t!("compare.list.top_tip", count = ranks.len())
    };
    ui.add_enabled(
        enabled && !ranks.is_empty(),
        egui::Button::new(t!("compare.list.button", count = ranks.len())),
    )
    .on_hover_text(tip)
    .clicked()
    .then_some(ranks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three_d::ForceField;

    #[test]
    fn panes_are_laid_out_as_large_as_they_fit() {
        let wide = vec2(1600.0, 900.0);
        let square = vec2(900.0, 900.0);
        let tall = vec2(500.0, 1000.0);
        assert_eq!(grid(1, wide), (1, 1));
        assert_eq!(grid(2, wide), (2, 1));
        assert_eq!(grid(2, tall), (1, 2));
        assert_eq!(grid(3, wide), (3, 1));
        assert_eq!(grid(4, wide), (2, 2));
        assert_eq!(grid(4, square), (2, 2));
        assert_eq!(grid(6, wide), (3, 2));
        assert_eq!(grid(9, square), (3, 3));
        assert_eq!(grid(12, wide), (4, 3));
        // Nothing to show still gives a cell.
        assert_eq!(grid(0, wide), (1, 1));
    }

    #[test]
    fn pane_rects_fill_the_area_row_by_row_without_overlapping() {
        let area = Rect::from_min_size(egui::pos2(10.0, 20.0), vec2(1000.0, 600.0));
        for n in 1..=MAX_PANES {
            let rects = pane_rects(n, area, GAP);
            assert_eq!(rects.len(), n);
            for (i, a) in rects.iter().enumerate() {
                assert!(area.expand(0.01).contains_rect(*a), "{n}: {a:?}");
                for b in &rects[i + 1..] {
                    assert!(
                        !a.shrink(0.01).intersects(b.shrink(0.01)),
                        "{n}: {a:?} {b:?}"
                    );
                }
            }
            // Row by row: the second pane is to the right of the first unless one column.
            if n > 1 && grid(n, area.size()).0 > 1 {
                assert!(rects[1].min.x > rects[0].min.x);
                assert_eq!(rects[1].min.y, rects[0].min.y);
            }
        }
    }

    #[test]
    fn the_compare_button_takes_the_ticked_or_the_lowest() {
        let mut checked = BTreeSet::new();
        assert_eq!(ranks_to_compare(&checked, 10), vec![0, 1, 2, 3]);
        assert_eq!(ranks_to_compare(&checked, 2), vec![0, 1]);
        assert!(ranks_to_compare(&checked, 0).is_empty());
        checked.extend([7, 2, 30]);
        assert_eq!(ranks_to_compare(&checked, 10), vec![2, 7]);
    }

    /// A set of dimers: in the order asked, each once, out-of-range ranks left out, each the
    /// dimer's model with its number in the label; at most [`MAX_PANES`]; shown only for the
    /// document whose search it is.
    #[test]
    fn a_set_of_dimers_is_built_from_ranks() {
        let model = crate::dimer::tests::molecule("acetic_acid", ForceField::Uff);
        let settings = crate::dimer::Settings {
            trials: 4,
            hops: 2,
            force_field: ForceField::Uff,
            ..Default::default()
        };
        let run = crate::dimer::tests::search(&model, settings);
        assert!(!run.dimers.is_empty());
        let last = run.dimers.len() - 1;
        let set = CompareSet::of_dimers(&run, &[last, 0, last, 999]).expect("a set");
        let ranks: Vec<usize> = set.items.iter().map(|i| i.rank).collect();
        if last == 0 {
            assert_eq!(ranks, vec![0]);
        } else {
            assert_eq!(ranks, vec![last, 0]);
        }
        let item = &set.items[0];
        assert!(
            item.label.contains(&format!("#{}", last + 1)),
            "{}",
            item.label
        );
        assert_eq!(item.model.atoms.len(), 2 * model.atoms.len());
        let coords: Vec<_> = item.model.atoms.iter().map(|a| a.pos).collect();
        assert_eq!(coords, run.dimers[last].coords);
        assert!(CompareSet::of_dimers(&run, &[999]).is_none());

        let many: Vec<usize> = (0..MAX_PANES + 3).map(|_| 0).collect();
        assert_eq!(CompareSet::of_dimers(&run, &many).unwrap().items.len(), 1);
        let items = vec![item.clone(); MAX_PANES + 3];
        let big = CompareSet::new(set.origin, items).unwrap();
        assert_eq!((big.items.len(), big.asked), (MAX_PANES, MAX_PANES + 3));

        let mut doc = Document::new(&chembuider_rs::Config::default(), 1);
        assert!(!set.is_of(&doc));
        let id = run.id();
        doc.dimers = Some(run);
        assert!(set.is_of(&doc));
        let mut view = CompareView::default();
        view.open(set.clone());
        assert!(view.is_open_for(&doc));
        assert_eq!(view.set().map(|s| s.origin), Some(Origin::Dimers(id)));
        view.close();
        assert!(!view.is_open_for(&doc));

        // Asked for in the list, it is opened by the 3D panel; the view draws without a GPU.
        doc.three_d = crate::three_d::Job::with_model(model, &doc.editor.molecule.clone());
        let mut view = super::super::view3d::View3d::default();
        view.tab = super::super::view3d::Tab3d::Conformers;
        let mut searches = super::super::Searches::default();
        searches.dimers.compare = Some(set);
        let ctx = egui::Context::default();
        let mut commands = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            super::super::view3d::edit_panel(
                ui,
                Some(&mut doc),
                &mut view,
                &mut searches,
                &mut commands,
            );
            super::super::view3d::viewer_area(
                ui,
                "test",
                Some(&mut doc),
                &mut view,
                None,
                &mut commands,
            );
        });
        output.textures_delta.clear();
        assert!(searches.dimers.compare.is_none());
        assert!(view.compare.is_open_for(&doc));
    }

    /// One frame of `view` over a 900 × 600 screen with `events`.
    fn frame(
        ctx: &egui::Context,
        render_state: &RenderState,
        view: &mut CompareView,
        time: &mut f64,
        events: Vec<egui::Event>,
    ) {
        *time += 0.05;
        let raw = egui::RawInput {
            screen_rect: Some(SCREEN),
            time: Some(*time),
            events,
            ..Default::default()
        };
        let ground = Color32::from_rgb(20, 25, 35);
        let mut output = ctx.run_ui(raw, |ui| {
            view.show(
                ui,
                render_state,
                &Display3d::default(),
                (ground, OnGround::of(ground)),
                false,
            );
        });
        output.textures_delta.clear();
    }

    const SCREEN: Rect = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(900.0, 600.0));

    /// A primary drag from the centre of pane `pane` of `n`.
    fn drag(
        ctx: &egui::Context,
        render_state: &RenderState,
        view: &mut CompareView,
        time: &mut f64,
        (pane, n): (usize, usize),
    ) {
        let area = Rect::from_min_max(egui::pos2(0.0, BAR_HEIGHT), SCREEN.max).shrink(GAP);
        let from = pane_rects(n, area, GAP)[pane].center() + vec2(0.0, LABEL_HEIGHT / 2.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            ctx,
            render_state,
            view,
            time,
            vec![egui::Event::PointerMoved(from)],
        );
        frame(ctx, render_state, view, time, vec![button(from, true)]);
        let mut at = from;
        for _ in 0..6 {
            at += vec2(12.0, 5.0);
            frame(
                ctx,
                render_state,
                view,
                time,
                vec![egui::Event::PointerMoved(at)],
            );
        }
        frame(ctx, render_state, view, time, vec![button(at, false)]);
        frame(ctx, render_state, view, time, Vec::new());
    }

    /// Linked, a drag in one pane turns every pane alike; unlinked, that pane alone.
    #[test]
    #[ignore = "draws on a GPU: run with --ignored"]
    fn linked_panes_turn_together_and_unlinked_ones_alone() {
        let Some(render_state) = crate::ui::viewport3d::tests::headless_render_state() else {
            eprintln!("no GPU: skipped");
            return;
        };
        let model = crate::dimer::tests::molecule("ethanol", ForceField::Uff);
        let items = (0..3)
            .map(|rank| CompareItem {
                label: format!("#{rank}"),
                rank,
                model: model.clone(),
            })
            .collect();
        let mut view = CompareView::default();
        view.open(CompareSet::new(Origin::Dimers(0), items).unwrap());
        let ctx = egui::Context::default();
        let mut time = 0.0;
        for _ in 0..2 {
            frame(&ctx, &render_state, &mut view, &mut time, Vec::new());
        }
        let start = view.cameras();
        assert_eq!(start.len(), 3);
        assert!(start.iter().all(|c| *c == start[0]), "{start:?}");

        drag(&ctx, &render_state, &mut view, &mut time, (1, 3));
        let turned = view.cameras();
        assert_ne!(turned[1], start[1], "the pane dragged turned");
        assert!(turned.iter().all(|c| *c == turned[1]), "{turned:?}");

        view.linked = false;
        frame(&ctx, &render_state, &mut view, &mut time, Vec::new());
        drag(&ctx, &render_state, &mut view, &mut time, (2, 3));
        let apart = view.cameras();
        assert_ne!(apart[2], turned[2]);
        assert_eq!(apart[0], turned[0]);
        assert_eq!(apart[1], turned[1]);
        view.close();
        view.free(&render_state);
    }
}
