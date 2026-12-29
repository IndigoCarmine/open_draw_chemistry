//! Named structures and their labels ("1", "2a"), as far as the window goes: what is said of them, and the
//! menus' items. What they are is chembuider-rs's (`molecule::compound`).

use chembuider_rs::ChemStructEditor;
use chembuider_rs::molecule::CompoundNotice;
use chembuider_rs::reaction::MolecularFormula;

use crate::ui::Command;

/// `notice` for the status bar.
pub fn message(notice: &CompoundNotice) -> String {
    match notice {
        CompoundNotice::LabelIsWhole(name) => t!("compound.label_is_whole", name = name),
        CompoundNotice::InItself(name) => t!("compound.in_itself", name = name),
        CompoundNotice::NameTaken(name) => t!("compound.name_taken", name = name),
        CompoundNotice::BadName(name) => t!("compound.bad_name", name = name.replace('\n', " ")),
        CompoundNotice::NotOneStructure => t!("compound.not_one").to_owned(),
        CompoundNotice::LabelOfLabel(name) => t!("compound.label_of_label", name = name),
        CompoundNotice::KeptApart(name) => t!("compound.kept_apart", name = name),
        CompoundNotice::Follows(name) => t!("compound.follows", name = name),
        CompoundNotice::Joined { kept, lost } => {
            t!("compound.joined", kept = kept, lost = lost)
        }
        CompoundNotice::NotInText { old, new } => t!("compound.not_in_text", old = old, new = new),
        CompoundNotice::Relinked(name) => t!("compound.relinked", name = name),
    }
}

/// What the label of atom `label` stands for, for the tip while the pointer is on it. `None` for
/// any other atom.
pub fn tip(editor: &ChemStructEditor, label: u32) -> Option<String> {
    let mol = &editor.molecule;
    let compound = mol.compound_of_label(label)?;
    let formula = MolecularFormula::of(&mol.structure_of(label)).plain();
    let name = &compound.name;
    Some(if mol.is_linked(compound) {
        t!("compound.tip", name = name, formula = formula)
    } else {
        t!("compound.tip_unlinked", name = name, formula = formula)
    })
}

/// What the menus offer of the labels in a drawing.
#[derive(Debug, Clone, Default)]
pub struct Items {
    /// The atom right-clicked on, and where on the page that was.
    pub atom: Option<u32>,
    pub at: Option<[f32; 2]>,
    pub can_name: bool,
    /// The names there are: the compound's id, the name, and whether its structure is there.
    pub names: Vec<(u32, String, bool)>,
    pub can_expand: bool,
}

impl Items {
    pub fn of(editor: &ChemStructEditor, atom: Option<u32>, at: Option<[f32; 2]>) -> Self {
        let mol = &editor.molecule;
        let name = |c: &chembuider_rs::molecule::Compound| (c.id, c.name.clone(), mol.is_linked(c));
        Self {
            atom,
            at,
            can_name: editor.can_name_structure(atom),
            names: mol.compounds().iter().map(name).collect(),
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
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (id, name, linked) in &self.names {
                        let text = if *linked {
                            name.clone()
                        } else {
                            t!("menu.structure.label_unlinked", name = name)
                        };
                        if ui.button(text).clicked() {
                            out.push(Command::PlaceLabel(*id, self.at));
                            ui.close();
                        }
                    }
                });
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

#[cfg(test)]
mod tests;
