//! The suggested mechanism of a reaction on the canvas ([`crate::mechanism`]): shown faintly over
//! the drawing while the reaction's arrow is selected, and put in it by the Apply button beside
//! the arrow, Ctrl+Enter or the Reaction menu.
//!
//! It is worked out on a thread of its own, after an edit once the drawing has been left alone
//! for a moment.
//! Until it is applied it is no part of the document: not saved, copied or undone.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use chembuider_rs::ChemStructEditor;
use chembuider_rs::molecule::{ArrowKind, Atom, Bond, CurlyArrow, Molecule, PageObject};
use chembuider_rs::render::{DisplayList, RenderOpts};
use chembuider_rs::widget::{draw, scene};

use crate::mechanism::{Proposal, Refusal, propose};
use crate::widgets::button::Button;

/// How long (seconds) the drawing has to be left alone before a mechanism is looked for.
const PAUSE: f64 = 0.3;
/// How visible a suggestion is.
const OPACITY: f32 = 0.35;
/// How far (points) the Apply button keeps from the arrow, and is moved at a time to a free place.
const BUTTON_GAP: f32 = 14.0;

/// What of a drawing its mechanisms depend on.
#[derive(Clone, PartialEq)]
struct Seen {
    atoms: Vec<Atom>,
    bonds: Vec<Bond>,
    objects: Vec<PageObject>,
}

impl Seen {
    fn of(mol: &Molecule) -> Self {
        Self {
            atoms: mol.atoms.clone(),
            bonds: mol.bonds.clone(),
            objects: mol.objects.clone(),
        }
    }

    fn is(&self, mol: &Molecule) -> bool {
        self.objects == mol.objects && self.bonds == mol.bonds && self.atoms == mol.atoms
    }
}

/// What was found for each reaction arrow of a drawing.
type Found = Vec<(u32, Result<Proposal, Refusal>)>;

/// The suggestions for one document.
#[derive(Default)]
pub struct MechanismPreview {
    /// The drawing as last seen, and when (egui's time) it became so.
    seen: Option<(Seen, f64)>,
    /// The reaction arrows selected ([`chosen_arrows`]), which alone are looked at.
    chosen: Vec<u32>,
    /// The search under way, for the drawing seen.
    running: Option<Receiver<Found>>,
    /// What was found for the drawing seen.
    found: Option<Found>,
    /// The drawing with the suggestions in it, for painting them.
    ghosts: Vec<Ghost>,
    /// Where the Apply button was last drawn.
    button: Option<egui::Rect>,
}

struct Ghost {
    /// The drawing with one suggestion put in, or for a row the row alone.
    editor: ChemStructEditor,
    /// The curly arrows suggested; those of a row are not in its editor.
    curly: Vec<CurlyArrow>,
    /// Hydrogens drawn out, each with its atom, if it is on one; `None` for a row, which is all
    /// new.
    hydrogens: Option<Vec<(u32, Option<u32>)>>,
}

/// The arrows of `mol` that stand for a reaction.
fn reaction_arrows(mol: &Molecule) -> Vec<u32> {
    mol.objects
        .iter()
        .filter_map(PageObject::as_arrow)
        .filter(|a| matches!(a.kind, ArrowKind::Reaction | ArrowKind::Equilibrium))
        .map(|a| a.id)
        .collect()
}

/// The reaction arrows that are selected, no structure being selected with them: then it is the
/// reaction that is meant, not a piece of the drawing to move or copy.
fn chosen_arrows(editor: &ChemStructEditor) -> Vec<u32> {
    if editor.selected_objects.is_empty()
        || !editor.selected_atoms.is_empty()
        || !editor.selected_bonds.is_empty()
    {
        return Vec::new();
    }
    let mut arrows = reaction_arrows(&editor.molecule);
    arrows.retain(|a| editor.selected_objects.contains(a));
    arrows
}

fn find(mol: &Molecule, arrows: &[u32]) -> Found {
    arrows.iter().map(|&a| (a, propose(mol, a))).collect()
}

