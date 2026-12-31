//! The search behind [`super::Run`]: each trial puts B against A at a random orientation, lets
//! it settle there as a rigid body, then hops from minimum to minimum (basin hopping) — moving
//! B as a whole, or, alternately, turning bonds inside A or B — each hop minimised again and
//! kept or not by the Metropolis criterion. Every minimum reached goes into one shared list,
//! duplicates merged, lowest energy first.
//!
//! The trials run in parallel on the engine's thread pool and are deterministic: trial `t` of
//! a seed takes the same steps whatever else runs.

use std::sync::Arc;

use molecule_optimizer_rs::calc::conformer::RandomTorsionGenerator;
use molecule_optimizer_rs::core::geometry::kabsch;
use molecule_optimizer_rs::ff::ForceField as Field;
use molecule_optimizer_rs::optim::{self, IterationInfo, MinimizeOptions, MinimizeStatus};
use molecule_optimizer_rs::tasks::JobContext;
use molecule_optimizer_rs::{Error as MoError, Molecule};
use rayon::prelude::*;

use crate::geometry::math::{Mat3, axis_angle, mat_vec};
use crate::three_d::geom::{self, Vec3};
use crate::three_d::{self, ForceField};

use super::pose::{Parts, centroid};
use super::rigid::{RigidB, rotation};
use super::{Found, Mode, Settings};

use std::ops::ControlFlow;

/// Two minima within this (kcal/mol) of each other may be one (see [`Fingerprint`]).
pub const ENERGY_TOLERANCE: f64 = 0.5;

/// Iterations a rigid-body minimisation may take.
const RIGID_STEPS: usize = 400;

/// The furthest a hop moves B's centre (Å), and turns it (degrees).
const HOP_SHIFT: f64 = 1.0;
const HOP_TURN: f64 = 30.0;

/// How far apart (Å) the first placement's search for contact starts, beyond the two radii.
const PLACE_MARGIN: f64 = 2.0;
/// The step (Å) B is brought in by while looking for contact.
const PLACE_STEP: f64 = 0.1;

/// A bond inside A or B that may be turned: its atoms and the atoms on the side that turns.
#[derive(Debug, Clone)]
pub(crate) struct Rotor {
    pub axis: [usize; 2],
    pub side: Vec<usize>,
}

/// What a search holds besides the force field: the 3D view's restraints.
pub(crate) struct Held {
    /// The dimer's force field with the restraints' penalty, minimised in place of the plain
    /// one when there are restraints.
    pub field: Option<Box<dyn Field>>,
    /// The fixed atoms (all A's): they stay where the model has them, so the minima are not
    /// superposed on the model either.
    pub fixed: Vec<usize>,
    /// The first trial starts from the model as it is, not from a random placement (two
    /// molecules, B perhaps put in place by hand).
    pub from_model: bool,
}

/// What is searched, set up once: the dimer and each molecule alone, with their force fields.
pub(crate) struct System {
    /// The dimer, atom order as in the model (two copies: A's atoms, then B's).
    pub ab: Molecule,
    pub parts: Parts,
    /// A and B alone, their atoms in the order of `parts.a` and `parts.b`.
    pub a: Molecule,
    pub b: Molecule,
    /// A and B are one molecule: B's `k`-th atom is A's `k`-th.
    pub identical: bool,
    pub field_ab: Box<dyn Field>,
    pub field_a: Box<dyn Field>,
    pub field_b: Box<dyn Field>,
    /// What every atom is minimised with (B as a rigid body goes by [`RigidB::minimise`]).
    minimizer: MinimizeOptions,
    /// The dimer's starting coordinates (B a copy over A for two copies): the model's.
    pub start: Vec<Vec3>,
    held: Held,
    pub(crate) rotors: Vec<Rotor>,
}

