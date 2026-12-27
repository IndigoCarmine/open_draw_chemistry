//! Changes made in the 書式 popovers apply as they are made, and one gesture is one undo step.
//!
//! A gesture is one press of the pointer (a slider dragged from press to release, a colour
//! dragged across the colour square) or one visit to a text field (from the moment it takes the
//! keyboard to the moment it lets go). Each change it makes reaches the drawing at once, as
//! [`Command::Live`]: the first one makes the undo step the way a click would, and each one
//! after it puts the drawing back to the state before the gesture (the top of the undo history)
//! and makes its own change from there, so the editor finds nothing new to record. A click on a
//! common colour, a width or a checkbox is a step of its own, as before.

use std::mem::Discriminant;

use chembuider_rs::ChemStructEditor;
use chembuider_rs::molecule::Molecule;

use super::Command;
use super::appearance;

/// One gesture on a control (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Gesture(u64);

impl Gesture {
    /// The press of the pointer under way, if a button is down: a drag from its press to its
    /// release.
    pub fn of_press(ui: &egui::Ui) -> Option<Self> {
        ui.input(|i| i.pointer.press_start_time())
            .map(|t| Self(egui::Id::unique(("odc_press", t.to_bits())).value()))
    }

    /// The visit to the text field `id` that began at `since` (egui's clock, in seconds).
    pub fn of_field(id: egui::Id, since: f64) -> Self {
        Self(id.with(("odc_field", since.to_bits())).value())
    }
}

/// A change made in a control, and the gesture it is part of (`None`: a click, a step of its
/// own).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub gesture: Option<Gesture>,
}

impl Change {
    /// A change of its own: a click, a key.
    pub const STEP: Change = Change { gesture: None };

    /// A change by the pointer: part of the press under way, if a button is down.
    pub fn by_press(ui: &egui::Ui) -> Self {
        Self {
            gesture: Gesture::of_press(ui),
        }
    }

    /// `command`, as made by this change.
    pub fn command(self, command: Command) -> Command {
        match self.gesture {
            Some(gesture) => Command::Live(gesture, Box::new(command)),
            None => command,
        }
    }
}

/// The undo step a gesture's changes go into.
#[derive(Debug, Clone)]
pub struct LiveStep {
    gesture: Gesture,
    /// The kind of command (a line colour, a shadow…): one gesture makes one kind.
    kind: Discriminant<Command>,
    /// The drawing before the gesture, which the editor put on its undo history.
    before: Molecule,
    /// The drawing after the gesture's last change.
    after: Molecule,
}

/// Carry out the 書式 `command` made by `gesture` on `editor`, joining the undo step `step`
/// holds when it is the same gesture's and nothing has changed the drawing since. Returns the
/// status-bar message ([`appearance::run`]'s).
pub fn run(
    editor: &mut ChemStructEditor,
    step: &mut Option<LiveStep>,
    gesture: Gesture,
    command: &Command,
) -> Option<&'static str> {
    let kind = std::mem::discriminant(command);
    let continues = step.as_ref().is_some_and(|s| {
        s.gesture == gesture
            && s.kind == kind
            && editor.molecule == s.after
            && editor.undo_stack.back() == Some(&s.before)
    });
    match step.as_ref() {
        // Back to the drawing before the gesture, which is the top of the undo history, so
        // the change below makes no undo step of its own.
        Some(_) if continues => _ = editor.restart_step(),
        _ => *step = None,
    }
    let before = editor.molecule.clone();
    let message = appearance::run(editor, command)?;
    // The layout frames follow now, in this step, not on the next frame: the drawing is compared
    // with `after` before that.
    editor.update_layouts();
    match step {
        Some(s) => s.after = editor.molecule.clone(),
        None if editor.molecule != before && editor.undo_stack.back() == Some(&before) => {
            *step = Some(LiveStep {
                gesture,
                kind,
                before,
                after: editor.molecule.clone(),
            });
        }
        None => {}
    }
    Some(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::appearance::tests::phenol;

    fn gesture(n: u64) -> Gesture {
        Gesture(n)
    }

    /// A drag of the width slider over many frames is one undo step, which takes the whole
    /// drag back; the next drag is a step of its own.
    #[test]
    fn a_continuous_edit_is_one_undo_step() {
        let mut editor = ChemStructEditor::default();
        let (ring, ..) = phenol(&mut editor);
        editor.selected_atoms = ring.iter().copied().collect();
        let start = editor.molecule.clone();
        let mut step = None;
        for k in 0..20 {
            let width = 0.6 + 0.05 * k as f32;
            let command = Command::LineWidth(Some(width));
            run(&mut editor, &mut step, gesture(1), &command);
        }
        assert_eq!(editor.undo_stack.len(), 1, "one drag, one undo step");
        let widths: Vec<_> = editor.molecule.bonds.iter().map(|b| b.width).collect();
        assert_eq!(
            widths
                .iter()
                .filter(|w| **w == Some(0.6 + 0.05 * 19.0))
                .count(),
            6
        );
        assert!(editor.redo_stack.is_empty());

        // Another drag, another step.
        let after_first = editor.molecule.clone();
        for width in [1.0, 1.2, 1.4] {
            run(
                &mut editor,
                &mut step,
                gesture(2),
                &Command::LineWidth(Some(width)),
            );
        }
        assert_eq!(editor.undo_stack.len(), 2);
        assert!(editor.undo());
        assert_eq!(editor.molecule, after_first);
        assert!(editor.undo());
        assert_eq!(editor.molecule, start);
    }

    /// The same gesture after something else changed the drawing (an undo, another command)
    /// starts a step of its own rather than undoing that change.
    #[test]
    fn a_gesture_does_not_swallow_other_changes() {
        let mut editor = ChemStructEditor::default();
        let (ring, ..) = phenol(&mut editor);
        editor.selected_atoms = ring.iter().copied().collect();
        let mut step = None;
        let red = Command::LineColor(Some([255, 0, 0, 255]));
        run(&mut editor, &mut step, gesture(7), &red);
        // A click elsewhere, a step of its own.
        assert!(editor.set_selected_bond_width(Some(2.0)));
        let blue = Command::LineColor(Some([0, 0, 255, 255]));
        run(&mut editor, &mut step, gesture(7), &blue);
        assert_eq!(editor.undo_stack.len(), 3);
        assert!(
            editor
                .molecule
                .bonds
                .iter()
                .take(6)
                .all(|b| b.width == Some(2.0))
        );

        // Another kind of command in the same press is a step of its own too.
        let mut editor = ChemStructEditor::default();
        let (ring, ..) = phenol(&mut editor);
        editor.selected_atoms = ring.iter().copied().collect();
        let mut step = None;
        run(&mut editor, &mut step, gesture(8), &red);
        run(
            &mut editor,
            &mut step,
            gesture(8),
            &Command::LineWidth(Some(2.0)),
        );
        assert_eq!(editor.undo_stack.len(), 2);
    }

    /// A change that changes nothing (nothing selected to take it) makes no step.
    #[test]
    fn nothing_to_change_makes_no_step() {
        let mut editor = ChemStructEditor::default();
        phenol(&mut editor);
        let mut step = None;
        let message = run(
            &mut editor,
            &mut step,
            gesture(3),
            &Command::LineColor(Some([1, 2, 3, 255])),
        );
        assert_eq!(message, Some(t!("format.status.no_bonds")));
        assert!(editor.undo_stack.is_empty());
        assert!(step.is_none());
    }
}
