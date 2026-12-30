//! The mouse, the trackpad and the keys, on their way to what the app does with them.
//!
//! The views (the 2D editor, the 3D viewer, the assembly) do not read a device: they ask
//! [`map`], chembuider-rs's input interface, what the user wants of them. Which map that is, is
//! decided here for all of them. The mouse and the trackpad are apart in the recommended one
//! (`chembuider_rs::input`), so that tuning one leaves the other as it is; what the app
//! does otherwise than recommended belongs in a map of its own here.
//!
//! The shortcuts of the app and of its 3D and assembly views are here too. A text field's, a
//! menu's or a dialog's own keys (Enter, Escape) stay with it.
//!
//! How it all feels is recorded, and compared with the record by the tests: see "How the
//! controls feel" in `docs/DEVELOPMENT.md`.

use chembuider_rs::input::{Held, InputMap, Recommended};
use egui::{Key, KeyboardShortcut, Modifiers};

use crate::ui::{Command, ViewMode};

/// The input map of every view of the app.
pub fn map() -> &'static dyn InputMap {
    &Recommended
}

/// What the modifiers held at the end of the frame make of a click, a drag or a step.
pub fn held(ui: &egui::Ui) -> Held {
    chembuider_rs::input::held(map(), ui)
}

/// Take `key` with `modifiers`: whether it was pressed. One pressed with Shift or Alt as well
/// counts too, so the one with more modifiers is to be taken first.
fn take(input: &mut egui::InputState, modifiers: Modifiers, key: Key) -> bool {
    input.consume_shortcut(&KeyboardShortcut::new(modifiers, key))
}

/// The keys that the 3D and the assembly view share. (The 2D editor has its own,
/// [`InputMap::command`].)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ViewerKeys {
    pub undo: bool,
    pub redo: bool,
    /// Escape: clear the selection.
    pub escape: bool,
    /// Delete or Backspace.
    pub delete: bool,
}

impl ViewerKeys {
    /// Take those pressed this frame.
    pub fn take(ctx: &egui::Context) -> Self {
        ctx.input_mut(|i| {
            let redo = take(i, Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                || take(i, Modifiers::COMMAND, Key::Y);
            Self {
                redo,
                undo: take(i, Modifiers::COMMAND, Key::Z),
                escape: take(i, Modifiers::NONE, Key::Escape),
                delete: take(i, Modifiers::NONE, Key::Delete)
                    || take(i, Modifiers::NONE, Key::Backspace),
            }
        })
    }
}

/// Take the assembly view's M, which turns measuring on and off.
pub fn take_measure_key(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| take(i, Modifiers::NONE, Key::M))
}

/// Take the app's own shortcuts. The editor handles the rest (undo, copy, paste, fit, cleanup,
/// drawing keys) on its canvas, which only the drawing shows: in the 3D and assembly views its
/// keys do nothing (their viewers take [`ViewerKeys`]), except Ctrl+0, which frames the model
/// there as 全体表示 does.
pub fn take_app_keys(ctx: &egui::Context, view: ViewMode, out: &mut Vec<Command>) {
    // Ctrl+Shift+S before Ctrl+S: a shortcut without Shift also matches with it held.
    let table = [
        (
            Modifiers::COMMAND | Modifiers::SHIFT,
            Key::S,
            Command::SaveAs,
        ),
        (Modifiers::COMMAND, Key::S, Command::Save),
        (Modifiers::COMMAND, Key::N, Command::New),
        (Modifiers::COMMAND, Key::O, Command::Open),
        (Modifiers::COMMAND, Key::W, Command::CloseActive),
    ];
    ctx.input_mut(|i| {
        for (modifiers, key, command) in table {
            if take(i, modifiers, key) {
                out.push(command);
            }
        }
    });
    // Read, not taken, as the editor reads it in the drawing. (egui's own Ctrl+0, which put the
    // UI scale back to 100% too, is off: see `OpenDrawApp::prepare_context`.) Not while a field
    // is being typed in.
    if !view.is_drawing() && !ctx.text_edit_focused() && fit_pressed(ctx) {
        out.push(Command::FitView);
    }
}

/// Take Ctrl+L: the selected text is to be the label of a structure, or text again.
pub fn take_label_key(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| take(i, Modifiers::COMMAND, Key::L))
}

/// Whether Ctrl+0 was pressed (read, not taken).
pub fn fit_pressed(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        i.events.iter().any(|e| {
            matches!(e, egui::Event::Key { key: Key::Num0, pressed: true, modifiers, .. }
                if modifiers.command && !modifiers.shift && !modifiers.alt)
        })
    })
}

/// Take Ctrl++ (or Ctrl+=) and Ctrl+-: whether the UI is to be larger, and whether smaller.
pub fn take_ui_zoom_keys(ctx: &egui::Context) -> (bool, bool) {
    ctx.input_mut(|i| {
        let mut larger = false;
        for key in [Key::Plus, Key::Equals] {
            larger |= take(i, Modifiers::COMMAND, key);
        }
        (larger, take(i, Modifiers::COMMAND, Key::Minus))
    })
}

/// Take Ctrl+B and Ctrl+I: whether bold, and whether italic, was asked for.
pub fn take_format_keys(ctx: &egui::Context) -> (bool, bool) {
    ctx.input_mut(|i| {
        (
            take(i, Modifiers::COMMAND, Key::B),
            take(i, Modifiers::COMMAND, Key::I),
        )
    })
}
