//! Turning a [`Design`] into atoms: every placed molecule's atoms moved into place, with the
//! monomer's bonds copied (never perceived) and each atom's molecule recorded.
//!
//! [`AssemblyState::built`] keeps the last result and rebuilds only when the state's revision
//! changes — sp_builder's "rebuild when the graph signature changes" — so the viewer and the
//! panel can ask for it every frame.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use super::math::{Cell, Vec3};
use super::model::{AssemblyState, Crystal, Design, MAX_ATOMS, MAX_BONDS, OrientError, SizeBound};
use crate::geometry::grid::Periodic;
use crate::three_d::interactions::{self, Atoms, Interactions, Options};
use crate::three_d::{Atom3d, Bond3d, Segments};

/// A built assembly. Molecules are contiguous runs of atoms, in the order the design places
/// them (see [`Design::instances`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Built {
    pub atoms: Vec<Atom3d>,
    pub bonds: Vec<Bond3d>,
    /// The molecule each atom belongs to.
    pub molecule_of_atom: Vec<usize>,
    /// The first atom of each molecule, and the atom count at the end.
    pub molecule_start: Vec<usize>,
    /// The component each molecule is a copy of.
    pub component_of_molecule: Vec<usize>,
    /// The periodic box of what was built, for a crystal: the unit cell scaled by the
    /// repeats (a 2×2×2 crystal's box is the 2×2×2 supercell). It is what PDB's CRYST1 states
    /// and what the viewer's periodic images repeat; the unit cell itself is in
    /// [`Built::crystal`].
    pub cell: Option<Cell>,
    /// The crystal a lattice step made: unit cell, operations, asymmetric unit, Z.
    pub crystal: Option<Crystal>,
    /// The segments of every molecule's atoms, as the monomer it is a copy of has them
    /// ([`super::Component::segments`]): each segment of a monomer is one segment here, with
    /// an id of its own ([`component_segment_ids`]), which all the monomer's copies share. Empty
    /// when no monomer has segments, so an assembly without them is drawn and written as
    /// before there were any.
    pub segments: Segments,
    /// The state's revision this was built at.
    pub revision: u64,
}

impl Built {
    /// The contacts in a built assembly, in its periodic box when it has one.
    pub fn interactions(&self, options: Options) -> Interactions {
        let elements: Vec<&str> = self.atoms.iter().map(|a| a.element.as_str()).collect();
        let positions: Vec<Vec3> = self.atoms.iter().map(|a| a.pos).collect();
        let bonds: Vec<(usize, usize, u8)> = self
            .bonds
            .iter()
            .map(|b| (b.begin, b.end, b.order))
            .collect();
        let atoms = Atoms {
            elements: &elements,
            positions: &positions,
            bonds: &bonds,
            molecules: Some(&self.molecule_of_atom),
        };
        let periodic = self.cell.as_ref().and_then(|c| Periodic::new(c.vectors()));
        interactions::find(
            atoms,
            &Options {
                periodic,
                ..options
            },
        )
    }

    pub fn molecule_count(&self) -> usize {
        self.component_of_molecule.len()
    }

    /// The atoms of molecule `m`.
    pub fn molecule_atoms(&self, m: usize) -> Range<usize> {
        self.molecule_start[m]..self.molecule_start[m + 1]
    }

    pub fn is_empty(&self) -> bool {
        self.atoms.is_empty()
    }

    /// The mass of one unit cell's contents in g/mol (daltons): the first Z molecules, which
    /// are the cell at the origin. `None` without a crystal or when an element has no standard
    /// atomic weight.
    pub fn cell_mass(&self) -> Option<f64> {
        let crystal = self.crystal.as_ref()?;
        let end = *self.molecule_start.get(crystal.z)?;
        self.atoms[..end]
            .iter()
            .map(|a| chembuider_rs::reaction::formula::atomic_weight(&a.element))
            .sum()
    }

    /// The crystal's density in g/cm³: the unit cell's mass over its volume.
    pub fn density(&self) -> Option<f64> {
        let volume = self.crystal.as_ref()?.cell.volume();
        // g/mol ÷ (N_A · Å³) = 1.66054 g/cm³ per (g/mol per Å³).
        (volume > 0.0).then_some(self.cell_mass()? * GRAMS_PER_CM3_PER_DALTON_PER_A3 / volume)
    }
}

