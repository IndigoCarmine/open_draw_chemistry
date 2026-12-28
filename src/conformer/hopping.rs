//! The Monte Carlo method of the conformer search ([`super::Method::MonteCarlo`]):
//! molecule_optimizer_rs's basin hopping (`calc::basin_hopping`). Independent chains start at
//! the model; each hop turns bonds, distorts a ring or, in a model of several molecules, moves
//! one of them, minimises the result and keeps it or not by the Metropolis criterion.
//!
//! The library moves atoms without knowing which are fixed, and the minimiser holds a fixed atom
//! wherever a hop put it. The energy does not change when the whole model is moved, so fixed
//! atoms may move together as one rigid body: the conformer is put back on them afterwards
//! ([`on_fixed`]). A hop that moves them against each other is refused, before it is minimised:
//! the force field ([`Guarded`]) answers NaN, and the library rejects a hop whose minimisation
//! fails.
//!
//! Restrained lengths, angles and dihedrals need nothing: they are terms of the energy the hops
//! are minimised and judged by, so a hop that breaks one is pulled back.
//!
//! A cancelled search ends its chains only once each has minimised its hop, and then minimises
//! what they found to the end: of hundreds of atoms that takes many seconds. So once it is
//! cancelled the force field is flat ([`Guarded`]): every minimisation ends where it is, and what
//! had not reached a minimum by then is left out ([`relaxed`]).
//!
//! AM1 and MACE ([`is_slow`]) do not make the hops themselves. They know nothing of the bonds
//! drawn, so from a ring distorted by a hop, or atoms pushed together, they end in another
//! molecule or where the hop began (every ring hop of methylcyclohexane and cyclooctane did
//! under AM1, whatever its size), and each minimisation takes them seconds. The hops are made
//! under MMFF94 (or UFF, see [`walker`]), and the lowest minima are then the starting geometries
//! of an ordinary search ([`Minima`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use molecule_optimizer_rs::calc::conformer::ConformerGenerator;
use molecule_optimizer_rs::calc::{BasinHoppingOptions, BasinMinimum, HoppingStart, basin_hopping};
use molecule_optimizer_rs::core::geometry::{kabsch_rmsd, rotate_about_axis};
use molecule_optimizer_rs::ff::{self, ContribForceField, ForceField as Field, ForceFieldBuilder};
use molecule_optimizer_rs::optim::{Algorithm, Observer};
use molecule_optimizer_rs::{Error as MoError, Molecule};
use rayon::prelude::*;

use super::{ENERGY_TOLERANCE, Settings};
use crate::three_d::geom::{self, Vec3};
use crate::three_d::{self, ForceField};

/// The most conformers a Monte Carlo search lists: a flexible chain has thousands.
pub const MAX_LISTED: usize = 200;
/// Minima each chain hands over.
const KEPT_PER_CHAIN: usize = 40;
/// Fixed atoms further than this (Å, RMS) from where they were against each other have moved. Tight:
/// near anti, a turn hardly changes the distance across a bond.
const FIXED_TOLERANCE: f64 = 1.0e-7;
/// Hops tried to see whether any leaves the fixed atoms alone (they are not minimised).
const PROBES: usize = 512;
/// Whether one minimisation under `force_field` takes seconds rather than milliseconds.
pub fn is_slow(force_field: ForceField) -> bool {
    matches!(force_field, ForceField::Am1 | ForceField::Mace)
}

/// The force field the hops are made under for `force_field`: itself, or for a slow one MMFF94,
/// or UFF where MMFF94 has no type for an atom.
pub(super) fn walker(force_field: ForceField, mol: &Molecule) -> ForceField {
    if !is_slow(force_field) {
        force_field
    } else if three_d::check(mol, ForceField::Mmff94).is_ok() {
        ForceField::Mmff94
    } else {
        ForceField::Uff
    }
}

/// The minima the hops found, as the starting geometries of a search under a slow force field.
pub(super) struct Minima(pub Vec<Vec<Vec3>>);

impl ConformerGenerator for Minima {
    fn name(&self) -> &str {
        "MonteCarlo"
    }

    fn generate(
        &self,
        _: &Molecule,
        conf_id: usize,
        _: &mut dyn Observer,
    ) -> molecule_optimizer_rs::Result<Vec<Vec3>> {
        Ok(self.0[conf_id].clone())
    }
}

