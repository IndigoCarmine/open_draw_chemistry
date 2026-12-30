//! Named structures and their labels ("1", "2a"), as far as the window goes: what is said of them, and the
//! menus' items. What they are is chembuider-rs's (`molecule::compound`).

use chembuider_rs::ChemStructEditor;
use chembuider_rs::molecule::{Compound, CompoundNotice, Molecule};
use chembuider_rs::reaction::MolecularFormula;

use crate::ui::Command;

/// `notice` for the status bar.
pub fn message(notice: &CompoundNotice) -> String {
    match notice {
        CompoundNotice::LabelIsWhole(name) => t!("compound.label_is_whole", name = name),
        CompoundNotice::NameTaken(name) => t!("compound.name_taken", name = name),
        CompoundNotice::BadName(name) => t!("compound.bad_name", name = name.replace('\n', " ")),
        CompoundNotice::NotOneStructure => t!("compound.not_one").to_owned(),
        CompoundNotice::LabelOfLabel(name) => t!("compound.label_of_label", name = name),
        CompoundNotice::KeptApart(name) => t!("compound.kept_apart", name = name),
        CompoundNotice::Follows(name) => t!("compound.follows", name = name),
        CompoundNotice::Joined { kept, lost } => {
            t!("compound.joined", kept = kept, lost = lost)
        }
        CompoundNotice::OffArrow => t!("compound.off_arrow").to_owned(),
        CompoundNotice::Relinked(name) => t!("compound.relinked", name = name),
    }
}

/// What the label of atom `label` stands for, for the tip while the pointer is on it. `None` for
/// any other atom.
pub fn tip(editor: &ChemStructEditor, label: u32) -> Option<String> {
    let mol = &editor.molecule;
    let compound = mol.compound_of_label(label)?;
    Some(tip_of(mol, compound, &mol.structure_of(label)))
}

/// What the labels in the text `text` stand for, likewise. `None` for a text without.
pub fn text_tip(editor: &ChemStructEditor, text: u32) -> Option<String> {
    let mol = &editor.molecule;
    let compounds = mol.compounds_named(mol.object_by_id(text)?.as_text()?);
    let of = |id: u32| {
        let compound = mol.compound_by_id(id)?;
        Some(tip_of(mol, compound, &*mol.compound_structure(id)?))
    };
    let tips: Vec<String> = compounds.into_iter().filter_map(of).collect();
    (!tips.is_empty()).then(|| tips.join("\n"))
}

fn tip_of(mol: &Molecule, compound: &Compound, structure: &Molecule) -> String {
    let formula = MolecularFormula::of(structure).plain();
    let name = &compound.name;
    if mol.is_linked(compound) {
        t!("compound.tip", name = name, formula = formula)
    } else {
        t!("compound.tip_unlinked", name = name, formula = formula)
    }
}

/// The names that a drawing's structures have: the compound's id, the name, and whether its structure is there.
pub type Names = Vec<(u32, String, bool)>;

pub fn names(editor: &ChemStructEditor) -> Names {
    let mol = &editor.molecule;
    let name = |c: &Compound| (c.id, c.name.clone(), mol.is_linked(c));
    mol.compounds().iter().map(name).collect()
}

/// The `names` as a menu's items; the one that was chosen.
pub fn name_items(ui: &mut egui::Ui, names: &Names) -> Option<u32> {
    let mut chosen = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        for (id, name, linked) in names {
            let text = if *linked {
                name.clone()
            } else {
                t!("menu.structure.label_unlinked", name = name)
            };
            if ui.button(text).clicked() {
                chosen = Some(*id);
                ui.close();
            }
        }
    });
    chosen
}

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

#[cfg(test)]
mod tests;
