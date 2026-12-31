//! The menus' items for named structures and their labels (see [`crate::compound`]).

use chembuider_rs::ChemStructEditor;

use super::Command;
use crate::compound::{Names, name_items, names};

/// What the menus offer of the labels in a drawing.
#[derive(Debug, Clone, Default)]
pub struct Items {
    /// The atom right-clicked on, and where on the page that was.
    pub atom: Option<u32>,
    pub at: Option<[f32; 2]>,
    pub can_name: bool,
    pub names: Names,
    pub can_expand: bool,
}

impl Items {
    pub fn of(editor: &ChemStructEditor, atom: Option<u32>, at: Option<[f32; 2]>) -> Self {
        Self {
            atom,
            at,
            can_name: editor.can_name_structure(atom),
            names: names(editor),
            can_expand: !editor.labels_meant(atom).is_empty(),
        }
    }

    /// For the 構造 menu and the canvas's right-click menu.
    pub fn show(&self, ui: &mut egui::Ui, out: &mut Vec<Command>) {
        let tip = t!("menu.structure.name_structure_tip");
        let button = egui::Button::new(t!("menu.structure.name_structure"));
        if ui
            .add_enabled(self.can_name, button)
            .on_hover_text(tip)
            .on_disabled_hover_text(tip)
            .clicked()
        {
            out.push(Command::NameStructure(self.atom));
            ui.close();
        }
        ui.add_enabled_ui(!self.names.is_empty(), |ui| {
            let menu = ui.menu_button(t!("menu.structure.place_label"), |ui| {
                if let Some(id) = name_items(ui, &self.names) {
                    out.push(Command::PlaceLabel(id, self.at));
                }
            });
            menu.response
                .on_disabled_hover_text(t!("menu.structure.no_labels"));
        });
        let tip = t!("menu.structure.label_to_structure_tip");
        let button = egui::Button::new(t!("menu.structure.label_to_structure"));
        if ui
            .add_enabled(self.can_expand, button)
            .on_hover_text(tip)
            .on_disabled_hover_text(tip)
            .clicked()
        {
            out.push(Command::LabelToStructure(self.atom));
            ui.close();
        }
    }
}