/// The library's options for `settings`, for the structure `mol`: all that is listed, or under a
/// slow force field the lowest `settings.starts` minima, however far apart (its energies will
/// not be the walker's).
pub(super) fn options(settings: &Settings, mol: &Molecule) -> BasinHoppingOptions {
    let slow = is_slow(settings.force_field);
    let starts = Settings {
        force_field: walker(settings.force_field, mol),
        ..*settings
    }
    .options();
    BasinHoppingOptions {
        num_chains: settings.chains.clamp(1, 100_000),
        num_hops: settings.hops.min(1_000_000),
        temperature: if settings.temperature.is_finite() {
            settings.temperature.max(1.0)
        } else {
            Settings::default().temperature
        },
        seed: settings.seed,
        start: HoppingStart::Input,
        keep_per_chain: KEPT_PER_CHAIN,
        max_radius: Some(reach(mol)),
        minimize: starts.minimize,
        energy_window: if slow {
            f64::INFINITY
        } else {
            starts.energy_window
        },
        energy_tolerance: ENERGY_TOLERANCE,
        rmsd_threshold: starts.rmsd_threshold,
        max_minima: if slow {
            settings.starts.max(1)
        } else {
            MAX_LISTED
        },
        ..BasinHoppingOptions::default()
    }
}

/// `options` for hops minimised by the library's own minimiser. From 300 atoms on its BFGS takes
/// several times as long as L-BFGS, and most hops ended unfinished at its 1000 steps.
pub(super) fn patient(mut options: BasinHoppingOptions, atoms: usize) -> BasinHoppingOptions {
    if atoms >= 300 {
        options.minimize.algorithm = Algorithm::Lbfgs(10);
        options.hop_max_iters = 5000;
    }
    options
}

/// How far (Å) a molecule's centre may get from the whole model's: the library's own limit,
/// twice the radius of the molecules packed together, or as far as the model has one if that
/// is more (the library refuses every hop of a model that starts beyond the limit).
fn reach(mol: &Molecule) -> f64 {
    let points = |atoms: &[usize]| -> Vec<Vec3> { atoms.iter().map(|&i| mol.coords[i]).collect() };
    let middle = centre(&mol.coords);
    let (mut volume, mut furthest) = (0.0, 0.0_f64);
    for atoms in mol.fragments() {
        let own = points(&atoms);
        let c = centre(&own);
        let radius = own
            .iter()
            .map(|&p| geom::distance(p, c))
            .fold(0.0, f64::max);
        volume += (radius + 1.5).powi(3);
        furthest = furthest.max(geom::distance(c, middle));
    }
    (2.0 * f64::cbrt(volume)).max(1.2 * furthest)
}

fn centre(points: &[Vec3]) -> Vec3 {
    let n = points.len().max(1) as f64;
    std::array::from_fn(|k| points.iter().map(|p| p[k]).sum::<f64>() / n)
}

/// Why no hop is possible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stuck {
    /// No bond to turn, no flexible ring and no second molecule.
    Rigid,
    /// Every hop would move the fixed atoms against each other.
    Fixed,
}

/// Whether the library has any hop for `mol` that leaves the atoms `fixed` where they are
/// against each other. Asked of the library itself, with a force field that calls every
/// geometry a minimum.
pub(super) fn can_hop(
    mol: &Molecule,
    options: &BasinHoppingOptions,
    fixed: &[usize],
) -> Result<(), Stuck> {
    let probe = Probe {
        atoms: mol.num_atoms(),
        fixed: FixedGroup::new(mol, fixed),
    };
    let options = BasinHoppingOptions {
        num_chains: 1,
        num_hops: if fixed.len() < 2 { 0 } else { PROBES },
        // Every hop starts from where the last one got: wherever that is.
        max_radius: Some(f64::INFINITY),
        ..options.clone()
    };
    // The one thing the library refuses is a molecule with nothing to move.
    let tried = basin_hopping(mol, &probe, &options).map_err(|_| Stuck::Rigid)?;
    // One may have left them in place by chance.
    if fixed.len() >= 2 && tried.hops - tried.rejected_failed <= 1 {
        return Err(Stuck::Fixed);
    }
    Ok(())
}

/// See [`can_hop`].
#[derive(Clone)]
struct Probe {
    atoms: usize,
    fixed: FixedGroup,
}

impl ForceFieldBuilder for Probe {
    fn name(&self) -> &str {
        "probe"
    }