impl System {
    pub(crate) fn new(
        ab: Molecule,
        parts: Parts,
        a: Molecule,
        b: Molecule,
        identical: bool,
        (force_field, fields): (ForceField, [Box<dyn Field>; 3]),
        held: Held,
    ) -> Self {
        let [field_ab, field_a, field_b] = fields;
        let start = ab.coords.clone();
        let mut scratch = ab.clone();
        // A bond is turned on the smaller side without a fixed atom; with fixed atoms on both,
        // not at all.
        let free = |side: &Vec<usize>| !side.iter().any(|i| held.fixed.contains(i));
        let rotors = RandomTorsionGenerator::rotatable_bonds(&mut scratch)
            .into_iter()
            .filter_map(|(i, j)| {
                let one = ab.fragment_side(j, i)?;
                let other = ab.fragment_side(i, j)?;
                let side = [one, other].into_iter().filter(free).min_by_key(Vec::len)?;
                Some(Rotor { axis: [i, j], side })
            })
            .collect();
        Self {
            ab,
            parts,
            a,
            b,
            identical,
            field_ab,
            field_a,
            field_b,
            minimizer: three_d::minimizer(force_field, three_d::OPTIMIZE_STEPS as usize),
            start,
            held,
            rotors,
        }
    }

    /// The field minimised: the dimer's with the restraints when there are any.
    pub(crate) fn minimised(&self) -> &dyn Field {
        self.held.field.as_deref().unwrap_or(self.field_ab.as_ref())
    }

    pub(crate) fn energy(field: &dyn Field, coords: &[Vec3]) -> f64 {
        field.energy(&flat(coords))
    }

    /// The dimer's own energy at `coords` (the restraints' penalty out), `minimised` the
    /// energy of [`System::minimised`] there.
    pub(crate) fn plain_energy(&self, coords: &[Vec3], minimised: f64) -> f64 {
        if self.held.field.is_some() {
            Self::energy(self.field_ab.as_ref(), coords)
        } else {
            minimised
        }
    }

    /// A's and B's own energies, each alone, at their geometry in `coords`.
    pub(crate) fn monomer_energies(&self, coords: &[Vec3]) -> [f64; 2] {
        let a: Vec<Vec3> = self.parts.a.iter().map(|&i| coords[i]).collect();
        let b: Vec<Vec3> = self.parts.b.iter().map(|&i| coords[i]).collect();
        [
            Self::energy(self.field_a.as_ref(), &a),
            Self::energy(self.field_b.as_ref(), &b),
        ]
    }

    /// A and B each minimised alone from their geometry in `coords`: their energies.
    fn relaxed_monomers(&self, coords: &[Vec3], stop: &dyn Fn() -> bool) -> Option<[f64; 2]> {
        let one = |field: &dyn Field, atoms: &[usize]| -> Option<f64> {
            let alone: Vec<Vec3> = atoms.iter().map(|&i| coords[i]).collect();
            minimise(field, &self.minimizer, &alone, stop).map(|(_, e, _)| e)
        };
        Some([
            one(self.field_a.as_ref(), &self.parts.a)?,
            one(self.field_b.as_ref(), &self.parts.b)?,
        ])
    }

    /// The reference energies of A and B alone: at the model's geometry for a rigid search,
    /// minimised from it otherwise. Two copies of one molecule share the lower.
    pub(crate) fn reference(&self, mode: Mode, stop: &dyn Fn() -> bool) -> Option<[f64; 2]> {
        let refs = if mode == Mode::Rigid {
            self.monomer_energies(&self.start)
        } else {
            self.relaxed_monomers(&self.start, stop)?
        };
        Some(self.shared(refs))
    }

    fn shared(&self, refs: [f64; 2]) -> [f64; 2] {
        if self.identical {
            let low = refs[0].min(refs[1]);
            [low, low]
        } else {
            refs
        }
    }

    /// A minimum of the dimer at `coords`, `minimised` the energy minimised there (the
    /// restraints' penalty in), as a [`Found`].
    fn found(&self, trial: usize, coords: Vec<Vec3>, minimised: f64, converged: bool) -> Found {
        let energy = self.plain_energy(&coords, minimised);
        let [ea, eb] = self.monomer_energies(&coords);
        let print = Fingerprint::of(&self.parts, &coords);
        Found {
            trial,
            coords,
            energy,
            interaction: energy - ea - eb,
            converged,
            penalty: minimised - energy,
            print,
        }
    }

