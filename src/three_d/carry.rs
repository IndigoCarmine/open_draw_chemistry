//! Carrying what names a model's atoms over to the model generated again from the drawing:
//! its segments, its fixed atom, its restraints and its dihedral interactions.
//!
//! A model generated from the drawing knows which drawing atom each of its first atoms is
//! ([`super::molfile::atom_sources`]) and which label each atom a label's expansion added came
//! from ([`super::molfile::label_sources`]); the hydrogens the model adds come after those, on
//! one of them. That gives each atom an identity in the drawing ([`Identity`]) that the model
//! generated again from the edited drawing shares for every atom still drawn, so what named
//! the old model's atoms can be renamed onto the new one's:
//!
//! - a segment takes the new atoms whose drawing atom (or label) was in it, the hydrogens on
//!   them with them; one left without atoms is let go, and its settings stay as they were;
//! - the fixed atom, a restraint or a dihedral interaction is kept when every atom it names is
//!   found again (a hydrogen by its heavy atom and its place among that atom's hydrogens, an
//!   atom of a label by the label, unchanged, and its place in it), and let go otherwise.

use std::collections::HashMap;

use chembuider_rs::Molecule;

use super::Model3d;
use super::edit::{self, Constraint, Edit3d, PeriodicTorsion};
use super::segments::Segments;

/// What a heavy atom of a model generated from the drawing is in the drawing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Heavy {
    /// The drawing's atom of this id (a label's own atom: the one it is attached by).
    Drawn(u32),
    /// The `nth` atom (in file order) the label atom `label`, reading `text`, was written out
    /// into besides its own.
    InLabel {
        label: u32,
        text: String,
        nth: usize,
    },
}

/// What one atom of a model generated from the drawing is: a heavy atom, or the `nth`
/// hydrogen the model added on one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    heavy: Heavy,
    hydrogen: Option<usize>,
}

/// What each atom of a model generated from the drawing is in the drawing.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Identity {
    /// Each atom's identity, by index; `None` for one the drawing does not name (a repeat
    /// unit's copies).
    keys: Vec<Option<Key>>,
    /// The drawing atom or label each atom is of (a hydrogen the model added: its heavy
    /// atom's), what a segment follows.
    owners: Vec<Option<u32>>,
}

impl Identity {
    /// The identity of `model`'s atoms, generated from `drawing` (the part of the drawing it
    /// was made of): `sources` the drawing atom each of its first atoms is, `labels` (when
    /// known) the label each of those came from.
    pub(super) fn of(
        model: &Model3d,
        sources: &[Option<u32>],
        labels: Option<&[Option<u32>]>,
        drawing: &Molecule,
    ) -> Self {
        let count = model.atoms.len();
        let written = sources.len().min(count);
        let labels = labels.filter(|l| l.len() == sources.len());
        let mut keys: Vec<Option<Key>> = vec![None; count];
        let mut owners: Vec<Option<u32>> = vec![None; count];
        let mut in_label: HashMap<u32, usize> = HashMap::new();
        for atom in 0..written {
            let label = labels.and_then(|l| l[atom]);
            let heavy = match (sources[atom], label) {
                (Some(id), _) => {
                    owners[atom] = Some(label.unwrap_or(id));
                    Heavy::Drawn(id)
                }
                (None, Some(label)) => {
                    owners[atom] = Some(label);
                    let nth = in_label.entry(label).or_default();
                    let text = drawing
                        .atom_by_id(label)
                        .map_or_else(String::new, |a| a.element.clone());
                    *nth += 1;
                    Heavy::InLabel {
                        label,
                        text,
                        nth: *nth - 1,
                    }
                }
                (None, None) => continue,
            };
            keys[atom] = Some(Key {
                heavy,
                hydrogen: None,
            });
        }
        // The hydrogens the model added, after the atoms written: each on the first of its
        // neighbours that is one of those, numbered in order on it.
        let graph = edit::graph(model);
        let mut on: HashMap<usize, usize> = HashMap::new();
        for atom in written..count {
            let Some(&heavy) = graph
                .neighbors(atom)
                .iter()
                .find(|&&n| n < written && keys[n].is_some())
            else {
                continue;
            };
            let nth = on.entry(heavy).or_default();
            keys[atom] = keys[heavy].as_ref().map(|k| Key {
                heavy: k.heavy.clone(),
                hydrogen: Some(*nth),
            });
            *nth += 1;
            owners[atom] = owners[heavy];
        }
        Self { keys, owners }
    }

    /// Each atom of `self` (the old model) as an atom of `next` (the new one): its index there,
    /// or `None` when `next` has no atom that is the same one of the drawing.
    fn map_onto(&self, next: &Identity) -> Vec<Option<usize>> {
        let mut index: HashMap<&Key, Option<usize>> = HashMap::new();
        for (atom, key) in next.keys.iter().enumerate() {
            if let Some(key) = key {
                // A key twice names no atom for certain.
                index
                    .entry(key)
                    .and_modify(|found| *found = None)
                    .or_insert(Some(atom));
            }
        }
        self.keys
            .iter()
            .map(|key| key.as_ref().and_then(|k| index.get(k).copied().flatten()))
            .collect()
    }