    fn build(
        &self,
        _: &Molecule,
        _: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<ContribForceField> {
        Err(MoError::ForceField("only a trait object".into()))
    }

    fn build_dyn(
        &self,
        _: &Molecule,
        _: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<Box<dyn Field>> {
        Ok(Box::new(self.clone()))
    }
}

impl Field for Probe {
    fn num_points(&self) -> usize {
        self.atoms
    }

    fn energy(&self, _: &[f64]) -> f64 {
        0.0
    }

    fn energy_grad(&self, pos: &[f64], grad: &mut [f64]) -> f64 {
        grad.fill(0.0);
        if self.fixed.moved(pos) {
            return f64::NAN;
        }
        0.0
    }
}

/// The fixed atoms and where they are in the model.
#[derive(Debug, Clone)]
struct FixedGroup {
    atoms: Vec<usize>,
    at: Vec<Vec3>,
}

impl FixedGroup {
    fn new(mol: &Molecule, fixed: &[usize]) -> Self {
        Self {
            atoms: fixed.to_vec(),
            at: fixed.iter().map(|&i| mol.coords[i]).collect(),
        }
    }

    /// Whether the atoms are not where they were against each other.
    fn moved(&self, pos: &[f64]) -> bool {
        if self.atoms.len() < 2 {
            return false;
        }
        let now: Vec<Vec3> = self.atoms.iter().map(|&i| point(pos, i)).collect();
        // `!(a <= b)`: a NaN has moved.
        !matches!(
            kabsch_rmsd(&self.at, &now).partial_cmp(&FIXED_TOLERANCE),
            Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
        )
    }
}

fn point(pos: &[f64], i: usize) -> Vec3 {
    [pos[3 * i], pos[3 * i + 1], pos[3 * i + 2]]
}

/// `coords` moved as a whole so that the atoms `fixed` are where `mol` has them: exactly, given
/// that they are where they were against each other. With fewer than three of them the rest is
/// turned onto the model as far as that leaves open.
pub(super) fn on_fixed(mol: &Molecule, fixed: &[usize], coords: &[Vec3]) -> Vec<Vec3> {
    let mut coords = super::onto_fixed(mol, fixed, coords);
    // Two atoms: their centre is in place, the line through them not yet.
    if let [i, j] = *fixed {
        let middle = geom::scale(geom::add(mol.coords[i], mol.coords[j]), 0.5);
        let have = geom::unit(geom::sub(coords[j], coords[i]));
        let want = geom::unit(geom::sub(mol.coords[j], mol.coords[i]));
        if let (Some(have), Some(want)) = (have, want) {
            // About the line square to both; about any square to them where they are opposite.
            let square = geom::unit(geom::cross(have, want)).or_else(|| {
                [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
                    .into_iter()
                    .find_map(|e| geom::unit(geom::cross(have, e)))
            });
            let angle = geom::norm(geom::cross(have, want)).atan2(geom::dot(have, want));
            for p in &mut coords {
                if let Some(square) = square {
                    *p = rotate_about_axis(*p, middle, square, angle);
                }
            }
        }
    }
    for &i in fixed {
        coords[i] = mol.coords[i];
    }
    coords
}

/// Ready what `force_field` needs for `mol`. GAFF's charges can take a minute: here they can be
/// cancelled.
pub(super) fn prepare(
    mol: &Molecule,
    force_field: ForceField,
    stop: &AtomicBool,
) -> Result<(), MoError> {
    match three_d::prepare(mol, force_field, Some(stop)) {
        Ok(true) => Ok(()),
        Ok(false) => Err(MoError::Cancelled),
        Err(e) => Err(MoError::ForceField(e.to_string())),
    }
}

/// `inner`, whose setting up `stop` stops (see [`prepare`]).
pub(super) struct Stoppable {
    pub inner: Arc<dyn ForceFieldBuilder>,
    pub force_field: ForceField,
    pub stop: Arc<AtomicBool>,
}

impl ForceFieldBuilder for Stoppable {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn build(
        &self,
        mol: &Molecule,
        constraints: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<ContribForceField> {
        self.inner.build(mol, constraints)
    }

    fn build_dyn(
        &self,
        mol: &Molecule,
        constraints: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<Box<dyn Field>> {
        prepare(mol, self.force_field, &self.stop)?;
        self.inner.build_dyn(mol, constraints)
    }
}

/// `inner`'s force fields as [`Guarded`] ones.
pub(super) struct GuardedBuilder {
    pub inner: Arc<dyn ForceFieldBuilder>,
    pub force_field: ForceField,
    pub fixed: Vec<usize>,
    /// Raised to stop setting up, and then minimising.
    pub stop: Arc<AtomicBool>,
}

impl ForceFieldBuilder for GuardedBuilder {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn build(
        &self,
        mol: &Molecule,
        constraints: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<ContribForceField> {
        self.inner.build(mol, constraints)
    }

    fn build_dyn(
        &self,
        mol: &Molecule,
        constraints: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<Box<dyn Field>> {
        prepare(mol, self.force_field, &self.stop)?;
        Ok(Box::new(Guarded {
            inner: self.inner.build_dyn(mol, constraints)?,
            fixed: FixedGroup::new(mol, &self.fixed),
            stop: self.stop.clone(),
        }))
    }
}

/// A force field that refuses hops, and is flat once stopped (see the module).
struct Guarded {
    inner: Box<dyn Field>,
    fixed: FixedGroup,
    stop: Arc<AtomicBool>,
}

/// Of the `minima` of a cancelled search under `inner`, those that are minima as far as the hops
/// go (see the module): the largest force on an atom that is not fixed is within the hops'
/// tolerance.
pub(super) fn relaxed(
    mol: &Molecule,
    inner: &dyn ForceFieldBuilder,
    minima: Vec<BasinMinimum>,
) -> Vec<BasinMinimum> {
    let Ok(field) = inner.build_dyn(mol, &[]) else {
        return Vec::new();
    };
    // Single precision and a last step come on top of the tolerance.
    let most = 2.0 * BasinHoppingOptions::default().hop_grad_tol;
    minima
        .into_par_iter()
        .filter(|m| {
            let at: Vec<f64> = m.coords.iter().flatten().copied().collect();
            let mut slope = vec![0.0; at.len()];
            field.energy_grad(&at, &mut slope);
            let free = |i: usize| !field.fixed_points().contains(&(i / 3));
            slope
                .iter()
                .enumerate()
                .all(|(i, g)| g.abs() <= most || !free(i))
        })
        .collect()
}

impl Field for Guarded {
    fn dimension(&self) -> usize {
        self.inner.dimension()
    }

    fn num_points(&self) -> usize {
        self.inner.num_points()
    }

    fn energy(&self, pos: &[f64]) -> f64 {
        self.inner.energy(pos)
    }

    fn energy_grad(&self, pos: &[f64], grad: &mut [f64]) -> f64 {
        // The library starts every minimisation of a hop with this.
        if self.fixed.moved(pos) {
            grad.fill(0.0);
            return f64::NAN;
        }
        let energy = self.inner.energy_grad(pos, grad);
        if self.stop.load(Ordering::Relaxed) {
            grad.fill(0.0);
        }
        energy
    }

    fn gradient(&self, pos: &[f64], grad: &mut [f64]) {
        self.inner.gradient(pos, grad);
        if self.stop.load(Ordering::Relaxed) {
            grad.fill(0.0);
        }
    }

    fn fixed_points(&self) -> &[usize] {
        self.inner.fixed_points()
    }

    fn on_accepted_step(&self, pos: &[f64]) {
        self.inner.on_accepted_step(pos);
    }

    fn warnings(&self) -> &[ff::Warning] {
        self.inner.warnings()
    }

    fn max_point_step(&self) -> Option<f64> {
        self.inner.max_point_step()
    }
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;
    use std::time::Duration;

    use super::super::{Method, Run};
    use super::*;
    use crate::three_d::{Constraint, Model3d, PeriodicTorsion, Solvation};
    use molecule_optimizer_rs::optim::{IterationInfo, minimize_with};

    fn model(smiles: &str, force_field: ForceField) -> Model3d {
        three_d::generate(
            &crate::mechanism::testkit::molecule(smiles),
            &chembuider_rs::Config::default(),
            force_field,
            Solvation::default(),
        )
        .expect(smiles)
    }

    fn settings(force_field: ForceField) -> Settings {
        Settings {
            method: Method::MonteCarlo,
            chains: 6,
            hops: 20,
            force_field,
            ..Settings::default()
        }
    }

    fn search(model: &Model3d, settings: Settings, constraints: &[Constraint]) -> Run {
        let mut run = Run::start(model, settings, constraints, &[]).expect("search starts");
        run.wait();
        assert!(run.error().is_none(), "{:?}", run.error());
        assert!(!run.conformers.is_empty());
        run
    }

    fn positions(model: &Model3d) -> Vec<Vec3> {
        model.atoms.iter().map(|a| a.pos).collect()
    }

    fn energy_of(model: &Model3d, coords: &[Vec3], settings: &Settings) -> f64 {
        let mut placed = model.clone();
        three_d::edit::set_coords(&mut placed, coords);
        three_d::energy(&placed, settings.force_field, settings.solvation).expect("energy")
    }

    /// Once stopped, a minimisation ends where it is, at the first look: what makes Cancel quick
    /// however large the model. (Not timed: the tests share the engine's threads, so a search
    /// waits for those of the others.)
    #[test]
    fn a_stopped_force_field_ends_a_minimisation_where_it_is() {
        let ff = ForceField::Mmff94;
        let mol = three_d::read_molfile(&model("CCCCCCCCO", ff).molfile).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let guarded = GuardedBuilder {
            inner: three_d::restrained_builder(ff, Solvation::default(), &[], &[], mol.num_atoms()),
            force_field: ff,
            fixed: Vec::new(),
            stop: stop.clone(),
        }
        .build_dyn(&mol, &[])
        .unwrap();
        let options = settings(ff).options().minimize;
        // Stretched: far from a minimum.
        let start: Vec<f64> = mol.coords.iter().flatten().map(|x| 1.1 * x).collect();
        let minimised = |stopped: bool| {
            stop.store(stopped, Ordering::Relaxed);
            let mut at = start.clone();
            minimize_with(
                &*guarded,
                &mut at,
                &options,
                false,
                &mut |_: &IterationInfo<'_>| ControlFlow::Continue(()),
            );
            at
        };
        assert_ne!(minimised(false), start);
        assert_eq!(minimised(true), start);
    }

    /// GAFF's charges take a while: Cancel ends them, for every method.
    #[test]
    fn a_stopped_force_field_is_not_set_up() {
        let ff = ForceField::Gaff2;
        let mol = three_d::read_molfile(&model("CCSCCCN", ForceField::Mmff94).molfile).unwrap();
        let build = |stopped| {
            let builder = Stoppable {
                inner: three_d::restrained_builder(ff, Solvation::default(), &[], &[], 1),
                force_field: ff,
                stop: Arc::new(AtomicBool::new(stopped)),
            };
            builder.build_dyn(&mol, &[]).map(|_| ())
        };
        assert!(matches!(build(true), Err(MoError::Cancelled)));
        assert!(build(false).is_ok());
    }

    /// 26 benzenes, where minimising one hop takes a processor seconds: the hops cut short by
    /// Cancel are not among the conformers.
    #[test]
    fn cancelling_a_large_model_keeps_only_minima() {
        let ff = ForceField::Mmff94;
        let one = model("C1=CC=CC=C1", ff);
        let single = three_d::read_molfile(&one.molfile).unwrap();
        let mut mol = single.clone();
        for k in 1..26 {
            let at = [k % 3, k / 3 % 3, k / 9].map(|x| 6.0 * x as f64);
            for (atom, p) in single.atoms().iter().zip(&single.coords) {
                mol.add_atom(atom.clone(), [p[0] + at[0], p[1] + at[1], p[2] + at[2]]);
            }
            for bond in single.bonds() {
                let n = k * single.num_atoms();
                mol.add_bond(bond.begin + n, bond.end + n, bond.order);
            }
        }
        let grid = three_d::assemble(&mol, &mol.coords, ff, Solvation::default(), 0.0);
        let model = three_d::optimize_with(&grid, ff, Solvation::default(), &[], &[]).unwrap();
        let mut run = Run::start(&model, settings(ff), &[], &[]).unwrap();
        while run.progress().done < 6 {
            run.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        run.cancel();
        run.wait();
        assert!(run.was_cancelled(), "{:?}", run.progress());
        assert!(!run.conformers.is_empty());
        let field =
            three_d::restrained_builder(ff, Solvation::default(), &[], &[], mol.num_atoms())
                .build_dyn(&mol, &[])
                .unwrap();
        for found in &run.conformers {
            let at: Vec<f64> = found.coords.iter().flatten().copied().collect();
            let mut slope = vec![0.0; at.len()];
            field.energy_grad(&at, &mut slope);
            assert!(slope.iter().all(|g| g.abs() < 0.2), "not a minimum");
        }
    }

    /// Butane's lowest conformer is anti (C–C–C–C 180°), found from the gauche one too, and the
    /// other is gauche, MMFF94's 0.8 kcal/mol above.
    #[test]
    fn the_lowest_butane_is_anti_from_gauche() {
        let mut model = super::super::tests::butane(ForceField::Mmff94);
        let gauche = three_d::optimize_with(
            &model,
            ForceField::Mmff94,
            Solvation::default(),
            &[Constraint::Torsion([0, 1, 2, 3], 65.0)],
            &[],
        )
        .expect("gauche");
        let c = positions(&gauche);
        assert!(geom::dihedral(c[0], c[1], c[2], c[3]).abs() < 70.0);
        // The search reads the molfile: this is the model's.
        model.molfile = gauche.molfile.clone();
        model.atoms = gauche.atoms.clone();
        let run = search(&model, settings(ForceField::Mmff94), &[]);
        let torsion = |k: usize| {
            let c = &run.conformers[k].coords;
            geom::dihedral(c[0], c[1], c[2], c[3]).abs()
        };
        assert!(torsion(0) > 175.0, "{}", torsion(0));
        assert!((55.0..75.0).contains(&torsion(1)), "{}", torsion(1));
        let gap = run.conformers[1].energy - run.conformers[0].energy;
        assert!((0.6..1.0).contains(&gap), "{gap}");
    }

    /// On a long chain it gets below ETKDG's 50 starts, whose energies are the same field's.
    #[test]
    fn a_long_chain_folds_lower_than_etkdg_finds() {
        let ff = ForceField::Mmff94;
        let model = model("CCCCCCCCCCCCCCC", ff);
        let etkdg = Settings {
            force_field: ff,
            ..Settings::default()
        };
        let etkdg = search(&model, etkdg, &[]);
        let hops = Settings {
            chains: 24,
            hops: 50,
            ..settings(ff)
        };
        let run = search(&model, hops, &[]);
        let (low, other) = (run.lowest().unwrap(), etkdg.lowest().unwrap());
        assert!(low < other - 1.0, "{low} vs {other}");
        assert!((energy_of(&model, &run.conformers[0].coords, &run.settings) - low).abs() < 1e-3);
        assert!(run.conformers.len() <= MAX_LISTED);
        assert_eq!(run.progress().done, 24 * 50);
    }

    /// The handedness of every carbon with three different neighbours placed, and the side of
    /// the double bond, are the model's in every conformer.
    #[test]
    fn stereochemistry_is_kept() {
        // C1 (methyl), C2 (centre), C3=C4, then the acid.
        let model = model("CC(N)C=CC(O)CC(=O)O", ForceField::Mmff94);
        let run = search(&model, settings(ForceField::Mmff94), &[]);
        let centres: Vec<(usize, Vec<usize>)> = (0..model.atoms.len())
            .map(|i| {
                let near = model.bonds.iter().filter_map(|b| match i {
                    _ if b.begin == i => Some(b.end),
                    _ if b.end == i => Some(b.begin),
                    _ => None,
                });
                (i, near.collect())
            })
            .filter(|(i, near): &(usize, Vec<usize>)| {
                let hydrogens = near.iter().filter(|&&k| model.atoms[k].element == "H");
                model.atoms[*i].element == "C" && near.len() == 4 && hydrogens.count() == 1
            })
            .collect();
        assert_eq!(centres.len(), 2);
        let hand = |c: &[Vec3], (i, near): &(usize, Vec<usize>)| {
            let v = |k: usize| geom::sub(c[near[k]], c[*i]);
            geom::dot(v(0), geom::cross(v(1), v(2))) > 0.0
        };
        let double = |c: &[Vec3]| geom::dihedral(c[1], c[3], c[4], c[5]).abs() > 90.0;
        let start = positions(&model);
        assert!(run.conformers.len() > 3);
        for found in &run.conformers {
            for centre in &centres {
                assert_eq!(hand(&found.coords, centre), hand(&start, centre));
            }
            assert_eq!(double(&found.coords), double(&start));
        }
    }

    /// Fixed atoms stay exactly where the model has them, one, two or three of them, while the
    /// rest moves; and the energies are those of the conformers so placed.
    #[test]
    fn fixed_atoms_stay_put() {
        let ff = ForceField::Uff;
        let model = model("CCCCCCO", ff);
        let mol = three_d::read_molfile(&model.molfile).unwrap();
        for fixed in [vec![2], vec![1, 2], vec![0, 1, 2], vec![0, 1, 2, 3]] {
            let held: Vec<Constraint> = fixed.iter().map(|&i| Constraint::Fix(i)).collect();
            let run = search(&model, settings(ff), &held);
            assert!(run.conformers.len() > 2, "{fixed:?}");
            for found in &run.conformers {
                for &i in &fixed {
                    assert_eq!(found.coords[i], mol.coords[i], "{fixed:?}");
                }
                let energy = energy_of(&model, &found.coords, &run.settings);
                assert!(
                    (energy - found.energy).abs() < 1e-2,
                    "{fixed:?}: {energy} vs {}",
                    found.energy
                );
            }
        }
    }

    /// A restrained dihedral is held at its value, and its penalty is not in the energies.
    #[test]
    fn a_restrained_dihedral_is_held() {
        let ff = ForceField::Mmff94;
        let model = model("CCCCCCO", ff);
        let run = search(
            &model,
            settings(ff),
            &[Constraint::Torsion([1, 2, 3, 4], 90.0)],
        );
        assert!(run.conformers.len() > 2);
        for found in &run.conformers {
            let c = &found.coords;
            let torsion = geom::dihedral(c[1], c[2], c[3], c[4]);
            assert!((torsion - 90.0).abs() < 1.0, "{torsion}");
            let energy = energy_of(&model, c, &run.settings);
            assert!((energy - found.energy).abs() < 1e-3);
        }
    }

    /// The dihedral interactions are in the energy the hops go by: with one that favours
    /// butane eclipsed by far, anti is no longer the lowest.
    #[test]
    fn dihedral_interactions_steer_it() {
        let model = super::super::tests::butane(ForceField::Uff);
        let term = PeriodicTorsion {
            atoms: [0, 1, 2, 3],
            barrier: 20.0,
            periodicity: 1,
            phase: 0.0,
        };
        let mut run = Run::start(&model, settings(ForceField::Uff), &[], &[term]).unwrap();
        run.wait();
        let c = &run.conformers[0].coords;
        let turned = geom::dihedral(c[0], c[1], c[2], c[3]).abs();
        assert!(turned > 170.0, "{turned}");
        let term = PeriodicTorsion {
            phase: 180.0,
            ..term
        };
        let mut run = Run::start(&model, settings(ForceField::Uff), &[], &[term]).unwrap();
        run.wait();
        let c = &run.conformers[0].coords;
        let turned = geom::dihedral(c[0], c[1], c[2], c[3]).abs();
        assert!(turned < 80.0, "{turned}");
    }

    /// The same seed gives the same conformers, another seed another walk.
    #[test]
    fn the_same_seed_gives_the_same_search() {
        let model = model("CCCCCCCCO", ForceField::Mmff94);
        let one = search(&model, settings(ForceField::Mmff94), &[]);
        let two = search(&model, settings(ForceField::Mmff94), &[]);
        assert_eq!(one.conformers, two.conformers);
        let other = Settings {
            seed: 7,
            ..settings(ForceField::Mmff94)
        };
        assert_ne!(search(&model, other, &[]).conformers, one.conformers);
    }

    /// What cannot be moved is said at once: a rigid molecule, or atoms fixed so that every
    /// hop would move them against each other.
    #[test]
    fn nothing_to_move_is_said() {
        let refused = |smiles: &str, held: &[Constraint]| {
            let model = model(smiles, ForceField::Uff);
            Run::start(&model, settings(ForceField::Uff), held, &[]).err()
        };
        let rigid = Some(t!("conformer.window.nothing_to_move").to_owned());
        assert_eq!(refused("C1=CC=CC=C1", &[]), rigid);
        assert_eq!(refused("CC", &[]), rigid);
        let ends = [Constraint::Fix(0), Constraint::Fix(3)];
        let held = Some(t!("conformer.window.all_held").to_owned());
        assert_eq!(refused("CCCC", &ends), held);
        assert_eq!(refused("CCCCC", &ends), None);
    }

    /// The molecules of a model are moved against each other, a fixed one staying in place, and
    /// a model whose molecules are far apart is not refused.
    #[test]
    fn several_molecules_are_moved() {
        let ff = ForceField::Mmff94;
        let one = model("CC(=O)O", ff);
        let n = one.atoms.len();
        // Three acetic acids in a row, 14 Å apart: far beyond where they attract.
        let mut mol = three_d::read_molfile(&one.molfile).unwrap();
        let single = mol.clone();
        for k in 1..3 {
            for (atom, at) in single.atoms().iter().zip(&single.coords) {
                mol.add_atom(atom.clone(), [at[0] + 14.0 * k as f64, at[1], at[2]]);
            }
            for bond in single.bonds() {
                mol.add_bond(bond.begin + k * n, bond.end + k * n, bond.order);
            }
        }
        let model = three_d::assemble(&mol, &mol.coords, ff, Solvation::default(), 0.0);
        let held: Vec<Constraint> = (0..n).map(Constraint::Fix).collect();
        for held in [&[][..], &held] {
            let run = search(&model, settings(ff), held);
            let alone = 3.0 * energy_of(&one, &positions(&one), &run.settings);
            let low = run.lowest().unwrap();
            // Two hydrogen bonds and more.
            assert!(low < alone - 10.0, "{low} vs {alone}");
            if !held.is_empty() {
                let mol = three_d::read_molfile(&model.molfile).unwrap();
                assert_eq!(run.conformers[0].coords[..n], mol.coords[..n]);
            }
        }
    }

    /// Cancel ends a long search long before its last hop and keeps what was found.
    #[test]
    fn cancel_keeps_what_was_found() {
        let model = model("CCCCCCCCO", ForceField::Mmff94);
        let long = Settings {
            hops: 100_000,
            ..settings(ForceField::Mmff94)
        };
        let mut run = Run::start(&model, long, &[], &[]).unwrap();
        while run.progress().done < 50 {
            run.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(run.best().is_some());
        assert!(run.progress().left.is_some());
        run.cancel();
        run.wait();
        assert!(run.was_cancelled() && run.error().is_none());
        assert!(!run.conformers.is_empty());
        assert!(run.progress().done < 600_000);
    }

    /// Under AM1 the hops are MMFF94's and the minima AM1's own: both chairs of
    /// methylcyclohexane, the equatorial one below, none another molecule. Cancel ends it at
    /// either stage.
    #[test]
    fn am1_minimises_what_mmff_found() {
        let ff = ForceField::Am1;
        let model = model("CC1CCCCC1", ff);
        let few = Settings {
            starts: 6,
            ..settings(ff)
        };
        let run = search(&model, few, &[]);
        let progress = run.progress();
        assert_eq!(progress.failed, 0);
        assert_eq!(progress.done, progress.total);
        assert!((2..=6).contains(&progress.total), "{progress:?}");
        assert!(run.conformers.len() >= 2);
        // The methyl's dihedral with the ring: 180° equatorial, 60° axial.
        let torsion = |k: usize| {
            let c = &run.conformers[k].coords;
            geom::dihedral(c[0], c[1], c[2], c[3]).abs()
        };
        assert!(torsion(0) > 165.0, "{}", torsion(0));
        for found in &run.conformers {
            assert!(found.converged);
            assert!((energy_of(&model, &found.coords, &few) - found.energy).abs() < 1e-2);
            let c = &found.coords;
            let long = model.bonds.iter().any(|b| {
                let limit = if model.atoms[b.end].element == "H" {
                    1.3
                } else {
                    1.7
                };
                geom::distance(c[b.begin], c[b.end]) > limit
            });
            assert!(!long, "a bond broke");
        }
        for hopping in [true, false] {
            let long = Settings {
                hops: if hopping { 100_000 } else { 20 },
                ..few
            };
            let mut run = Run::start(&model, long, &[], &[]).unwrap();
            while run.is_running() && run.counts_hops() != hopping {
                run.poll();
            }
            run.cancel();
            run.wait();
            assert!(run.was_cancelled() && run.error().is_none(), "{hopping}");
        }
    }

    /// Times and lowest energies against ETKDG's default (printed).
    #[test]
    #[ignore = "a measurement"]
    fn measure() {
        for (ff, name, smiles) in [
            (
                ForceField::Mmff94,
                "ibuprofen",
                "CC(C)CC1=CC=C(C=C1)C(C)C(=O)O",
            ),
            (ForceField::Mmff94, "pentadecane", "CCCCCCCCCCCCCCC"),
            (ForceField::Mmff94, "cyclodecane", "C1CCCCCCCCC1"),
            (
                ForceField::Gaff2,
                "ibuprofen",
                "CC(C)CC1=CC=C(C=C1)C(C)C(=O)O",
            ),
            (ForceField::Am1, "methylcyclohexane", "CC1CCCCC1"),
            (ForceField::Am1, "cyclooctane", "C1CCCCCCC1"),
            (ForceField::Am1, "octanol", "CCCCCCCCO"),
            (
                ForceField::Mmff94,
                "a peptide of 6",
                "CC(N)C(=O)NC(C)C(=O)NC(CC(C)C)C(=O)NCC(=O)NC(C)C(=O)NC(C)C(=O)O",
            ),
        ] {
            let model = model(smiles, ff);
            let mut etkdg = Settings {
                force_field: ff,
                ..Settings::default()
            };
            let mut all = vec![etkdg];
            if ff == ForceField::Mmff94 {
                etkdg.starts = 1000;
                all.push(etkdg);
            }
            all.push(Settings {
                method: Method::MonteCarlo,
                ..etkdg
            });
            for s in all {
                let run = search(&model, s, &[]);
                println!(
                    "{ff} {name} {:?} {}: {:.2?}, lowest {:.3}, {} listed, {} refused",
                    s.method,
                    s.total(),
                    run.progress().elapsed,
                    run.lowest().unwrap(),
                    run.conformers.len(),
                    run.progress().failed
                );
            }
        }
    }
}
