//! A document's 3D state as a package (`.odchem`) keeps it, so the document opens again with
//! the same model: [`Saved3d`], made by [`super::Job::to_saved`] and turned back into a job by
//! [`super::Job::from_saved`]. A package writes it as two parts (see [`crate::io::package`]):
//!
//! - `model3d/model.mol`: [`Model3d::molfile`], which any chemistry program reads once it is
//!   taken out; opened here, it gives a file of an earlier version the charges and dative
//!   bonds its `meta.json` leaves out;
//! - `model3d/meta.json`: the rest ([`Saved3d::meta_json`]): the model's atoms and bonds (at
//!   full precision: the molfile rounds coordinates to 4 decimals), force field, energy,
//!   solvent and formula; what the model was generated from (the drawing's part, as
//!   [`part::structure`] gives it, and the atoms it started from), so
//!   [`super::Job::is_stale`] answers after opening as it did before saving; the force field
//!   and solvent chosen for the next run; the hand edit's restraints, dihedral
//!   interactions, fixed atom and switches; and the model's segments, left out when it has
//!   none (so a file without segments is written as before they existed).
//!
//! The undo/redo history, the selection and picked atoms, and the last edit's report are not
//! kept. Every field of the JSON may be left out (`#[serde(default)]`), so later versions can
//! add to it. What a later version may write that this one cannot use is left out rather than
//! failing the file (see [`Saved3d::from_parts`]): a restraint, dihedral interaction or
//! segment of a kind, a shape or values it does not have, or a fixed atom it cannot place, each
//! counted for the status bar; and what the model was generated from, read as none.

use std::collections::HashMap;

use chembuider_rs::Molecule;
use serde::{Deserialize, Deserializer, Serialize};

use super::edit::{Constraint, PeriodicTorsion};
use super::part::{self, Scope};
use super::segments::Segments;
use super::{Atom3d, Bond3d, ForceField, Model3d, Solvation};
use crate::serde_compat::Known;

/// A document's 3D model and what goes with it, as a package saves it.
#[derive(Debug, Clone, PartialEq)]
pub struct Saved3d {
    pub model: Model3d,
    /// The force field the next generation or optimisation uses ([`super::Job::force_field`]).
    pub force_field: ForceField,
    /// The solvent the next generation or optimisation uses ([`super::Job::solvation`]).
    pub solvation: Solvation,
    /// The drawing, or the part of it, the model was generated from, as [`part::structure`]
    /// gives it: what [`super::Job::is_stale`] compares the drawing with.
    pub source: Option<Molecule>,
    /// The part of the drawing the model is of (`None`: all of it).
    pub scope: Option<Scope>,
    /// The drawing atom each of the model's first atoms is, while the model still has the
    /// atoms and bonds it was generated with (see [`super::Job::drawing_atoms`]).
    pub atom_sources: Option<Vec<Option<u32>>>,
    /// The restraints for the next optimisation ([`super::Edit3d::constraints`]).
    pub constraints: Vec<Constraint>,
    /// The atom that must not move ([`super::Edit3d::anchor`]).
    pub anchor: Option<usize>,
    pub use_constraints: bool,
    pub lock_on_set: bool,
    /// The extra dihedral interactions in the model's energy
    /// ([`super::Edit3d::torsion_terms`]).
    pub torsion_terms: Vec<PeriodicTorsion>,
    pub use_torsion_terms: bool,
    /// The model's segments ([`super::Edit3d::segments`]).
    pub segments: Segments,
    /// The model's energy is that of an earlier geometry: it is computed again once opened.
    pub energy_stale: bool,
}

/// A [`Model3d`] as JSON, in `model3d/meta.json` and in a scan's part. Built and taken apart
/// field by field (no `..`), so a field added to [`Model3d`] does not compile until it is
/// saved or said not to be. The name is the molfile's, which goes with it: a part of its own
/// for the package's model, [`ModelJson::molfile`] for a scan's.
#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ModelJson {
    #[serde(skip_serializing_if = "Option::is_none")]
    molfile: Option<String>,
    force_field: ForceField,
    /// `null` for an energy that could not be computed (NaN), as serde_json writes it.
    #[serde(deserialize_with = "nan_for_null")]
    energy: f64,
    energy_unit: String,
    solvation: Solvation,
    formula: String,
    atoms: Vec<Atom3d>,
    bonds: Vec<Bond3d>,
}

impl Default for ModelJson {
    fn default() -> Self {
        Self {
            molfile: None,
            force_field: ForceField::default(),
            energy: f64::NAN,
            energy_unit: super::ENERGY_UNIT.to_owned(),
            solvation: Solvation::default(),
            formula: String::new(),
            atoms: Vec::new(),
            bonds: Vec::new(),
        }
    }
}