/// 10²⁴ / N_A: one dalton per cubic ångström in g/cm³.
const GRAMS_PER_CM3_PER_DALTON_PER_A3: f64 = 1.660_539_07;

/// Why an assembly could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildError {
    /// A component's orientation atoms are unusable.
    Orient {
        component: String,
        error: OrientError,
    },
    /// A lattice step cannot be built (the reason, in the UI language).
    Lattice(String),
    /// The steps make more than can be built ([`SizeBound::fits`]); the most they make.
    TooLarge(SizeBound),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::Orient { component, error } => f.write_str(&t!(
                "assembly.error.monomer",
                name = component,
                error = error
            )),
            BuildError::Lattice(e) => f.write_str(&t!("assembly.error.lattice", error = e)),
            BuildError::TooLarge(bound) => f.write_str(&t!(
                "assembly.error.too_large",
                atoms = bound.atoms,
                bonds = bound.bonds,
                max_atoms = MAX_ATOMS,
                max_bonds = MAX_BONDS
            )),
        }
    }
}

impl std::error::Error for BuildError {}

/// Build `design`, tagging the result with `revision`. A design too large to build is refused
/// before anything is placed or allocated.
pub fn build(design: &Design, revision: u64) -> Result<Built, BuildError> {
    let bound = design.size_bound();
    if !bound.fits() {
        return Err(BuildError::TooLarge(bound));
    }
    let atom_count = design.atom_count();
    // Each component's oriented coordinates, once.
    let oriented = design
        .components
        .iter()
        .map(|c| {
            c.oriented_positions().map_err(|error| BuildError::Orient {
                component: c.name.clone(),
                error,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(e) = design.lattice_error() {
        return Err(BuildError::Lattice(e));
    }

    let (instances, crystal) = design.placements();
    let bond_count: usize = instances
        .iter()
        .filter_map(|i| design.components.get(i.component))
        .map(|c| c.bonds.len())
        .sum();
    let mut built = Built {
        atoms: Vec::with_capacity(atom_count),
        bonds: Vec::with_capacity(bond_count),
        molecule_of_atom: Vec::with_capacity(atom_count),
        molecule_start: Vec::with_capacity(instances.len() + 1),
        component_of_molecule: Vec::with_capacity(instances.len()),
        cell: crystal.as_ref().map(|c| c.cell.scaled(c.reps)),
        crystal,
        segments: Segments::default(),
        revision,
    };
    for instance in &instances {
        let Some(component) = design.components.get(instance.component) else {
            continue;
        };
        let m = built.component_of_molecule.len();
        let first = built.atoms.len();
        built.molecule_start.push(first);
        built.component_of_molecule.push(instance.component);
        for (atom, &pos) in component.atoms.iter().zip(&oriented[instance.component]) {
            built.atoms.push(Atom3d {
                pos: instance.transform.apply(pos),
                ..atom.clone()
            });
            built.molecule_of_atom.push(m);
        }
        let n = component.atoms.len();
        built.bonds.extend(
            component
                .bonds
                .iter()
                .filter(|b| b.begin < n && b.end < n)
                .map(|b| Bond3d {
                    begin: first + b.begin,
                    end: first + b.end,
                    ..*b
                }),
        );
    }
    built.molecule_start.push(built.atoms.len());
    built.segments = built_segments(design, &built);
    Ok(built)
}

/// The id each monomer's segments have in a build of `design`, by monomer and then by the
/// segment's place in its list: one after another, from 1, over the monomers in order. None
/// for a monomer without segments (or with some that do not fit it).
pub fn component_segment_ids(design: &Design) -> Vec<Vec<u32>> {
    let mut next = 1;
    design
        .components
        .iter()
        .map(|c| {
            let count = c.atom_segments().map_or(0, |s| s.list.len());
            let ids = (next..).take(count).collect();
            next += count as u32;
            ids
        })
        .collect()
}

/// The segments of `built`'s atoms (see [`Built::segments`]); empty when no monomer has any.
fn built_segments(design: &Design, built: &Built) -> Segments {
    let ids = component_segment_ids(design);
    if ids.iter().all(Vec::is_empty) {
        return Segments::default();
    }
    // Each monomer's segment ids, from its own to the build's.
    let maps: Vec<std::collections::HashMap<u32, u32>> = design
        .components
        .iter()
        .zip(&ids)
        .map(|(c, ids)| {
            c.atom_segments()
                .map(|s| {
                    s.list
                        .iter()
                        .map(|seg| seg.id)
                        .zip(ids.iter().copied())
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect();
    let mut of_atom = Vec::with_capacity(built.atoms.len());
    for (m, &c) in built.component_of_molecule.iter().enumerate() {
        let atoms = built.molecule_atoms(m).len();
        match design.components[c].atom_segments() {
            Some(segments) => of_atom.extend(
                segments
                    .of_atom
                    .iter()
                    .map(|id| id.and_then(|id| maps[c].get(&id).copied())),
            ),
            None => of_atom.extend(std::iter::repeat_n(None, atoms)),
        }
    }
    let list = design
        .components
        .iter()
        .zip(&ids)
        .filter_map(|(c, ids)| Some((c.atom_segments()?, ids)))
        .flat_map(|(segments, ids)| {
            segments
                .list
                .iter()
                .zip(ids)
                .map(|(s, &id)| crate::three_d::Segment { id, ..s.clone() })
        })
        .collect();
    Segments { of_atom, list }
}

/// The last build and the revision it was made at.
pub(super) type Cached = (u64, Result<Arc<Built>, BuildError>);

impl AssemblyState {
    /// The assembly as it is now, rebuilt only when the design has changed since last asked.
    pub fn built(&mut self) -> Result<Arc<Built>, BuildError> {
        let revision = self.revision();
        match &self.cache {
            Some((at, result)) if *at == revision => result.clone(),
            _ => {
                let result = build(&self.design, revision).map(Arc::new);
                if let Ok(built) = &result {
                    self.keep_selection_below(built.molecule_count());
                }
                self.cache = Some((revision, result.clone()));
                result
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembly::math::{self, Rigid};
    use crate::assembly::model::{Component, Instance, Step};

    fn methanol_like() -> Component {
        let atom = |e: &str, pos| Atom3d {
            element: e.into(),
            pos,
            ..Default::default()
        };
        Component {
            name: "meoh".into(),
            atoms: vec![
                atom("C", [0.0, 0.0, 0.0]),
                atom("O", [1.4, 0.0, 0.0]),
                atom("H", [1.8, 0.9, 0.0]),
            ],
            bonds: vec![
                Bond3d {
                    begin: 0,
                    end: 1,
                    order: 1,
                    ..Default::default()
                },
                Bond3d {
                    begin: 1,
                    end: 2,
                    order: 1,
                    ..Default::default()
                },
            ],
            orient: None,
            ..Default::default()
        }
    }

    #[test]
    fn every_copy_gets_its_atoms_and_its_own_bonds() {
        let design = Design {
            components: vec![methanol_like()],
            base: 0,
            steps: vec![Step::new_ring(), Step::new_stack()],
            manual: vec![Instance {
                component: 0,
                transform: Rigid::translation([0.0, 0.0, -10.0]),
            }],
            ..Default::default()
        };
        let built = build(&design, 7).unwrap();
        assert_eq!(built.revision, 7);
        assert_eq!(built.molecule_count(), 61);
        assert_eq!(built.atoms.len(), 183);
        assert_eq!(built.bonds.len(), 122);
        assert_eq!(built.molecule_start.len(), 62);
        for (m, range) in (0..built.molecule_count()).map(|m| (m, built.molecule_atoms(m))) {
            assert_eq!(range.len(), 3);
            assert!(range.clone().all(|a| built.molecule_of_atom[a] == m));
        }
        // Bonds stay inside their molecule and keep their length.
        for b in &built.bonds {
            assert_eq!(
                built.molecule_of_atom[b.begin],
                built.molecule_of_atom[b.end]
            );
        }
        let d = math::distance(built.atoms[30].pos, built.atoms[31].pos);
        assert!((d - 1.4).abs() < 1e-9);
        // The hand-placed molecule is last.
        assert!((built.atoms[180].pos[2] + 10.0).abs() < 1e-9);
    }

    #[test]
    fn bad_orientations_are_refused_in_japanese() {
        let _lang = crate::i18n::ScopedLanguage::new(crate::i18n::Lang::Ja);
        let mut design = Design {
            components: vec![methanol_like()],
            steps: vec![Step::new_stack()],
            ..Default::default()
        };
        design.components[0].orient = Some([0, 1, 1]);
        let err = build(&design, 1).unwrap_err();
        assert!(err.to_string().contains("meoh"), "{err}");
    }

    #[test]
    fn the_build_is_cached_by_revision() {
        let mut state = AssemblyState::with_design(Design {
            components: vec![methanol_like()],
            steps: vec![Step::new_ring()],
            ..Default::default()
        });
        let a = state.built().unwrap();
        let b = state.built().unwrap();
        assert!(Arc::ptr_eq(&a, &b), "unchanged: the same build");
        state.select(Some(5));
        state.edit(|d| d.steps.clear());
        let c = state.built().unwrap();
        assert_eq!(c.molecule_count(), 1);
        assert_eq!(
            state.selected(),
            None,
            "the selection went with its molecule"
        );
    }

    /// A stack of `n` copies of [`methanol_like`].
    fn stack_of(n: u32) -> Step {
        let mut step = Step::new_stack();
        if let Step::Stack(s) = &mut step {
            s.n = n;
        }
        step
    }

    #[test]
    fn a_design_too_large_is_refused_before_anything_is_placed() {
        use crate::assembly::model::{MAX_ATOMS, MAX_STEP_COPIES};
        // Three steps within their own limit multiply to 10¹² copies: placing them would
        // exhaust memory long before the build could fail, so the test finishing at all shows
        // nothing was placed.
        let n = MAX_STEP_COPIES;
        let mut state = AssemblyState::with_design(Design {
            components: vec![methanol_like()],
            steps: vec![stack_of(n), stack_of(n), stack_of(n)],
            ..Default::default()
        });
        let copies = (n as usize).pow(3);
        let Err(BuildError::TooLarge(bound)) = state.built() else {
            panic!("a design of {copies} molecules was built");
        };
        assert_eq!(bound.molecules, copies);
        assert_eq!(bound.atoms, 3 * copies);
        assert_eq!(bound.bonds, 2 * copies);
        let _lang = crate::i18n::ScopedLanguage::new(crate::i18n::Lang::En);
        let message = BuildError::TooLarge(bound).to_string();
        assert!(message.contains(&MAX_ATOMS.to_string()), "{message}");
        // What the panel and the footer ask of a design that is not built stays cheap.
        assert_eq!(state.design.atom_count(), 3 * copies);
        assert_eq!(state.design.running_counts().last(), Some(&copies));

        // One fewer step builds.
        state.edit(|d| d.steps.truncate(1));
        assert_eq!(state.built().unwrap().molecule_count(), n as usize);
    }

    #[test]
    fn a_crystal_too_large_is_counted_without_making_its_copies() {
        use crate::assembly::model::MAX_REPEATS;
        // A crystal's counts are found by making its copies (some may coincide); one this
        // large is counted from its numbers instead, and never made.
        let mut lattice = Step::new_lattice();
        if let Step::Lattice(l) = &mut lattice {
            l.reps = [MAX_REPEATS; 3];
        }
        let design = Design {
            components: vec![methanol_like()],
            steps: vec![stack_of(10_000), lattice],
            ..Default::default()
        };
        let cells = (MAX_REPEATS as usize).pow(3);
        let ops = match &design.steps[1] {
            Step::Lattice(l) => l.symops.len(),
            _ => unreachable!(),
        };
        assert_eq!(design.running_counts(), vec![10_000, 10_000 * cells * ops]);
        assert!(design.instances().is_empty(), "no copies are made");
        assert!(matches!(build(&design, 1), Err(BuildError::TooLarge(_))));
    }

    #[test]
    fn the_limit_counts_atoms_bonds_and_molecules() {
        use crate::assembly::model::{MAX_ATOMS, SizeBound};
        let at = |molecules, atoms, bonds| SizeBound {
            molecules,
            atoms,
            bonds,
        };
        assert!(at(MAX_ATOMS, MAX_ATOMS, 2 * MAX_ATOMS).fits());
        assert!(!at(MAX_ATOMS, MAX_ATOMS + 1, 0).fits());
        assert!(
            !at(1, 1, 2 * MAX_ATOMS + 1).fits(),
            "a monomer of many bonds"
        );
        assert!(
            !at(MAX_ATOMS + 1, 0, 0).fits(),
            "copies of a monomer without atoms"
        );
        // Hand-placed molecules count too.
        let design = Design {
            components: vec![methanol_like()],
            manual: vec![
                Instance {
                    component: 0,
                    transform: Rigid::IDENTITY,
                };
                2
            ],
            ..Default::default()
        };
        assert_eq!(design.size_bound(), at(3, 9, 6));
    }
}