/// Where the Apply button goes: under the middle of `arrow`, below what is written there.
fn button_place(
    editor: &ChemStructEditor,
    arrow: u32,
    size: egui::Vec2,
    center: egui::Pos2,
) -> Option<egui::Pos2> {
    let arrow = editor.molecule.object_by_id(arrow)?.as_arrow()?;
    let (a, b) = (
        editor.mol_to_screen(arrow.tail, center),
        editor.mol_to_screen(arrow.head, center),
    );
    let top = egui::pos2((a.x + b.x - size.x) / 2.0, a.y.max(b.y) + BUTTON_GAP);
    let covers = |top: egui::Pos2| {
        let rect = egui::Rect::from_min_size(top, size);
        (0..=6).any(|i| {
            (0..=3).any(|j| {
                let part = egui::vec2(i as f32 / 6.0, j as f32 / 3.0);
                let at = rect.min + part * size;
                editor.hit_test_object(at, center).is_some()
                    || editor.hit_test_atom(at, center).is_some()
            })
        })
    };
    (0..12)
        .map(|k| top + egui::vec2(0.0, k as f32 * BUTTON_GAP))
        .find(|&at| !covers(at))
        .or(Some(top))
}

impl Ghost {
    fn new(editor: &ChemStructEditor, proposal: &Proposal) -> Self {
        let mut ghost = ChemStructEditor::default();
        ghost.config.style = editor.config.style.clone();
        if let Some(row) = proposal.row() {
            ghost.molecule = row.clone();
            ghost.molecule.objects.retain(|o| o.as_curly().is_none());
            return Self {
                editor: ghost,
                curly: row.curly_arrows().cloned().collect(),
                hydrogens: None,
            };
        }
        let before = &editor.molecule;
        let mut after = before.clone();
        let added = proposal.apply(&mut after);
        let curly = after
            .curly_arrows()
            .filter(|c| added.contains(&c.id))
            .cloned()
            .collect();
        let hydrogens = after
            .atoms
            .iter()
            .filter(|a| before.atom_by_id(a.id) != Some(a))
            .map(|a| (a.id, after.neighbor_atom_ids(a.id).first().copied()))
            .collect();
        ghost.molecule = after;
        Self {
            editor: ghost,
            curly,
            hydrogens: Some(hydrogens),
        }
    }

    fn paint(&mut self, on: &ChemStructEditor, painter: &egui::Painter, center: egui::Pos2) {
        self.editor.zoom = on.zoom;
        self.editor.pan = on.pan;
        let editor = &self.editor;
        if self.hydrogens.is_none() {
            let structures = draw::structure_scene(editor, painter, center, true);
            let list = DisplayList::from_scene(&structures, &RenderOpts::default());
            draw::draw_structures(editor, painter, center, &list);
            draw::draw_page_objects(editor, painter, center);
        }
        let mol = &editor.molecule;
        let style = &editor.config.style;
        let color = egui::Color32::BLACK;
        let width = style.bond_width * editor.zoom;
        for &(h, on_atom) in self.hydrogens.iter().flatten() {
            let Some(atom) = mol.atom_by_id(h) else {
                continue;
            };
            let at = editor.mol_to_screen(atom.pos, center);
            let size = style.label_size * editor.zoom;
            if let Some(x) = on_atom.and_then(|x| mol.atom_by_id(x)) {
                let from = editor.mol_to_screen(x.pos, center);
                let along = (at - from).normalized();
                let start = if x.element == "C" { 0.0 } else { size * 0.6 };
                painter.line_segment(
                    [from + along * start, at - along * size * 0.55],
                    egui::Stroke::new(width, color),
                );
            }
            let label = if atom.charge > 0 { "H⁺" } else { "H" };
            painter.text(
                at,
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(size),
                color,
            );
        }
        let xf = editor.view(center).render_transform();
        for c in &self.curly {
            let drawn = scene::build_curly(c, mol, style, xf);
            // One line, not a segment beside a segment, whose ends would show darker.
            if let Some(first) = drawn.strokes.first() {
                let points = std::iter::once(first.a)
                    .chain(drawn.strokes.iter().map(|s| s.b))
                    .collect();
                painter.add(egui::Shape::line(
                    points,
                    egui::Stroke::new(first.width, color),
                ));
            }
            for f in drawn.fills {
                painter.add(egui::Shape::convex_polygon(f, color, egui::Stroke::NONE));
            }
        }
    }
}

/// Whether Ctrl+Enter (Cmd+Enter) was pressed, which is spent. Not while a text field has the
/// keyboard, whose key it then is.
pub fn take_apply_shortcut(editor: &ChemStructEditor, ctx: &egui::Context) -> bool {
    let typing = ctx.text_edit_focused()
        || editor.label_edit.is_some()
        || editor.text_edit.is_some()
        || editor.table_edit.is_some();
    !typing && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter))
}