impl ModelJson {
    /// `model` without its molfile.
    fn of(model: Model3d) -> Self {
        let Model3d {
            atoms,
            bonds,
            force_field,
            energy,
            energy_unit,
            solvation,
            formula,
            name: _,
        } = model;
        Self {
            molfile: None,
            force_field,
            energy,
            energy_unit,
            solvation,
            formula,
            atoms,
            bonds,
        }
    }

    /// `model` with its molfile.
    pub(crate) fn with_molfile(model: Model3d) -> Self {
        Self {
            molfile: Some(model.molfile()),
            ..Self::of(model)
        }
    }

    /// The model, with what only its `molfile` says. `None` when that is not of its atoms, or
    /// a bond is of atoms it does not have.
    fn model(self, molfile: &str) -> Option<Model3d> {
        let Self {
            molfile: _,
            force_field,
            energy,
            energy_unit,
            solvation,
            formula,
            atoms,
            bonds,
        } = self;
        let n = atoms.len();
        let holds = n > 0
            && molfile_atom_count(molfile) == Some(n)
            && bonds.iter().all(|b| b.begin < n && b.end < n);
        holds.then(|| {
            let mut model = Model3d {
                atoms,
                bonds,
                force_field,
                energy,
                energy_unit,
                solvation,
                formula,
                name: String::new(),
            };
            model.complete_from(molfile);
            model
        })
    }

    /// The model of [`ModelJson::with_molfile`]; `None` when it does not hold together.
    pub(crate) fn model_and_molfile(mut self) -> Option<Model3d> {
        let molfile = self.molfile.take()?;
        self.model(&molfile)
    }
}

/// `model3d/meta.json`. Built and taken apart field by field (no `..`), so a field added to
/// [`Saved3d`] does not compile until it is saved or said not to be.
#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
struct Meta {
    #[serde(flatten)]
    model: ModelJson,
    /// The force field and solvent chosen for the next run; the model's own when left out.
    next_force_field: Option<ForceField>,
    next_solvation: Option<Solvation>,
    /// Only for telling whether the drawing has changed since: one that cannot be read (of a
    /// later version's shape) is none, and the model reads as stale (see
    /// [`super::Job::is_stale`]) but is not regenerated by itself.
    #[serde(deserialize_with = "crate::serde_compat::or_none")]
    source: Option<Molecule>,
    scope: Option<Scope>,
    atom_sources: Option<Vec<Option<u32>>>,
    /// Of the kinds this version has: one a later version added is left out, and counted.
    constraints: Known<Constraint>,
    anchor: Option<usize>,
    use_constraints: bool,
    lock_on_set: bool,
    /// Left out by a file saved before there were dihedral interactions: none, switched on.
    /// One this version cannot read (of a later version's kind) is left out, as a restraint is.
    torsion_terms: Known<PeriodicTorsion>,
    use_torsion_terms: bool,
    /// Left out when there are none, and by a file saved before there were segments. Segments
    /// that cannot be read (or do not fit the model) are left out, not the model with them.
    #[serde(skip_serializing_if = "MetaSegments::is_empty")]
    segments: MetaSegments,
    energy_stale: bool,
}

/// The segments as `meta.json` holds them: written as [`Segments`] is, read as
/// [`Segments::from_json`] reads them, counting the segments left out.
#[derive(Debug, Default)]
struct MetaSegments {
    segments: Segments,
    left_out: usize,
}

impl MetaSegments {
    fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }
}

impl Serialize for MetaSegments {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.segments.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for MetaSegments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (segments, left_out) = Segments::from_json(serde_json::Value::deserialize(d)?);
        Ok(Self { segments, left_out })
    }
}

impl Default for Meta {
    fn default() -> Self {
        let edit = super::Edit3d::default();
        Self {
            model: ModelJson::default(),
            next_force_field: None,
            next_solvation: None,
            source: None,
            scope: None,
            atom_sources: None,
            constraints: Known::default(),
            anchor: None,
            use_constraints: edit.use_constraints,
            lock_on_set: edit.lock_on_set,
            torsion_terms: Known::default(),
            use_torsion_terms: edit.use_torsion_terms,
            segments: MetaSegments::default(),
            energy_stale: false,
        }
    }
}

fn nan_for_null<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.unwrap_or(f64::NAN))
}

