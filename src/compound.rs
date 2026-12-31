//! Named structures and their labels ("1", "2a"), as far as the window goes: what is said of them, and the
//! menus' items. What they are is chembuider-rs's (`molecule::compound`).

use chembuider_rs::ChemStructEditor;
use chembuider_rs::molecule::{Compound, CompoundNotice, Molecule};
use chembuider_rs::reaction::MolecularFormula;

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

#[cfg(test)]
mod tests;
