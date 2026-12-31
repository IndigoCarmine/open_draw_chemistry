//! The app's own shortcuts, as the commands they are.

use egui::{Key, Modifiers};

use super::{Command, ViewMode};
use crate::input::{fit_pressed, take};

/// Take the app's own shortcuts. The editor handles the rest (undo, copy, paste, fit, cleanup,
/// drawing keys) on its canvas, which only the drawing shows: in the 3D and assembly views its
/// keys do nothing (their viewers take [`crate::input::ViewerKeys`]), except Ctrl+0, which frames the model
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
        (
            Modifiers::COMMAND | Modifiers::SHIFT,
            Key::E,
            Command::ExportShown,
        ),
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