impl MechanismPreview {
    /// After the canvas's frame: keep the suggestions up to date with the drawing and the
    /// reaction arrows selected, and paint them over it. Returns whether their Apply button was
    /// clicked.
    pub fn show(&mut self, editor: &ChemStructEditor, ui: &egui::Ui, canvas: egui::Rect) -> bool {
        let chosen = chosen_arrows(editor);
        if chosen.is_empty() {
            self.clear();
            return false;
        }
        let now = ui.input(|i| i.time);
        let same = self.seen.as_ref().is_some_and(|s| s.0.is(&editor.molecule));
        if !same || self.chosen != chosen {
            // An arrow just selected is answered at once; only an edit is waited out.
            let changed = match &self.seen {
                Some(_) if !same => now,
                Some((_, changed)) => *changed,
                None => f64::NEG_INFINITY,
            };
            // A search under way is for what is no more; its answer goes nowhere.
            *self = Self {
                seen: Some((Seen::of(&editor.molecule), changed)),
                chosen,
                ..Default::default()
            };
        }
        let changed = self.seen.as_ref().map_or(now, |s| s.1);
        if self.found.is_none() && self.running.is_none() {
            let busy = ui.input(|i| i.pointer.any_down())
                || ui.ctx().text_edit_focused()
                || editor.is_cleaning();
            let wait = PAUSE - (now - changed);
            if busy || wait > 0.0 {
                ui.ctx()
                    .request_repaint_after(Duration::from_secs_f64(wait.max(0.1)));
            } else {
                let (send, receive) = channel();
                let mol = editor.molecule.clone();
                let arrows = self.chosen.clone();
                let ctx = ui.ctx().clone();
                let started = std::thread::Builder::new()
                    .name("mechanism".to_owned())
                    .spawn(move || {
                        // Nobody listens any more when the drawing has changed since.
                        let _ = send.send(find(&mol, &arrows));
                        ctx.request_repaint();
                    });
                match started {
                    Ok(_) => self.running = Some(receive),
                    Err(_) => self.found = Some(Vec::new()),
                }
            }
        }
        if let Some(running) = &self.running {
            match running.try_recv() {
                Ok(found) => {
                    self.running = None;
                    self.take(editor, found);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.running = None;
                    self.found = Some(Vec::new());
                }
            }
        }
        let mut painter = ui.painter_at(canvas);
        painter.set_opacity(OPACITY);
        for ghost in &mut self.ghosts {
            ghost.paint(editor, &painter, canvas.center());
        }
        !self.ghosts.is_empty() && self.apply_button(editor, ui, canvas)
    }

    /// The Apply button, by the first arrow with a suggestion. Whether it was clicked.
    fn apply_button(
        &mut self,
        editor: &ChemStructEditor,
        ui: &egui::Ui,
        canvas: egui::Rect,
    ) -> bool {
        let arrow = self.found.iter().flatten().find(|f| f.1.is_ok());
        let size = self.button.map_or(egui::vec2(60.0, 24.0), |r| r.size());
        let Some(at) = arrow.and_then(|f| button_place(editor, f.0, size, canvas.center())) else {
            return false;
        };
        let button = egui::Area::new(ui.scope_id().with("apply_mechanism"))
            .fixed_pos(at)
            .constrain_to(canvas)
            .order(egui::Order::Middle)
            .show(ui.ctx(), |ui| {
                ui.add(Button::new(t!("mechanism.apply")))
                    .on_hover_text(t!("menu.reaction.apply_mechanism"))
            })
            .inner;
        self.button = Some(button.rect);
        button.clicked()
    }

    fn take(&mut self, editor: &ChemStructEditor, found: Found) {
        // Of several rows only the first is shown and applied: they go in the same place.
        let mut row = false;
        self.ghosts = found
            .iter()
            .filter_map(|(_, p)| p.as_ref().ok())
            .filter(|p| p.row().is_none() || !std::mem::replace(&mut row, true))
            .map(|p| Ghost::new(editor, p))
            .collect();
        self.found = Some(found);
    }

