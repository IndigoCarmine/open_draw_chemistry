//! Which part of a drawing becomes a 3D model: the drawing's molecules (connected components)
//! and the sub-drawing holding some of them.
//!
//! 3D化 on the canvas turns one molecule of a drawing into a model — the molecules holding the
//! selected atoms, or the one under the pointer. The [`super::Job`] remembers that part by the
//! atom ids it started from ([`Scope`]) and tells whether it is stale by extracting the same part
//! of the current drawing again ([`structure`]), so editing another molecule of the drawing, or
//! restyling its own, leaves the model current while growing, shrinking or changing its own
//! molecule makes it stale.
//!
//! The label of a named structure (`chembuider_rs::molecule::compound`) is that structure in
//! every part cut here ([`scoped`], [`structure`]), so its model is stale once the structure
//! is edited, wherever on the page that is.

use std::collections::{BTreeSet, HashMap};

use chembuider_rs::molecule::{Bracket, BracketShape, PageObject};
use chembuider_rs::{Atom, Bond, DoublePosition, Molecule};

/// The part of a drawing a model is made from: the molecules holding these atoms (every atom
/// of those molecules when the model was made, sorted). Kept as atom ids rather than as the
/// molecules themselves, so the part can be found again in an edited drawing — even after
/// some of its atoms are deleted.
pub type Scope = Vec<u32>;

/// The ids of every atom bonded, directly or through others, to one of `seeds`: the molecules
/// they belong to. Seeds not in the drawing are ignored.
pub fn components(drawing: &Molecule, seeds: &[u32]) -> BTreeSet<u32> {
    let mut neighbours: HashMap<u32, Vec<u32>> = HashMap::new();
    for bond in &drawing.bonds {
        neighbours.entry(bond.begin).or_default().push(bond.end);
        neighbours.entry(bond.end).or_default().push(bond.begin);
    }
    let mut found = BTreeSet::new();
    let mut stack: Vec<u32> = seeds
        .iter()
        .copied()
        .filter(|&id| drawing.atom_by_id(id).is_some())
        .collect();
    while let Some(id) = stack.pop() {
        if found.insert(id) {
            stack.extend(
                neighbours
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .filter(|n| !found.contains(n)),
            );
        }
    }
    found
}

/// The part of `drawing` made of the atoms in `atoms` and the bonds between them; atoms keep
/// their ids. Ring shading entirely inside the part is kept.
///
/// The part is built afresh rather than cut from a clone, so it depends only on those atoms
/// and bonds: the drawing's id allocator (which counts every atom ever added, and takes part
/// in `==`) is not carried over. The part is for reading, not for adding to.
pub fn extract(drawing: &Molecule, atoms: &BTreeSet<u32>) -> Molecule {
    let mut part = Molecule::default();
    part.name = drawing.name.clone();
    part.atoms = drawing
        .atoms
        .iter()
        .filter(|a| atoms.contains(&a.id))
        .cloned()
        .collect();
    part.bonds = drawing
        .bonds
        .iter()
        .filter(|b| atoms.contains(&b.begin) && atoms.contains(&b.end))
        .cloned()
        .collect();
    part.ring_fills = drawing
        .ring_fills
        .iter()
        .filter(|f| f.atoms.iter().all(|id| atoms.contains(id)))
        .cloned()
        .collect();
    // Brackets go with their atoms: they change what the part is (a polymer's repeat unit).
    part.objects = drawing
        .objects
        .iter()
        .filter(|o| {
            o.as_bracket()
                .is_some_and(|b| b.atoms.iter().any(|id| atoms.contains(id)))
        })
        .cloned()
        .collect();
    part
}

/// The first id an atom or bond gets that is put in for a label: far past any a drawing gives,
/// so that it is no other atom of the drawing's, and the same whatever else was drawn since.
const PUT_IN: u32 = 1 << 31;

/// The molecules of `drawing` holding the atoms of `scope`, as they are now (the whole drawing
/// for no scope), a label as the structure it stands for. Empty when none of them is left.
pub fn scoped(drawing: &Molecule, scope: Option<&[u32]>) -> Molecule {
    let part = match scope {
        None => std::borrow::Cow::Borrowed(drawing),
        Some(seeds) => {
            let atoms = components(drawing, seeds);
            let mut part = extract(drawing, &atoms);
            if part.atoms.iter().any(|a| a.compound.is_some()) {
                // With what its labels stand for.
                let ids: Vec<u32> = atoms.into_iter().collect();
                let mut whole = drawing.substructure(&ids);
                (whole.name, whole.ring_fills, whole.objects) =
                    (part.name, part.ring_fills, part.objects);
                part = whole;
            }
            std::borrow::Cow::Owned(part)
        }
    };
    if !part.has_labels() {
        return part.into_owned();
    }
    part.resolve_compounds_from(PUT_IN).molecule.into_owned()
}