    /// `segments` (of the old model, `self`) on the model `next`: each atom of `next` in the
    /// segment its drawing atom or label was in — the segment the drawing atom itself (a
    /// label's own atom) was in, else the first one an atom the label was written out into
    /// was in. The hydrogens the model added go with their heavy atom.
    fn segments_onto(&self, segments: &Segments, next: &Identity) -> Segments {
        let mut of_owner: HashMap<u32, u32> = HashMap::new();
        let assigned = |atom: usize| segments.of_atom.get(atom).copied().flatten();
        // The drawing's own atoms first, then the other atoms of labels.
        for own in [true, false] {
            for (atom, key) in self.keys.iter().enumerate() {
                let (Some(key), Some(owner), Some(id)) = (key, self.owners[atom], assigned(atom))
                else {
                    continue;
                };
                let is_own = key.hydrogen.is_none() && key.heavy == Heavy::Drawn(owner);
                let in_label = key.hydrogen.is_none() && matches!(key.heavy, Heavy::InLabel { .. });
                if (own && is_own) || (!own && in_label) {
                    of_owner.entry(owner).or_insert(id);
                }
            }
        }
        let count = next.keys.len();
        Segments {
            of_atom: next
                .owners
                .iter()
                .map(|owner| owner.and_then(|o| of_owner.get(&o).copied()))
                .collect(),
            list: segments.list.clone(),
        }
        .normalized(count)
    }
}

/// What a running regeneration needs to carry over what named the old model's atoms.
#[derive(Debug, Clone, Default)]
pub(super) struct Pending {
    /// What each atom of the model being replaced is in the drawing; `None` when that is not
    /// known (a model read from a file, or one whose atoms were deleted by hand).
    pub old: Option<Identity>,
    /// The label each atom of the drawing written out for the new model came from (see
    /// [`super::molfile::label_sources`]).
    pub labels: Option<Vec<Option<u32>>>,
}

/// What a regenerated model keeps of the old one's segments, fixed atom, restraints and
/// dihedral interactions, and the panel's line saying so.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Carried {
    pub segments: Segments,
    pub anchor: Option<usize>,
    pub constraints: Vec<Constraint>,
    pub torsion_terms: Vec<PeriodicTorsion>,
    /// What was kept and what let go, and whether anything was.
    pub report: (String, bool),
}

/// Whether `edit` has anything that names its model's atoms to carry over.
pub(super) fn has_any(edit: &Edit3d) -> bool {
    !edit.segments.is_empty()
        || edit.anchor.is_some()
        || !edit.constraints.is_empty()
        || !edit.torsion_terms.is_empty()
}

/// What of `edit` (of the old model, whose atoms are `old`) carries over to the new model of
/// `count` atoms, `new`: by the drawing atom each atom is. Without the identity of either
/// model nothing does. `None` when `edit` has nothing to carry.
pub(super) fn carry(
    edit: &Edit3d,
    old: Option<&Identity>,
    new: Option<&Identity>,
    count: usize,
) -> Option<Carried> {
    if !has_any(edit) {
        return None;
    }
    let (map, segments) = match (old, new) {
        (Some(old), Some(new)) if new.keys.len() == count => {
            (old.map_onto(new), old.segments_onto(&edit.segments, new))
        }
        _ => (Vec::new(), Segments::default()),
    };
    let at = |i: usize| map.get(i).copied().flatten();
    let anchor = edit.anchor.and_then(at);
    let constraints: Vec<Constraint> = edit
        .constraints
        .iter()
        .filter_map(|c| c.remapped(&map))
        .collect();
    let torsion_terms: Vec<PeriodicTorsion> = edit
        .torsion_terms
        .iter()
        .filter_map(|t| t.remapped(&map))
        .collect();

    let counts = |kept: usize, all: usize| (kept, all - kept.min(all));
    let segment_counts = counts(segments.list.len(), edit.segments.list.len());
    let anchor_counts = counts(
        usize::from(anchor.is_some()),
        usize::from(edit.anchor.is_some()),
    );
    let constraint_counts = counts(constraints.len(), edit.constraints.len());
    let term_counts = counts(torsion_terms.len(), edit.torsion_terms.len());
    let items = |pick: fn((usize, usize)) -> usize| -> Vec<String> {
        let mut items = Vec::new();
        let n = pick(segment_counts);
        if n > 0 {
            items.push(tn!("three_d.job.carry_segments", n));
        }
        if pick(anchor_counts) > 0 {
            items.push(t!("three_d.job.carry_anchor").to_owned());
        }
        let n = pick(constraint_counts);
        if n > 0 {
            items.push(tn!("three_d.job.carry_restraints", n));
        }
        let n = pick(term_counts);
        if n > 0 {
            items.push(tn!("three_d.job.carry_interactions", n));
        }
        items
    };
    let separator = t!("three_d.job.carry_list_separator");
    let kept = items(|(kept, _)| kept).join(separator);
    let dropped = items(|(_, dropped)| dropped).join(separator);
    let message = match (kept.is_empty(), dropped.is_empty()) {
        (false, false) => t!(
            "three_d.job.carried_and_dropped",
            kept = kept,
            dropped = dropped
        ),
        (false, true) => t!("three_d.job.carried", kept = kept),
        _ => t!("three_d.job.dropped", dropped = dropped),
    };
    Some(Carried {
        segments,
        anchor,
        constraints,
        torsion_terms,
        report: (message, !dropped.is_empty()),
    })
}