    /// Forget everything (no reaction arrow is selected, or the suggestions are turned off).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Put the mechanisms of the selected reaction arrows in the drawing, as one undo step.
    /// Returns how many reactions got one, or why none did.
    ///
    /// What has not been worked out yet (the suggestions are off, or the key came sooner) is
    /// worked out here.
    pub fn apply(&mut self, editor: &mut ChemStructEditor) -> Result<usize, Refusal> {
        let chosen = chosen_arrows(editor);
        let current =
            self.chosen == chosen && self.seen.as_ref().is_some_and(|s| s.0.is(&editor.molecule));
        let found = match self.found.take().filter(|_| current) {
            Some(found) => found,
            None => find(&editor.molecule, &chosen),
        };
        let mut refusal = Refusal::NoReaction;
        let mut after = editor.molecule.clone();
        let mut count = 0;
        for (arrow, proposal) in found {
            match proposal {
                // What was put in before moves the free place under the drawing, and may have
                // drawn out a hydrogen: the next is worked out anew.
                Ok(p) if count == 0 => {
                    p.apply(&mut after);
                    count += 1;
                }
                Ok(_) => {
                    if let Ok(p) = propose(&after, arrow) {
                        p.apply(&mut after);
                        count += 1;
                    }
                }
                Err(e) => {
                    if refusal == Refusal::NoReaction {
                        refusal = e;
                    }
                }
            }
        }
        self.clear();
        if count == 0 {
            return Err(refusal);
        }
        editor.push_undo();
        editor.molecule = after;
        Ok(count)
    }

    /// Whether a suggestion is on the canvas.
    #[cfg(test)]
    pub fn is_shown(&self) -> bool {
        !self.ghosts.is_empty()
    }
}

