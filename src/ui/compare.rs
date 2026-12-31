//! Comparing structures side by side: the 3D view's central area split into panes, each
//! showing one structure read-only under its label, the cameras turning together unless
//! unlinked.
//!
//! Shift+clicking a structure's number in the dimer or conformer list puts it into the
//! comparison of its document, or takes it out when it is there ([`CompareView::toggle`]). The
//! first opens the comparison with the 3D model as it is now in the first pane, beside it; the
//! next ones follow in the order clicked, up to [`MAX_PANES`], after which the oldest after the
//! model makes room. Dimers and conformers can be compared together. The panes are laid out by
//! their number: one fills the area, two side by side, then 2 × 2, then 3 × 2 ([`grid`]).
//!
//! A search panel asks by leaving a [`CompareRequest`] in its `compare` field; the 3D panel
//! hands it to the view's [`CompareView`] ([`super::view3d::edit_panel`]), which
//! [`super::view3d::viewer_area`] then draws instead of the model while it is open for the
//! document shown. The structures of a search are superposed on the model already (the
//! searches do it), so they are shown in the frame they come in.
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
use crate::widgets::button::Button;

/// The most panes shown at once (3 × 2), the model's included.
pub const MAX_PANES: usize = 6;

/// The space between panes, in points.
const GAP: f32 = 4.0;

/// The height of the strip over each pane with its label, in points.
const LABEL_HEIGHT: f32 = 22.0;

/// The height of the bar over the panes, in points.
const BAR_HEIGHT: f32 = 32.0;

/// Where a pane's structure comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The document's 3D model as it is now, drawn anew as it changes.
    Model,
    /// The dimer of this rank of the dimer search with this [`crate::dimer::Run::id`].
    Dimer { run: u64, rank: usize },
    /// The conformer of this rank of the search with this [`crate::conformer::Run::id`].
    Conformer { run: u64, rank: usize },
}

/// One structure compared.
#[derive(Debug, Clone)]
pub struct CompareItem {
    /// Shown over its pane, e.g. `#3 · ΔE bind −12.30 kcal/mol` (a caller may add to it, such
    /// as the structure's cluster).
    pub label: String,
    pub source: Source,
    /// The structure shown; `None` for [`Source::Model`], which shows the document's model.
    pub model: Option<Model3d>,
}

impl CompareItem {
    /// The document's 3D model as it is now.
    pub fn model() -> Self {
        Self {
            label: t!("compare.label.model").into(),
            source: Source::Model,
            model: None,
        }
    }

    /// The dimer of `rank` of `run`, labelled with its number and binding energy; `None` when
    /// there is none of that rank.
    pub fn dimer(run: &crate::dimer::Run, rank: usize) -> Option<Self> {
        let found = run.dimers.get(rank)?;
        let binding = run.binding(found);
        let energy = if binding.is_finite() {
            format!("{binding:.2}")
        } else {
            "…".to_owned()
        };
        Some(Self {
            label: t!(
                "compare.label.dimer",
                rank = rank + 1,
                energy = energy,
                unit = ENERGY_UNIT
            ),
            source: Source::Dimer {
                run: run.id(),
                rank,
            },
            model: Some(run.model_of(found)),
        })
    }

    /// The conformer of `rank` of `run`, as `model` (the structure searched) with its
    /// coordinates, labelled with its number and its energy above the lowest. `None` when there
    /// is none of that rank or `model` is not the structure searched.
    pub fn conformer(run: &crate::conformer::Run, model: &Model3d, rank: usize) -> Option<Self> {
        if !run.fits(model) {
            return None;
        }
        let found = run.conformers.get(rank)?;
        let lowest = run.lowest().unwrap_or(0.0);
        let mut shown = model.clone();
        for (atom, &pos) in shown.atoms.iter_mut().zip(&found.coords) {
            atom.pos = pos;
        }
        shown.energy = found.energy;
        Some(Self {
            label: t!(
                "compare.label.conformer",
                rank = rank + 1,
                energy = format!("{:.2}", found.energy - lowest),
                unit = ENERGY_UNIT
            ),
            source: Source::Conformer {
                run: run.id(),
                rank,
            },
            model: Some(shown),
        })
    }

