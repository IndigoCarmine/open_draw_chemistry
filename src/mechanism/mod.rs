//! The curly arrows of a drawn reaction, worked out from its reactants and products.
//!
//! [`mapping`] finds which atom becomes which, [`search`] the elementary steps ([`steps`]) that
//! lead from one side to the other, and [`layout`] draws them: arrows on the reactants for a
//! reaction of one step, a row of intermediates for one of several.
//!
//! What comes out is the likeliest mechanism by simple rules, not a prediction: the user is
//! shown it and decides. Radicals and the reactions of metals are not covered.

pub mod layout;
pub mod mapping;
pub mod search;
pub mod state;
pub mod steps;
#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod tests;

use chembuider_rs::molecule::Molecule;

pub use layout::Proposal;
pub use state::Refusal;

use state::{El, Species};

/// The mechanism of the reaction of arrow `arrow` (an object's id) in `mol`, laid out.
pub fn propose(mol: &Molecule, arrow: u32) -> Result<Proposal, Refusal> {
    // A label is read as the structure it stands for. There is nothing to draw arrows on where it
    // is, so they go on the structures of a row.
    let resolved = mol.resolve_compounds();
    let mol = &*resolved.molecule;
    let solved = solve(mol, arrow)?;
    let of_label = |n: &state::Node| n.id.is_some_and(|id| resolved.owner.contains_key(&id));
    let in_row = solved.reactants.nodes.iter().any(of_label);
    layout::lay_out(mol, arrow, &solved, in_row)
}

/// A reaction and its mechanism, as electrons.
#[derive(Debug, Clone)]
pub struct Solved {
    pub reactants: Species,
    pub products: Species,
    pub goal: mapping::Goal,
    pub route: search::Route,
}

/// The structures of one side without those that can take no part (a counter-ion, a reagent
/// written as a label).
fn side(mol: &Molecule, structures: &[Vec<u32>]) -> Result<Species, Refusal> {
    let mut atoms = Vec::new();
    for s in structures {
        let one = Species::read(mol, s)?;
        if one.nodes.iter().any(|n| n.el != El::Inert) {
            atoms.extend(s);
        }
    }
    Species::read(mol, &atoms)
}

fn solve(mol: &Molecule, arrow: u32) -> Result<Solved, Refusal> {
    let arrow = mol
        .object_by_id(arrow)
        .and_then(|o| o.as_arrow())
        .ok_or(Refusal::NoReaction)?;
    let sides = mol.reaction_sides(Some(arrow));
    if sides.reactants.is_empty() || sides.products.is_empty() {
        return Err(Refusal::NoReaction);
    }
    let mut reactants = side(mol, &sides.reactants)?;
    let products = side(mol, &sides.products)?;
    if reactants.nodes.is_empty() || products.nodes.is_empty() {
        return Err(Refusal::NoReaction);
    }
    if already_drawn(mol, arrow.id, &sides.reactants, &reactants) {
        return Err(Refusal::AlreadyDrawn);
    }
    // A label or a metal that is part of a changing structure cannot be followed; one on both
    // sides is carried along by the mapping.
    let goals = mapping::goals(&reactants, &products)?;
    if goals.iter().any(|g| {
        g.changes(&reactants).is_empty()
            && !(0..reactants.heavy).any(|i| g.atom_changes(&reactants, i))
    }) {
        return Err(Refusal::NothingChanges);
    }
    let usable: Vec<mapping::Goal> = goals
        .into_iter()
        .filter(|g| {
            g.changes(&reactants)
                .iter()
                .all(|&(i, j)| [i, j].iter().all(|&k| reactants.nodes[k].el != El::Inert))
        })
        .collect();
    if usable.is_empty() {
        return Err(Refusal::Unsupported);
    }
    // Protons the products have and the reactants do not come from a work-up.
    let needed: usize = usable[0].hydrogens.iter().sum();
    let there = reactants.nodes.iter().filter(|n| n.el == El::H).count();
    if needed > there + 3 {
        return Err(Refusal::AtomsMissing);
    }
    let corner = reactants
        .nodes
        .iter()
        .map(|n| n.pos)
        .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1])])
        .unwrap_or_default();
    for k in there..needed {
        reactants.add_proton([corner[0] - 1.5 * (k - there + 1) as f32, corner[1]]);
    }
    // One more is tried when there is no way without (a hydride's work-up).
    for more in 0..=1 {
        if more > 0 {
            reactants.add_proton([corner[0] - 1.5, corner[1] - 1.5]);
        }
        if let Some((k, route)) = search::cheapest(&reactants, &usable) {
            return Ok(Solved {
                reactants,
                products,
                goal: usable[k].clone(),
                route,
            });
        }
    }
    Err(Refusal::NotFound)
}

/// Whether the reactants have curly arrows, or those of another arrow that are the same do (the
/// row of a mechanism drawn from this reaction).
fn already_drawn(mol: &Molecule, arrow: u32, here: &[Vec<u32>], species: &Species) -> bool {
    let pushed: Vec<u32> = mol.curly_arrows().flat_map(|c| c.atoms(mol)).collect();
    if pushed.is_empty() {
        return false;
    }
    let has_arrows = |s: &[Vec<u32>]| s.iter().flatten().any(|a| pushed.contains(a));
    if has_arrows(here) {
        return true;
    }
    let own = mapping::signature(species);
    mol.objects
        .iter()
        .filter_map(|o| o.as_arrow())
        .filter(|a| a.id != arrow)
        .any(|a| {
            let sides = mol.reaction_sides(Some(a));
            has_arrows(&sides.reactants)
                && side(mol, &sides.reactants).is_ok_and(|s| mapping::signature(&s) == own)
        })
}