impl Saved3d {
    /// `model3d/meta.json`: everything but the molfile.
    pub fn meta_json(&self) -> Vec<u8> {
        let Saved3d {
            model,
            force_field: next_force_field,
            solvation: next_solvation,
            source,
            scope,
            atom_sources,
            constraints,
            anchor,
            use_constraints,
            lock_on_set,
            torsion_terms,
            use_torsion_terms,
            segments,
            energy_stale,
        } = self.clone();
        let meta = Meta {
            model: ModelJson::of(model),
            next_force_field: Some(next_force_field),
            next_solvation: Some(next_solvation),
            source,
            scope,
            atom_sources,
            constraints: constraints.into(),
            anchor,
            use_constraints,
            lock_on_set,
            torsion_terms: torsion_terms.into(),
            use_torsion_terms,
            segments: MetaSegments {
                segments,
                left_out: 0,
            },
            energy_stale,
        };
        serde_json::to_vec_pretty(&meta).expect("a 3D model's meta always serialises")
    }

    /// The saved state of `molfile` (`model3d/model.mol`) and `meta` (`model3d/meta.json`),
    /// and how many of its restraints, dihedral interactions and segments, and its fixed atom,
    /// were left out, for the status bar to say (see [`crate::io::package::Unread::Model3d`]).
    ///
    /// What is left out is what this version cannot use, as a later version may write it: one
    /// of a kind or shape it does not know, or one outside what it allows (an atom past the
    /// model's, a periodicity above [`super::edit::MAX_PERIODICITY`], a V or δ that is not a
    /// number), which a later version could allow. Refusing the file for one would refuse a
    /// later version's file for what this one only cannot edit. What the model was generated
    /// from, when it cannot be read, is none: the model reads as stale, and is not regenerated
    /// by itself (see [`super::Job::regenerate_if_stale`]).
    ///
    /// The error, for the message, says what does not hold: JSON that cannot be read, or a
    /// model whose atoms are not the molfile's (or bonds naming atoms it does not have).
    pub fn from_parts(molfile: String, meta: &[u8]) -> Result<(Self, usize), String> {
        let Meta {
            model,
            next_force_field,
            next_solvation,
            source,
            scope,
            atom_sources,
            constraints,
            anchor,
            use_constraints,
            lock_on_set,
            torsion_terms,
            use_torsion_terms,
            segments,
            energy_stale,
        } = serde_json::from_slice(meta).map_err(|e| e.to_string())?;
        let Some(model) = model.model(&molfile) else {
            return Err(t!("io.package.model3d_mismatch").to_owned());
        };
        let count = model.atoms.len();
        let mut left_out = constraints.left_out + torsion_terms.left_out + segments.left_out;
        let mut keep = |valid: bool| {
            left_out += usize::from(!valid);
            valid
        };
        let anchor = anchor.filter(|&a| keep(a < count));
        let constraints: Vec<Constraint> = constraints
            .items
            .into_iter()
            .filter(|c| keep(c.is_valid_for(count)))
            .collect();
        let torsion_terms: Vec<PeriodicTorsion> = torsion_terms
            .items
            .into_iter()
            .filter(|t| keep(t.is_valid_for(count)))
            .collect();
        let segments = segments.segments.normalized(count);
        let saved = Self {
            force_field: next_force_field.unwrap_or(model.force_field),
            solvation: next_solvation.unwrap_or(model.solvation),
            model,
            // As `part::structure` gives it: a molecule read from JSON has its id allocator
            // set past its ids, one built by `part::structure` the default one.
            source: source.map(|s| part::structure(&s, None)),
            scope,
            atom_sources,
            constraints,
            anchor,
            use_constraints,
            lock_on_set,
            torsion_terms,
            use_torsion_terms,
            segments,
            energy_stale,
        };
        Ok((saved, left_out))
    }

    /// Refer to `reread` — the drawing as the package's CDXML reads back — rather than to
    /// `live`, the drawing saved. The package's CDXML carries the drawing itself (its
    /// `ODC/Molecule` tag), so `reread` is `live` and this does nothing. Were the tag not used
    /// (the standard reading of the file differing from what was written), reading would
    /// number the atoms afresh and move the drawing on the page: the atoms the model names
    /// (its scope and atom sources) are then found again in `reread` by element and position.
    /// A model current with `live` is made current with `reread` (its source taken from it); a
    /// stale one keeps its source, and stays stale.
    pub fn rebase(&mut self, live: &Molecule, reread: &Molecule) {
        if live == reread {
            return;
        }
        let current = self
            .source
            .as_ref()
            .is_some_and(|s| *s == part::structure(live, self.scope.as_deref()));
        let map = atom_map(live, reread);
        let find = |id: u32| map.get(&id).copied();
        if let Some(scope) = &mut self.scope {
            *scope = scope.iter().filter_map(|&id| find(id)).collect();
            scope.sort_unstable();
        }
        if let Some(sources) = &mut self.atom_sources {
            for id in sources.iter_mut() {
                *id = id.and_then(find);
            }
        }
        if current {
            self.source = Some(part::structure(reread, self.scope.as_deref()));
        }
    }
}