    /// Whether the structure can be put into `doc`'s model now: its search is still the
    /// document's and has ended, it still lists this structure at its rank, and the model is
    /// the structure searched. Never for the model itself.
    pub fn usable(&self, doc: &Document) -> bool {
        let (Some(shown), Some(model)) = (&self.model, doc.three_d.model()) else {
            return false;
        };
        let same = |coords: &[crate::three_d::geom::Vec3]| {
            shown.atoms.len() == coords.len()
                && shown.atoms.iter().zip(coords).all(|(a, &c)| a.pos == c)
        };
        match self.source {
            Source::Model => false,
            Source::Dimer { run, rank } => doc.dimers.as_ref().is_some_and(|r| {
                r.id() == run
                    && !r.is_running()
                    && r.fits(model)
                    && r.dimers.get(rank).is_some_and(|f| same(&f.coords))
            }),
            Source::Conformer { run, rank } => doc.conformers.as_ref().is_some_and(|r| {
                r.id() == run
                    && !r.is_running()
                    && r.fits(model)
                    && r.conformers.get(rank).is_some_and(|f| same(&f.coords))
            }),
        }
    }
}

/// What a search panel asks of the comparison.
#[derive(Debug, Clone)]
pub enum CompareRequest {
    /// Put the structure in, or take it out when it is there ([`CompareView::toggle`]).
    Toggle(CompareItem),
    /// Compare these structures, instead of what was compared ([`CompareView::open`]).
    Show(Vec<CompareItem>),
}

/// Whether the number of a structure in a search's list was clicked with Shift held: then it
/// is compared rather than put into the model.
pub fn shift_held(ui: &egui::Ui) -> bool {
    crate::input::held(ui).shift
}

/// The columns and rows `n` panes are laid out in: one fills the area, two side by side, three
/// or four 2 × 2, five or six 3 × 2.
pub fn grid(n: usize) -> (usize, usize) {
    match n {
        0 | 1 => (1, 1),
        2 => (2, 1),
        3 | 4 => (2, 2),
        n => (3, n.div_ceil(3)),
    }
}

/// The rectangles of `n` panes over `area`, row by row, `gap` apart (see [`grid`]).
pub fn pane_rects(n: usize, area: Rect, gap: f32) -> Vec<Rect> {
    let (cols, rows) = grid(n);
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
    /// Put the structure of this pane into the model.
    Use(usize),
    /// Take this pane's structure out of the comparison.
    Remove(usize),
}

/// The comparison shown in the 3D view's central area, and its panes' viewers. Not saved.
pub struct CompareView {
    /// The document compared in ([`Document::key`]), while open.
    doc: Option<u64>,
    /// The structures compared, in the order shown (left to right, then down).
    items: Vec<CompareItem>,
    /// One viewer for each item, in the same order.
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
            doc: None,
            items: Vec::new(),
            panes: Vec::new(),
            retired: Vec::new(),
            linked: true,
            camera: None,
            frame: false,
        }
    }
}

impl CompareView {
    /// Compare `items` (the first [`MAX_PANES`]) in the document whose key is `doc`, instead of
    /// what was compared, framed anew. No items close the comparison.
    pub fn open(&mut self, doc: u64, mut items: Vec<CompareItem>) {
        items.truncate(MAX_PANES);
        if items.is_empty() {
            self.close();
            return;
        }
        let extra = self.panes.len().saturating_sub(items.len());
        let gone = self.panes.split_off(self.panes.len() - extra);
        self.retired.extend(gone);
        self.doc = Some(doc);
        self.items = items;
        self.camera = None;
        self.frame = true;
    }

