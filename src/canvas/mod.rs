//! What the drawing's canvas has beside chembuider-rs's editor widget: tools of the app's own and
//! the curly arrows it suggests. A document holds them with its editor.

pub mod canvas_tools;
pub mod mechanism_preview;

use chembuider_rs::ChemStructEditor;

/// Whether nothing at all is selected, a layout frame neither: what a command for the selection
/// takes as the whole drawing.
pub fn nothing_selected(editor: &ChemStructEditor) -> bool {
    editor.selected_atoms.is_empty()
        && editor.selected_bonds.is_empty()
        && editor.selected_objects.is_empty()
        && editor.selected_layout().is_none()
}