    /// `coords` superposed so A's heavy atoms lie on the model's (left as they are when A has
    /// fixed atoms: they are where the model has them).
    pub(crate) fn superposed(&self, coords: &[Vec3]) -> Vec<Vec3> {
        if !self.held.fixed.is_empty() {
            return coords.to_vec();
        }
        let heavy: Vec<usize> = self
            .parts
            .a
            .iter()
            .copied()
            .filter(|&i| self.parts.heavy[i])
            .collect();
        let by = if heavy.len() >= 3 {
            heavy
        } else {
            self.parts.a.clone()
        };
        if by.len() < 3 {
            // One or two atoms: move A's centre back only.
            let have = centroid(&by.iter().map(|&i| coords[i]).collect::<Vec<_>>());
            let want = centroid(&by.iter().map(|&i| self.start[i]).collect::<Vec<_>>());
            let d = geom::sub(want, have);
            return coords.iter().map(|&p| geom::add(p, d)).collect();
        }
        let reference: Vec<Vec3> = by.iter().map(|&i| self.start[i]).collect();
        let moving: Vec<Vec3> = by.iter().map(|&i| coords[i]).collect();
        let (_, r, t) = kabsch(&reference, &moving);
        coords
            .iter()
            .map(|&p| geom::add(mat_vec(&r, p), t))
            .collect()
    }
}

/// What a running search publishes.
#[derive(Debug, Clone, Default)]
pub(crate) struct Snapshot {
    /// The unique minima, lowest energy first (not yet superposed).
    pub found: Vec<Found>,
    pub completed: usize,
    pub failed: usize,
    /// A's and B's reference energies (NaN until known).
    pub reference: [f64; 2],
}

/// How a search ended.
#[derive(Debug, Clone)]
pub(crate) struct Outcome {
    pub snapshot: Snapshot,
    pub cancelled: bool,
}

/// What tells two minima apart regardless of how the atoms are numbered: the distances
/// between A's and B's heavy atoms, sorted, and those inside each, sorted (two minima related
/// by a symmetry of either molecule, or by swapping two copies, have the same).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fingerprint {
    between: Vec<f64>,
    within: Vec<f64>,
}

impl Fingerprint {
    pub fn of(parts: &Parts, coords: &[Vec3]) -> Self {
        let heavy = |atoms: &[usize]| -> Vec<usize> {
            let h: Vec<usize> = atoms.iter().copied().filter(|&i| parts.heavy[i]).collect();
            if h.is_empty() { atoms.to_vec() } else { h }
        };
        let (a, b) = (heavy(&parts.a), heavy(&parts.b));
        let mut between: Vec<f64> = a
            .iter()
            .flat_map(|&i| b.iter().map(move |&j| (i, j)))
            .map(|(i, j)| geom::distance(coords[i], coords[j]))
            .collect();
        let pairs = |atoms: &[usize]| -> Vec<f64> {
            let mut out = Vec::new();
            for (k, &i) in atoms.iter().enumerate() {
                for &j in &atoms[k + 1..] {
                    out.push(geom::distance(coords[i], coords[j]));
                }
            }
            out
        };
        let mut within = pairs(&a);
        within.extend(pairs(&b));
        between.sort_by(f64::total_cmp);
        within.sort_by(f64::total_cmp);
        Self { between, within }
    }

    /// The sorted distances between A's and B's heavy atoms: what tells how the two sit
    /// against each other ([`super::cluster`]).
    pub(crate) fn between(&self) -> &[f64] {
        &self.between
    }

    #[cfg(test)]
    pub(crate) fn from_between(between: Vec<f64>) -> Self {
        Self {
            between,
            within: Vec::new(),
        }
    }