    /// Shift+click: put `item` into the comparison of the document whose key is `doc`, or take
    /// it out when it is there. A comparison not open for `doc` opens with the model first and
    /// `item` beside it. Past [`MAX_PANES`] the oldest pane after the model makes room; left
    /// with the model alone, the comparison closes.
    pub fn toggle(&mut self, doc: u64, item: CompareItem) {
        if self.doc != Some(doc) || self.items.is_empty() {
            self.open(doc, vec![CompareItem::model(), item]);
            return;
        }
        if let Some(i) = self.items.iter().position(|o| o.source == item.source) {
            self.remove(i);
            return;
        }
        self.items.push(item);
        if self.items.len() > MAX_PANES {
            let oldest = self
                .items
                .iter()
                .position(|o| o.source != Source::Model)
                .unwrap_or(0);
            self.remove(oldest);
        }
    }

    /// Take pane `i` out (its viewer with it, so the others keep their cameras); left with
    /// nothing but the model, the comparison closes.
    pub fn remove(&mut self, i: usize) {
        if i >= self.items.len() {
            return;
        }
        self.items.remove(i);
        if i < self.panes.len() {
            self.retired.push(self.panes.remove(i));
        }
        if self.items.iter().all(|o| o.source == Source::Model) {
            self.close();
        }
    }

    /// Leave the comparison.
    pub fn close(&mut self) {
        self.doc = None;
        self.items.clear();
        self.camera = None;
        self.retired.append(&mut self.panes);
    }

    /// What is compared, in the order shown (empty while closed).
    pub fn items(&self) -> &[CompareItem] {
        &self.items
    }

    /// Whether a comparison is open in `doc`.
    pub fn is_open_for(&self, doc: &Document) -> bool {
        !self.items.is_empty() && self.doc == Some(doc.key)
    }

    /// The ranks of `doc`'s dimers compared, to mark them in its list.
    pub fn dimer_ranks(&self, doc: &Document) -> BTreeSet<usize> {
        let Some(id) = doc.dimers.as_ref().map(crate::dimer::Run::id) else {
            return BTreeSet::new();
        };
        self.ranks(doc, |s| match s {
            Source::Dimer { run, rank } if run == id => Some(rank),
            _ => None,
        })
    }

    /// The ranks of `doc`'s conformers compared, to mark them in its list.
    pub fn conformer_ranks(&self, doc: &Document) -> BTreeSet<usize> {
        let Some(id) = doc.conformers.as_ref().map(crate::conformer::Run::id) else {
            return BTreeSet::new();
        };
        self.ranks(doc, |s| match s {
            Source::Conformer { run, rank } if run == id => Some(rank),
            _ => None,
        })
    }