/// Why no mechanism could be put in, for the status bar.
pub fn refusal_text(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::NoReaction => t!("mechanism.no_reaction"),
        Refusal::AlreadyDrawn => t!("mechanism.already_drawn"),
        Refusal::AtomsMissing => t!("mechanism.atoms_missing"),
        Refusal::NothingChanges => t!("mechanism.nothing_changes"),
        Refusal::Unsupported => t!("mechanism.unsupported"),
        Refusal::TooLarge => t!("mechanism.too_large"),
        Refusal::NotFound => t!("mechanism.not_found"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::mechanism::testkit::drawn;

    /// A document with `reaction` drawn and its arrow selected, nothing unsaved.
    fn document(reaction: &str) -> Document {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reaction.cdxml");
        let (mol, _) = drawn(reaction);
        std::fs::write(&path, chembuider_rs::molecule::cdx::molecule_to_cdxml(&mol)).unwrap();
        let loaded = crate::io::load(&path).unwrap();
        let config = chembuider_rs::config::Config::default();
        let mut doc = Document::from_loaded(&config, &path, crate::io::Format::Cdxml, loaded);
        doc.editor.selected_objects = reaction_arrows(&doc.editor.molecule).into_iter().collect();
        doc
    }

    fn frame(ctx: &egui::Context, doc: &mut Document, time: f64, events: Vec<egui::Event>) {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 700.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| {
            doc.show(ui);
        })
        .textures_delta
        .clear();
    }

    /// Frames until the search has answered. Returns the time reached.
    fn settle(ctx: &egui::Context, doc: &mut Document) -> f64 {
        let mut time = ctx.input(|i| i.time);
        for _ in 0..400 {
            frame(ctx, doc, time, Vec::new());
            if doc.mechanism.found.is_some() {
                return time;
            }
            time += 0.1;
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no answer");
    }

    fn ctrl_enter() -> Vec<egui::Event> {
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND | egui::Modifiers::CTRL,
        }]
    }

    #[test]
    fn a_suggestion_is_no_edit_until_it_is_applied() {
        for (reaction, arrows) in [
            ("[OH-].CBr>>CO.[Br-]", 2),
            ("[OH-].CC(=O)OC>>CC(=O)[O-].CO", 6),
        ] {
            let ctx = egui::Context::default();
            let mut doc = document(reaction);
            let before = doc.editor.molecule.clone();
            let time = settle(&ctx, &mut doc);
            assert!(doc.mechanism.is_shown());
            assert!(!doc.is_dirty(), "{reaction}: only a suggestion");
            assert_eq!(doc.editor.molecule, before);

            frame(&ctx, &mut doc, time + 0.1, ctrl_enter());
            assert!(doc.take_mechanism_request());
            assert!(!doc.take_mechanism_request(), "once");
            assert_eq!(doc.mechanism.apply(&mut doc.editor), Ok(1));
            assert!(doc.is_dirty());
            assert_eq!(doc.editor.molecule.curly_arrows().count(), arrows);
            // Applied, it is not suggested again.
            let _ = settle(&ctx, &mut doc);
            assert!(!doc.mechanism.is_shown());
            assert_eq!(
                doc.mechanism.apply(&mut doc.editor),
                Err(Refusal::AlreadyDrawn)
            );
            assert!(doc.editor.undo());
            assert_eq!(doc.editor.molecule, before, "one undo step");
        }
    }

    /// Nothing is shown or worked out until the arrow is selected, nor with a structure too.
    #[test]
    fn a_suggestion_is_shown_only_while_the_arrow_is_selected() {
        let ctx = egui::Context::default();
        let mut doc = document("[OH-].CBr>>CO.[Br-]");
        let arrows = std::mem::take(&mut doc.editor.selected_objects);
        let atom = doc.editor.molecule.atoms[0].id;
        let mut time = 0.0;
        let mut quiet = |doc: &mut Document| {
            for _ in 0..10 {
                time += 0.1;
                frame(&ctx, doc, time, Vec::new());
                assert!(!doc.mechanism.is_shown() && doc.mechanism.running.is_none());
            }
        };
        quiet(&mut doc);
        assert_eq!(
            doc.mechanism.apply(&mut doc.editor),
            Err(Refusal::NoReaction)
        );
        doc.editor.selected_objects = arrows.clone();
        doc.editor.selected_atoms.insert(atom);
        quiet(&mut doc);
        doc.editor.selected_atoms.clear();
        settle(&ctx, &mut doc);
        assert!(doc.mechanism.is_shown());
        doc.editor.selected_objects.clear();
        quiet(&mut doc);
    }

    /// Clicked with the Select tool on the canvas, the arrow gets its suggestion.
    #[test]
    fn an_arrow_clicked_on_the_canvas_gets_its_suggestion() {
        let ctx = egui::Context::default();
        let mut doc = document("[OH-].CBr>>CO.[Br-]");
        doc.editor.selected_objects.clear();
        doc.editor.tool = chembuider_rs::Tool::Select;
        for k in 0..5 {
            frame(&ctx, &mut doc, f64::from(k) * 0.1, Vec::new());
        }
        assert!(!doc.mechanism.is_shown());
        let arrow = reaction_arrows(&doc.editor.molecule)[0];
        let a = doc.editor.molecule.object_by_id(arrow).unwrap();
        let a = a.as_arrow().unwrap();
        let middle = [(a.tail[0] + a.head[0]) / 2.0, a.tail[1]];
        let at = doc.editor.mol_to_screen(middle, egui::pos2(600.0, 350.0));
        frame(&ctx, &mut doc, 1.0, vec![egui::Event::PointerMoved(at)]);
        for (time, pressed) in [(1.05, true), (1.1, false)] {
            let click = egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(&ctx, &mut doc, time, vec![click]);
        }
        assert!(doc.editor.selected_objects.contains(&arrow));
        settle(&ctx, &mut doc);
        assert!(doc.mechanism.is_shown());
    }

    /// The button is clear of the conditions under the arrow; a click on it asks for the
    /// mechanism and does not reach the canvas behind.
    #[test]
    fn the_button_applies_and_keeps_the_selection() {
        for conditions in [false, true] {
            let ctx = egui::Context::default();
            let mut doc = document("[OH-].CBr>>CO.[Br-]");
            let arrow = *doc.editor.selected_objects.iter().next().unwrap();
            if conditions {
                let a = doc.editor.molecule.object_by_id(arrow).unwrap();
                let a = a.as_arrow().unwrap();
                let at = [(a.tail[0] + a.head[0]) / 2.0, a.tail[1] - 0.8];
                doc.editor.molecule.add_text(at, "DMF, 25 °C");
            }
            let before = doc.editor.molecule.clone();
            let mut time = settle(&ctx, &mut doc);
            for _ in 0..3 {
                time += 0.1;
                frame(&ctx, &mut doc, time, Vec::new());
            }
            let rect = doc.mechanism.button.expect("a button");
            let center = egui::pos2(600.0, 350.0);
            for at in [rect.left_center(), rect.center(), rect.right_center()] {
                assert_eq!(doc.editor.hit_test_object(at, center), None, "{conditions}");
            }
            let at = rect.center();
            frame(
                &ctx,
                &mut doc,
                time + 0.1,
                vec![egui::Event::PointerMoved(at)],
            );
            for (k, pressed) in [(2.0, true), (3.0, false)] {
                assert!(!doc.take_mechanism_request());
                let click = egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                frame(&ctx, &mut doc, time + 0.05 * k, vec![click]);
            }
            assert!(doc.take_mechanism_request());
            assert_eq!(doc.editor.molecule, before, "the canvas got no click");
            assert!(doc.editor.selected_objects.contains(&arrow));
            assert_eq!(doc.mechanism.apply(&mut doc.editor), Ok(1));
        }
    }

    /// The arrows come back from every kind of file with their ends.
    #[test]
    fn an_applied_mechanism_is_saved() {
        let mut doc = document("[OH-].CC(=O)OC>>CC(=O)[O-].CO");
        doc.mechanism.apply(&mut doc.editor).unwrap();
        let count = doc.editor.molecule.curly_arrows().count();
        let dir = tempfile::tempdir().unwrap();
        for (name, format) in [
            ("m.cdxml", crate::io::Format::Cdxml),
            ("m.cdx", crate::io::Format::Cdx),
            ("m.odchem", crate::io::Format::Package),
        ] {
            let path = dir.path().join(name);
            doc.save_as(&path, format).unwrap();
            let read = if format == crate::io::Format::Package {
                crate::io::package::load(&path).unwrap().drawing.molecule
            } else {
                crate::io::load(&path).unwrap().molecule
            };
            assert_eq!(read.curly_arrows().count(), count, "{name}");
            for c in read.curly_arrows() {
                assert!(c.from.is_attached() && c.to.is_attached(), "{name}");
            }
        }
    }

    #[test]
    fn turned_off_nothing_is_suggested_but_the_command_works() {
        let ctx = egui::Context::default();
        let mut doc = document("[OH-].CBr>>CO.[Br-]");
        doc.suggest_mechanism = false;
        for k in 0..20 {
            frame(&ctx, &mut doc, f64::from(k), Vec::new());
        }
        assert!(!doc.mechanism.is_shown() && doc.mechanism.running.is_none());
        assert_eq!(doc.mechanism.apply(&mut doc.editor), Ok(1));
    }

    #[test]
    fn an_edit_takes_the_suggestion_away_and_typing_keeps_the_key() {
        let ctx = egui::Context::default();
        let mut doc = document("[OH-].CBr>>CO.[Br-]");
        let time = settle(&ctx, &mut doc);
        assert!(doc.mechanism.is_shown());
        let atom = doc.editor.molecule.atoms[0].id;
        doc.editor.label_edit = Some((atom, "OH".to_owned()));
        assert!(!take_apply_shortcut(&doc.editor, &ctx));
        doc.editor.label_edit = None;
        doc.editor.molecule.remove_atom(atom);
        frame(&ctx, &mut doc, time + 0.1, Vec::new());
        assert!(!doc.mechanism.is_shown(), "it was for another drawing");
        settle(&ctx, &mut doc);
        assert!(!doc.mechanism.is_shown());
        assert_eq!(
            doc.mechanism.apply(&mut doc.editor),
            Err(Refusal::AtomsMissing)
        );
        assert!(!doc.editor.molecule.curly_arrows().any(|_| true));
    }

    /// Of two reactions, those whose arrows are selected.
    #[test]
    fn the_selected_reaction_gets_its_arrows() {
        let (mut mol, first) = drawn("[OH-].CBr>>CO.[Br-]");
        let (other, _) = drawn("[I-].CCl>>CI.[Cl-]");
        mol.insert(&other, [0.0, 12.0]);
        let both = reaction_arrows(&mol);
        let mut editor = ChemStructEditor::default();
        editor.molecule = mol;
        editor.selected_objects.insert(first);
        let mut preview = MechanismPreview::default();
        assert_eq!(preview.apply(&mut editor), Ok(1));
        assert!(editor.undo());
        editor.selected_objects = both.into_iter().collect();
        assert_eq!(preview.apply(&mut editor), Ok(2));
        assert_eq!(editor.molecule.curly_arrows().count(), 4);
    }
}