    /// Whether `other` is within `threshold` (Å, RMS) of this, between and within.
    pub fn matches(&self, other: &Fingerprint, threshold: f64) -> bool {
        let rms = |x: &[f64], y: &[f64]| -> f64 {
            if x.len() != y.len() {
                return f64::INFINITY;
            }
            if x.is_empty() {
                return 0.0;
            }
            (x.iter().zip(y).map(|(p, q)| (p - q).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
        };
        rms(&self.between, &other.between) < threshold
            && rms(&self.within, &other.within) < threshold
    }
}

/// Put `found` into `list` (lowest energy first): merged with a minimum it duplicates (the
/// lower kept), and anything more than `window` above the lowest dropped.
pub(crate) fn insert(list: &mut Vec<Found>, found: Found, settings: &Settings) {
    if !found.energy.is_finite() {
        return;
    }
    let threshold = settings.threshold.max(0.0);
    if let Some(k) = list.iter().position(|o| {
        (o.energy - found.energy).abs() < ENERGY_TOLERANCE
            && o.print.matches(&found.print, threshold)
    }) {
        if found.energy < list[k].energy {
            list[k] = found;
        } else {
            return;
        }
    } else {
        list.push(found);
    }
    list.sort_by(|a, b| a.energy.total_cmp(&b.energy).then(a.trial.cmp(&b.trial)));
    let lowest = list[0].energy;
    let window = settings.window();
    list.retain(|f| f.energy - lowest <= window);
}

/// Run the search: `settings.trials` trials in parallel, publishing as they go.
pub(crate) fn run(
    sys: Arc<System>,
    settings: Settings,
    ctx: JobContext<Snapshot>,
) -> molecule_optimizer_rs::Result<Outcome> {
    let stop = || ctx.is_cancelled();
    // Set up here, on one thread, before the trials share them (see `three_d::field_for_job`).
    for field in [
        sys.minimised(),
        &*sys.field_ab,
        &*sys.field_a,
        &*sys.field_b,
    ] {
        field.fixed_points();
    }
    let Some(reference) = sys.reference(settings.mode, &stop) else {
        return Ok(Outcome {
            snapshot: Snapshot::default(),
            cancelled: true,
        });
    };
    ctx.update(|s| s.reference = reference);
    (0..settings.trials.max(1)).into_par_iter().for_each(|t| {
        if ctx.is_cancelled() {
            return;
        }
        let ok = trial(&sys, &settings, t, &ctx);
        ctx.update(|s| match ok {
            Some(true) => s.completed += 1,
            Some(false) => s.failed += 1,
            None => {}
        });
        ctx.inc_progress();
    });
    let cancelled = ctx.is_cancelled();
    let snapshot = {
        let mut out = None;
        ctx.update(|s| out = Some(s.clone()));
        out.unwrap_or_default()
    };
    if snapshot.found.is_empty() && snapshot.failed > 0 && !cancelled {
        return Err(MoError::ForceField("every trial failed".into()));
    }
    Ok(Outcome {
        snapshot,
        cancelled,
    })
}

/// One trial. `Some(true)` when it reached at least one minimum, `Some(false)` when every
/// minimisation failed, `None` when cancelled.
fn trial(sys: &System, settings: &Settings, t: usize, ctx: &JobContext<Snapshot>) -> Option<bool> {
    let stop = || ctx.is_cancelled();
    let mut rng = Rng::new(settings.seed, t as u64);
    let placed = if t == 0 && sys.held.from_model {
        sys.start.clone()
    } else {
        place(sys, settings.contact, &mut rng)
    };
    let mut current = settle(sys, settings.mode, placed, &stop)?;
    let mut reached = false;
    let mut best: Option<(Vec<Vec3>, f64, bool)> = None;
    // A minimum reached from a placement: listed, and the trial's best so far.
    let keep = |minimum: &(Vec<Vec3>, f64, bool),
                reached: &mut bool,
                best: &mut Option<(Vec<Vec3>, f64, bool)>| {
        let (coords, energy, converged) = minimum;
        *reached = true;
        let f = sys.found(t, coords.clone(), *energy, *converged);
        ctx.update(|s| insert(&mut s.found, f, settings));
        if best.as_ref().is_none_or(|b| *energy < b.1) {
            *best = Some(minimum.clone());
        }
    };
    if let Some(minimum) = &current {
        keep(minimum, &mut reached, &mut best);
    }
    let can_turn = settings.mode == Mode::Alternating && !sys.rotors.is_empty();
    for hop in 0..settings.hops {
        if stop() {
            return None;
        }
        let Some((from, from_energy, _)) = &current else {
            // Nothing settled yet: start again from a new placement, listed like the first.
            current = settle(
                sys,
                settings.mode,
                place(sys, settings.contact, &mut rng),
                &stop,
            )?;
            if let Some(minimum) = &current {
                keep(minimum, &mut reached, &mut best);
            }
            continue;
        };
        let moved = if can_turn && hop % 2 == 1 {
            turn_bonds(sys, from, &mut rng)
        } else {
            shift_b(sys, from, &mut rng)
        };
        let Some(minimum) = settle(sys, settings.mode, moved, &stop)? else {
            continue;
        };
        keep(&minimum, &mut reached, &mut best);
        let (coords, energy, converged) = minimum;
        let accept = energy <= *from_energy
            || rng.unit() < (-(energy - from_energy) / settings.temperature.max(1e-6)).exp();
        if accept {
            current = Some((coords, energy, converged));
        }
    }
    // The monomers of the trial's best minimum, each relaxed alone, may lie below the
    // reference (a conformer of A or B the model was not in).
    if settings.mode != Mode::Rigid
        && let Some((coords, _, _)) = &best
        && let Some(refs) = sys.relaxed_monomers(coords, &stop)
    {
        let refs = sys.shared(refs);
        ctx.update(|s| {
            for (now, found) in s.reference.iter_mut().zip(refs) {
                if now.is_nan() || found < *now {
                    *now = found;
                }
            }
        });
    }
    Some(reached)
}

/// A minimum: the coordinates, the dimer's energy, whether the minimiser converged.
pub(crate) type Minimum = (Vec<Vec3>, f64, bool);

/// Minimise `coords`: B as a rigid body, then (unless the search is rigid) every atom.
/// `Some(None)` when the energy is not finite; `None` when stopped.
pub(crate) fn settle(
    sys: &System,
    mode: Mode,
    coords: Vec<Vec3>,
    stop: &dyn Fn() -> bool,
) -> Option<Option<Minimum>> {
    let rigid = RigidB::new(sys.minimised(), &coords, &sys.parts.b);
    let (coords, energy, converged) = rigid.minimise(RIGID_STEPS, stop)?;
    let minimum = if mode == Mode::Rigid {
        (coords, energy, converged)
    } else {
        minimise(sys.minimised(), &sys.minimizer, &coords, stop)?
    };
    let finite = minimum.1.is_finite() && minimum.0.iter().flatten().all(|x| x.is_finite());
    Some(finite.then_some(minimum))
}

/// Every atom of `field` minimised from `coords` as `options` say.
fn minimise(
    field: &dyn Field,
    options: &MinimizeOptions,
    coords: &[Vec3],
    stop: &dyn Fn() -> bool,
) -> Option<Minimum> {
    let mut pos = flat(coords);
    let mut watch = |_: &IterationInfo<'_>| {
        if stop() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let done = optim::minimize_with(field, &mut pos, options, false, &mut watch);
    if done.status == MinimizeStatus::Cancelled {
        return None;
    }
    Some((
        pos.as_chunks::<3>().0.to_vec(),
        done.energy,
        done.status == MinimizeStatus::Converged,
    ))
}

/// B turned at random and brought in from a random direction until its heavy atoms come
/// within `contact` (Å) of A's.
pub(crate) fn place(sys: &System, contact: f64, rng: &mut Rng) -> Vec<Vec3> {
    let parts = &sys.parts;
    let start = &sys.start;
    let points = |atoms: &[usize]| -> Vec<Vec3> { atoms.iter().map(|&i| start[i]).collect() };
    let (ca, cb) = (centroid(&points(&parts.a)), centroid(&points(&parts.b)));
    let radius = |atoms: &[usize], c: Vec3| {
        atoms
            .iter()
            .map(|&i| geom::distance(start[i], c))
            .fold(0.0, f64::max)
    };
    let rot = rng.rotation();
    let local: Vec<Vec3> = parts
        .b
        .iter()
        .map(|&i| mat_vec(&rot, geom::sub(start[i], cb)))
        .collect();
    let u = rng.direction();
    let heavy = |atoms: &[usize]| -> Vec<usize> {
        let h: Vec<usize> = atoms.iter().copied().filter(|&i| parts.heavy[i]).collect();
        if h.is_empty() { atoms.to_vec() } else { h }
    };
    let a_heavy: Vec<Vec3> = heavy(&parts.a).iter().map(|&i| start[i]).collect();
    let b_heavy: Vec<usize> = parts
        .b
        .iter()
        .enumerate()
        .filter(|&(_, &i)| parts.heavy[i])
        .map(|(k, _)| k)
        .collect();
    let b_heavy = if b_heavy.is_empty() {
        (0..parts.b.len()).collect()
    } else {
        b_heavy
    };
    let closest = |d: f64| -> f64 {
        let centre = geom::add(ca, geom::scale(u, d));
        b_heavy
            .iter()
            .map(|&k| geom::add(centre, local[k]))
            .flat_map(|p| a_heavy.iter().map(move |&q| geom::distance(p, q)))
            .fold(f64::INFINITY, f64::min)
    };
    let mut d = radius(&parts.a, ca) + radius(&parts.b, cb) + contact + PLACE_MARGIN;
    while d > 0.0 && closest(d - PLACE_STEP) >= contact {
        d -= PLACE_STEP;
    }
    let centre = geom::add(ca, geom::scale(u, d));
    let mut out = start.clone();
    for (&i, &l) in parts.b.iter().zip(&local) {
        out[i] = geom::add(centre, l);
    }
    out
}

/// `coords` with B moved by a random step: turned by up to [`HOP_TURN`] about its centre and
/// shifted by up to [`HOP_SHIFT`].
fn shift_b(sys: &System, coords: &[Vec3], rng: &mut Rng) -> Vec<Vec3> {
    let parts = &sys.parts;
    let centre = centroid(&parts.b.iter().map(|&i| coords[i]).collect::<Vec<_>>());
    let rot: Mat3 = axis_angle(rng.direction(), (rng.unit() * 2.0 - 1.0) * HOP_TURN);
    let turned = parts.turned(coords, &rot, centre);
    let shift = geom::scale(rng.direction(), rng.unit() * HOP_SHIFT);
    parts.shifted(&turned, shift)
}

/// `coords` with one or two rotatable bonds of A or B turned to random angles.
fn turn_bonds(sys: &System, coords: &[Vec3], rng: &mut Rng) -> Vec<Vec3> {
    let mut out = coords.to_vec();
    let count = 1 + (rng.unit() * 2.0) as usize;
    for _ in 0..count.min(sys.rotors.len()) {
        let k = ((rng.unit() * sys.rotors.len() as f64) as usize).min(sys.rotors.len() - 1);
        let rotor = &sys.rotors[k];
        let [i, j] = rotor.axis;
        let origin = out[i];
        let axis = geom::sub(out[j], out[i]);
        let angle = (rng.unit() * 2.0 - 1.0) * 180.0;
        let rot = rotation(geom::scale(
            geom::unit(axis).unwrap_or([0.0, 0.0, 1.0]),
            angle.to_radians(),
        ));
        for &a in &rotor.side {
            out[a] = geom::add(origin, mat_vec(&rot, geom::sub(out[a], origin)));
        }
    }
    out
}

fn flat(coords: &[Vec3]) -> Vec<f64> {
    coords.iter().flatten().copied().collect()
}

/// A SplitMix64 stream, one per trial.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64, trial: u64) -> Self {
        Self(seed ^ trial.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }

    /// The next number in [0, 1).
    pub(crate) fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A direction drawn evenly over the sphere.
    pub(crate) fn direction(&mut self) -> Vec3 {
        let z = self.unit() * 2.0 - 1.0;
        let phi = self.unit() * std::f64::consts::TAU;
        let r = (1.0 - z * z).max(0.0).sqrt();
        [r * phi.cos(), r * phi.sin(), z]
    }

    /// A rotation drawn evenly (Shoemake's random unit quaternion).
    pub(crate) fn rotation(&mut self) -> Mat3 {
        let (u1, u2, u3) = (self.unit(), self.unit(), self.unit());
        let tau = std::f64::consts::TAU;
        let (a, b) = ((1.0 - u1).sqrt(), u1.sqrt());
        let [w, x, y, z] = [
            a * (tau * u2).sin(),
            a * (tau * u2).cos(),
            b * (tau * u3).sin(),
            b * (tau * u3).cos(),
        ];
        [
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y - w * z),
                2.0 * (x * z + w * y),
            ],
            [
                2.0 * (x * y + w * z),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z - w * x),
            ],
            [
                2.0 * (x * z - w * y),
                2.0 * (y * z + w * x),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ]
    }
}