    fn ranks(&self, doc: &Document, of: impl Fn(Source) -> Option<usize>) -> BTreeSet<usize> {
        if !self.is_open_for(doc) {
            return BTreeSet::new();
        }
        self.items.iter().filter_map(|i| of(i.source)).collect()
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

    /// Draw the comparison into the space left in `ui`: a bar (Link cameras, Fit, Close) over
    /// the panes, each with its label, Use and × (neither for the model's). `current` is the
    /// document's model, for the model's pane; `usable[i]` whether pane `i`'s structure can be
    /// put into the model now. `None` while it is not open.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        render_state: &RenderState,
        display: &Display3d,
        (ground, ink): (Color32, OnGround),
        current: Option<&Model3d>,
        usable: &[bool],
    ) -> Option<Action> {
        self.free_retired(render_state);
        if self.items.is_empty() {
            return None;
        }
        let n = self.items.len();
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
                ui.label(RichText::new(t!("compare.view.hint")).color(ink.muted))
                    .on_hover_text(t!("compare.view.hint_tip", max = MAX_PANES));
                ui.toggle_value(&mut self.linked, t!("compare.view.link"))
                    .on_hover_text(t!("compare.view.link_tip"));
                fit = ui
                    .add(Button::new(t!("compare.view.fit")))
                    .on_hover_text(t!("compare.view.fit_tip"))
                    .clicked();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(Button::new(t!("compare.view.close")))
                        .on_hover_text(t!("compare.view.close_tip"))
                        .clicked()
                    {
                        action = Some(Action::Close);
                    }
                });
            },
        );
        if self.linked != was_linked {
            // Linked again, the first pane's camera becomes every pane's.
            self.camera = None;
        }
        if fit {
            // Linked, the others follow the first one.
            let panes = if self.linked { 1 } else { n };
            self.panes
                .iter_mut()
                .take(panes)
                .for_each(Viewport3d::fit_view);
            ui.ctx().request_repaint();
        }

        let area = Rect::from_min_max(egui::pos2(full.min.x, bar.max.y), full.max).shrink(GAP);
        let rects = pane_rects(n, area, GAP);
        let frame = std::mem::take(&mut self.frame);
        let mut shared = if self.linked { self.camera } else { None };
        let mut lagging = false;
        let border = Stroke::new(1.0, ink.muted.gamma_multiply(0.6));
        for (i, ((item, rect), pane)) in self
            .items
            .iter()
            .zip(rects)
            .zip(&mut self.panes)
            .enumerate()
        {
            pane.set_display(display, ground);
            pane.sync(item.model.as_ref().or(current));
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
                        if item.source != Source::Model {
                            if ui
                                .add(egui::Button::new("×").small().frame(false))
                                .on_hover_text(t!("compare.view.remove_tip"))
                                .clicked()
                            {
                                action = Some(Action::Remove(i));
                            }
                            let can_use = usable.get(i).copied().unwrap_or(false);
                            if ui
                                .add_enabled(can_use, Button::new(t!("compare.view.use")).small())
                                .on_hover_text(t!("compare.view.use_tip"))
                                .on_disabled_hover_text(t!("compare.view.use_disabled_tip"))
                                .clicked()
                            {
                                action = Some(Action::Use(i));
                            }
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
                    |ui| {
                        if pane.show_compiling(ui, render_state) {
                            return Ok(false);
                        }
                        pane.show(ui, render_state, false).map(|_| true)
                    },
                )
                .inner;
            if let Err(e) = &shown {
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
            if let Ok(false) = shown {
                // Its shaders are being compiled: it has framed nothing the others could follow.
                continue;
            }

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three_d::ForceField;

    /// One fills the area, two side by side, three or four 2 × 2, five or six 3 × 2.
    #[test]
    fn panes_are_laid_out_by_their_number() {
        let layouts: Vec<_> = (0..=6).map(grid).collect();
        assert_eq!(
            layouts,
            [(1, 1), (1, 1), (2, 1), (2, 2), (2, 2), (3, 2), (3, 2)]
        );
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
            if n > 1 {
                assert!(rects[1].min.x > rects[0].min.x);
                assert_eq!(rects[1].min.y, rects[0].min.y);
            }
        }
    }

    fn item(rank: usize) -> CompareItem {
        CompareItem {
            label: format!("#{}", rank + 1),
            source: Source::Dimer { run: 7, rank },
            model: None,
        }
    }

    fn ranks(view: &CompareView) -> Vec<Option<usize>> {
        view.items()
            .iter()
            .map(|i| match i.source {
                Source::Model => None,
                Source::Dimer { rank, .. } | Source::Conformer { rank, .. } => Some(rank),
            })
            .collect()
    }

    /// The first Shift+click opens the model and the structure side by side; the next ones
    /// follow in order; past six the oldest after the model makes room; clicked again a
    /// structure goes, and with the model alone left the comparison closes. Another
    /// document's Shift+click starts its own.
    #[test]
    fn shift_clicks_add_replace_and_remove() {
        let mut view = CompareView::default();
        view.toggle(1, item(4));
        assert_eq!(ranks(&view), [None, Some(4)]);
        for rank in [0, 1, 2, 3] {
            view.toggle(1, item(rank));
        }
        assert_eq!(
            ranks(&view),
            [None, Some(4), Some(0), Some(1), Some(2), Some(3)]
        );
        view.toggle(1, item(9));
        assert_eq!(
            ranks(&view),
            [None, Some(0), Some(1), Some(2), Some(3), Some(9)]
        );
        view.toggle(1, item(1));
        assert_eq!(ranks(&view), [None, Some(0), Some(2), Some(3), Some(9)]);
        // A conformer of the same rank is another structure.
        let conformer = CompareItem {
            source: Source::Conformer { run: 7, rank: 0 },
            ..item(0)
        };
        view.toggle(1, conformer);
        assert_eq!(view.items().len(), 6);
        view.remove(0);
        assert_eq!(view.items().len(), 5, "the model's pane can go by remove");
        for rank in [0, 2, 3, 9] {
            view.toggle(1, item(rank));
        }
        view.remove(0);
        assert!(view.items().is_empty(), "nothing left: closed");

        view.toggle(1, item(2));
        view.toggle(2, item(5));
        assert_eq!(ranks(&view), [None, Some(5)], "another document's");
        view.toggle(2, item(5));
        assert!(view.items().is_empty());
        view.open(3, (0..9).map(item).collect());
        assert_eq!(view.items().len(), MAX_PANES);
        view.open(3, Vec::new());
        assert!(view.items().is_empty());
    }

    /// A dimer compared is its search's model of it under its number; it can be used while its
    /// search is the document's and unchanged, and the list marks it; Shift+clicking its
    /// number in the list puts it into the comparison through the 3D panel, which then draws
    /// it without a GPU.
    #[test]
    fn a_shift_clicked_dimer_is_compared() {
        let model = crate::dimer::tests::molecule("acetic_acid", ForceField::Uff);
        let settings = crate::dimer::Settings {
            trials: 4,
            hops: 2,
            force_field: ForceField::Uff,
            ..Default::default()
        };
        let run = crate::dimer::tests::search(&model, settings);
        let last = run.dimers.len() - 1;
        let item = CompareItem::dimer(&run, last).expect("a dimer");
        assert!(
            item.label.contains(&format!("#{}", last + 1)),
            "{}",
            item.label
        );
        let shown = item.model.as_ref().unwrap();
        let coords: Vec<_> = shown.atoms.iter().map(|a| a.pos).collect();
        assert_eq!(coords, run.dimers[last].coords);
        assert!(CompareItem::dimer(&run, 999).is_none());

        let mut doc = Document::new(&chembuider_rs::Config::default(), 1);
        doc.three_d = crate::three_d::Job::with_model(model, &doc.editor.molecule.clone());
        assert!(!item.usable(&doc), "not the document's search");
        doc.dimers = Some(run);
        assert!(item.usable(&doc));
        assert!(!CompareItem::model().usable(&doc));

        let mut view = super::super::view3d::View3d::default();
        view.tab = super::super::view3d::Tab3d::Conformers;
        let mut searches = super::super::Searches::default();
        searches.dimers.compare = Some(CompareRequest::Toggle(item));
        let ctx = egui::Context::default();
        let mut commands = Vec::new();
        let mut draw = |doc: &mut Document,
                        view: &mut super::super::view3d::View3d,
                        searches: &mut super::super::Searches| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                super::super::view3d::edit_panel(ui, Some(doc), view, searches, &mut commands);
                super::super::view3d::viewer_area(ui, "test", Some(doc), view, None, &mut commands);
            });
            output.textures_delta.clear();
        };
        draw(&mut doc, &mut view, &mut searches);
        assert!(searches.dimers.compare.is_none());
        assert!(view.compare.is_open_for(&doc));
        assert_eq!(view.compare.dimer_ranks(&doc), BTreeSet::from([last]));
        draw(&mut doc, &mut view, &mut searches);
        assert_eq!(searches.dimers.compared, BTreeSet::from([last]), "marked");

        let other = Document::new(&chembuider_rs::Config::default(), 2);
        assert!(!view.compare.is_open_for(&other));
        assert!(view.compare.dimer_ranks(&other).is_empty());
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
                None,
                &[],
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
                model: Some(model.clone()),
                ..item(rank)
            })
            .collect();
        let mut view = CompareView::default();
        view.open(1, items);
        let ctx = egui::Context::default();
        let mut time = 0.0;
        frame(&ctx, &render_state, &mut view, &mut time, Vec::new());
        for pane in &mut view.panes {
            while !pane.compile_shaders(&render_state, &ctx) {
                std::thread::yield_now();
            }
        }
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