/// What the model of `scope` of `drawing` is built from ([`scoped`]), as chemistry and
/// geometry only: each atom's id, label, position, depth, charge and whether it is a group's
/// hydrogen; each bond's atoms, order and stereo; and the brackets' meaning (atoms, usage,
/// label, how the units join). How it is drawn is left out: colours, line widths, shadows,
/// ring shading, the side of a double bond's second line, the bracket marks' shape, and the
/// texts, arrows and tables on the page. [`super::Job`] compares this to tell whether its model
/// is stale, so restyling the drawing leaves the model current while any change to what the
/// model is of makes it stale.
///
/// Atoms, bonds and brackets are built field by field rather than cloned, so a field the library
/// adds to one of them does not compile until it is sorted into one side or the other.
pub fn structure(drawing: &Molecule, scope: Option<&[u32]>) -> Molecule {
    let part;
    let part = match scope {
        None if !drawing.has_labels() => drawing,
        _ => {
            part = scoped(drawing, scope);
            &part
        }
    };
    let mut built = Molecule::default();
    built.name = part.name.clone();
    built.atoms = part
        .atoms
        .iter()
        .map(|a| Atom {
            id: a.id,
            element: a.element.clone(),
            pos: a.pos,
            z: a.z,
            charge: a.charge,
            group_h: a.group_h,
            // A label that stands for nothing, which there is no model of.
            compound: a.compound,
            // How it is drawn.
            color: None,
            shadow: None,
            label_style: Default::default(),
        })
        .collect();
    built.bonds = part
        .bonds
        .iter()
        .map(|b| Bond {
            id: b.id,
            begin: b.begin,
            end: b.end,
            order: b.order.clone(),
            stereo: b.stereo.clone(),
            // How it is drawn.
            double_position: DoublePosition::default(),
            color: None,
            width: None,
            line_style: Default::default(),
            line_params: Default::default(),
            underlay: None,
        })
        .collect();
    built.objects = part
        .brackets()
        .map(|b| {
            PageObject::Bracket(Bracket {
                id: b.id,
                atoms: b.atoms.clone(),
                usage: b.usage,
                label: b.label.clone(),
                repeat_pattern: b.repeat_pattern,
                source: b.source,
                // How it is drawn.
                shape: BracketShape::default(),
            })
        })
        .collect();
    built
}