/// The number of atoms a molfile's counts line gives (V2000, or V3000's `COUNTS`).
fn molfile_atom_count(molfile: &str) -> Option<usize> {
    let counts = molfile.lines().nth(3)?;
    if counts.contains("V3000") {
        molfile
            .lines()
            .find_map(|l| l.strip_prefix("M  V30 COUNTS "))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    } else {
        counts.get(..3)?.trim().parse().ok()
    }
}

/// Each atom of `live` (by id) to the atom of `reread` it is: the one of the same element at
/// the same place, once the whole drawing is moved as reading moved it (the corner of the
/// atoms' bounds to the corner of the read atoms'). An atom with none, or with two in reach,
/// is left out.
fn atom_map(live: &Molecule, reread: &Molecule) -> HashMap<u32, u32> {
    /// Far below a bond's length (about 1.5), far above CDX's rounding.
    const REACH: f32 = 1e-3;
    let corner = |m: &Molecule| {
        m.atoms.iter().fold([f32::INFINITY; 2], |c, a| {
            [c[0].min(a.pos[0]), c[1].min(a.pos[1])]
        })
    };
    let (from, to) = (corner(live), corner(reread));
    let shift = [to[0] - from[0], to[1] - from[1]];
    if !shift.iter().all(|s| s.is_finite()) {
        return HashMap::new();
    }
    let cell = |p: [f32; 2]| {
        (
            (p[0] / (2.0 * REACH)).floor() as i64,
            (p[1] / (2.0 * REACH)).floor() as i64,
        )
    };
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, a) in reread.atoms.iter().enumerate() {
        grid.entry(cell(a.pos)).or_default().push(i);
    }
    let mut map = HashMap::new();
    for a in &live.atoms {
        let p = [a.pos[0] + shift[0], a.pos[1] + shift[1]];
        let (cx, cy) = cell(p);
        let mut found = (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dy| (cx + dx, cy + dy)))
            .filter_map(|c| grid.get(&c))
            .flatten()
            .map(|&i| &reread.atoms[i])
            .filter(|b| {
                b.element == a.element
                    && (b.pos[0] - p[0]).abs() <= REACH
                    && (b.pos[1] - p[1]).abs() <= REACH
            });
        if let (Some(b), None) = (found.next(), found.next()) {
            map.insert(a.id, b.id);
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_atom_count_is_read_from_either_molfile_version() {
        let v2000 = "name\n  prog\n\n  9  8  0  0  0  0  0  0  0  0999 V2000\n";
        assert_eq!(molfile_atom_count(v2000), Some(9));
        let v3000 = "name\n  prog\n\n  0  0  0     0  0            999 V3000\n\
                     M  V30 BEGIN CTAB\nM  V30 COUNTS 1200 1199 0 0 0\n";
        assert_eq!(molfile_atom_count(v3000), Some(1200));
        assert_eq!(molfile_atom_count("too short"), None);
    }

    /// Atoms are found again in a drawing numbered afresh and moved, by element and place;
    /// two atoms on one spot are not told apart.
    #[test]
    fn atoms_are_found_again_after_renumbering_and_moving() {
        let mut live = Molecule::default();
        let gone = live.add_atom("N".to_owned(), [9.0, 9.0], 0);
        let c = live.add_atom("C".to_owned(), [0.5, 0.0], 0);
        let o = live.add_atom("O".to_owned(), [1.8, 0.75], 0);
        let a = live.add_atom("Cl".to_owned(), [4.0, 4.0], 0);
        let b = live.add_atom("Cl".to_owned(), [4.0, 4.0], 0);
        live.remove_atom(gone);
        let mut reread = Molecule::default();
        // Another order, other ids, moved by (3, 3).
        let o2 = reread.add_atom("O".to_owned(), [4.8, 3.75], 0);
        let c2 = reread.add_atom("C".to_owned(), [3.5000002, 3.0], 0);
        reread.add_atom("Cl".to_owned(), [7.0, 7.0], 0);
        reread.add_atom("Cl".to_owned(), [7.0, 7.0], 0);
        let map = atom_map(&live, &reread);
        assert_eq!(map.get(&c), Some(&c2));
        assert_eq!(map.get(&o), Some(&o2));
        assert_eq!(map.get(&a), None);
        assert_eq!(map.get(&b), None);
    }
}