/// What 3D化 turns into a model, given the canvas's selection and the atom right-clicked on:
/// the molecules holding the selected atoms, else the molecule clicked on, else the whole
/// drawing (`Some(None)`). `None` when there is nothing drawn.
///
/// A part that is the whole drawing anyway is returned as `Some(None)`, so the model tracks
/// the drawing as a whole.
pub fn target(
    drawing: &Molecule,
    selected: impl IntoIterator<Item = u32>,
    clicked: Option<u32>,
) -> Option<Option<Scope>> {
    if drawing.atoms.is_empty() {
        return None;
    }
    let mut seeds: Vec<u32> = selected
        .into_iter()
        .filter(|&id| drawing.atom_by_id(id).is_some())
        .collect();
    if seeds.is_empty() {
        seeds.extend(clicked.filter(|&id| drawing.atom_by_id(id).is_some()));
    }
    if seeds.is_empty() {
        return Some(None);
    }
    let atoms = components(drawing, &seeds);
    if atoms.len() == drawing.atoms.len() {
        return Some(None);
    }
    Some(Some(atoms.into_iter().collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chembuider_rs::BondOrder;

    /// Ethanol (C–C–O) and, apart from it, methylamine (C–N). Returns the drawing and the
    /// ids [c1, c2, o, c3, n].
    fn two_molecules() -> (Molecule, [u32; 5]) {
        let mut mol = Molecule::default();
        let c1 = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let c2 = mol.add_atom("C".to_owned(), [1.3, 0.0], 0);
        let o = mol.add_atom("O".to_owned(), [2.0, 1.0], 0);
        mol.add_bond(c1, c2, BondOrder::Single);
        mol.add_bond(c2, o, BondOrder::Single);
        let c3 = mol.add_atom("C".to_owned(), [10.0, 0.0], 0);
        let n = mol.add_atom("N".to_owned(), [11.3, 0.0], 0);
        mol.add_bond(c3, n, BondOrder::Single);
        (mol, [c1, c2, o, c3, n])
    }

    #[test]
    fn the_selection_picks_the_molecules_holding_it() {
        let (mol, [c1, c2, o, c3, n]) = two_molecules();
        // One selected atom brings its whole molecule.
        let scope = target(&mol, [o], None).unwrap().unwrap();
        assert_eq!(scope, vec![c1, c2, o]);
        let part = scoped(&mol, Some(&scope));
        let ids: BTreeSet<u32> = part.atoms.iter().map(|a| a.id).collect();
        assert_eq!(ids, BTreeSet::from([c1, c2, o]));
        assert_eq!(part.bonds.len(), 2);
        // The selection wins over the atom clicked on.
        assert_eq!(target(&mol, [c2], Some(n)), Some(Some(vec![c1, c2, o])));
        // Atoms of both molecules selected: that is the whole drawing.
        assert_eq!(target(&mol, [c1, c3], None), Some(None));
    }

    #[test]
    fn without_a_selection_the_molecule_clicked_on_is_taken() {
        let (mol, [_, _, _, c3, n]) = two_molecules();
        let scope = target(&mol, [], Some(n)).unwrap().unwrap();
        let part = scoped(&mol, Some(&scope));
        let ids: BTreeSet<u32> = part.atoms.iter().map(|a| a.id).collect();
        assert_eq!(ids, BTreeSet::from([c3, n]));
        assert_eq!(part.bonds.len(), 1);
        // Clicked on nothing (or an atom since deleted): the whole drawing.
        assert_eq!(target(&mol, [], None), Some(None));
        assert_eq!(target(&mol, [999], Some(998)), Some(None));
    }

    #[test]
    fn an_empty_drawing_has_nothing_to_turn_into_3d() {
        assert_eq!(target(&Molecule::default(), [], None), None);
        assert_eq!(target(&Molecule::default(), [1], Some(2)), None);
    }

    #[test]
    fn a_single_molecule_drawing_is_taken_whole() {
        let mut mol = Molecule::default();
        let a = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let b = mol.add_atom("O".to_owned(), [1.3, 0.0], 0);
        mol.add_bond(a, b, BondOrder::Single);
        assert_eq!(target(&mol, [a], Some(b)), Some(None));
        assert_eq!(scoped(&mol, None), mol);
    }

    /// The part found again in an edited drawing: unchanged by edits elsewhere, changed by
    /// edits to its own molecule.
    #[test]
    fn the_part_follows_its_own_molecule_only() {
        let (mut mol, [c1, c2, o, c3, _]) = two_molecules();
        let scope = vec![c1, c2, o];
        let before = scoped(&mol, Some(&scope));

        // Another molecule edited: the part is the same.
        let far = mol.add_atom("Cl".to_owned(), [12.0, 0.0], 0);
        mol.add_bond(c3, far, BondOrder::Single);
        assert_eq!(scoped(&mol, Some(&scope)), before);

        // Its own molecule grows: it differs.
        let mut grown = mol.clone();
        let extra = grown.add_atom("N".to_owned(), [3.0, 1.0], 0);
        grown.add_bond(o, extra, BondOrder::Single);
        assert_ne!(scoped(&grown, Some(&scope)), before);

        // Joined to the other molecule: it differs.
        let mut joined = mol.clone();
        joined.add_bond(c2, c3, BondOrder::Single);
        assert_ne!(scoped(&joined, Some(&scope)), before);

        // One of its atoms deleted: the rest is still found, and differs.
        let mut gone = mol.clone();
        gone.remove_atom(o);
        let rest = scoped(&gone, Some(&scope));
        assert_eq!(rest.atoms.len(), 2);
        assert_ne!(rest, before);
    }

    /// The structure leaves out how the drawing looks and keeps what it is: a double bond's
    /// side, the bracket marks' shape and a text on the page make no difference; the bracket's
    /// label (its repeat count) does.
    #[test]
    fn the_structure_is_what_the_drawing_is_not_how_it_looks() {
        use chembuider_rs::molecule::BracketUsage;
        let (mut mol, [c1, c2, o, ..]) = two_molecules();
        let bracket = mol
            .add_bracket(&[c1, c2].into(), BracketUsage::MultipleGroup)
            .unwrap();
        let before = structure(&mol, None);
        fn bracket_mut(m: &mut Molecule, id: u32) -> &mut Bracket {
            match m.object_by_id_mut(id) {
                Some(PageObject::Bracket(b)) => b,
                _ => panic!("no bracket"),
            }
        }

        let mut restyled = mol.clone();
        restyled.bonds[0].double_position = DoublePosition::Left;
        bracket_mut(&mut restyled, bracket).shape = BracketShape::Round;
        restyled.add_text([0.0, 5.0], "ethanol");
        assert_eq!(structure(&restyled, None), before);
        assert_eq!(
            structure(&restyled, Some(&[o])),
            structure(&mol, Some(&[o]))
        );

        let mut counted = mol.clone();
        bracket_mut(&mut counted, bracket).label = "3".to_owned();
        assert_ne!(structure(&counted, None), before);
    }
}
