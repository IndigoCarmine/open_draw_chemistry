//! Monte Carlo of a dimer at finite temperature, with replica exchange: how the energy and B's
//! pose are spread at a temperature, and how much of the time the dimer spends in each minimum
//! the search found.
//!
//! One walker per temperature of a geometric ladder takes Metropolis steps of two kinds, both
//! proposed symmetrically: B moved as a rigid body (turned about its centre and shifted), and
//! one rotatable bond of A or B turned (bond lengths and angles stay). Between blocks of steps,
//! walkers at neighbouring temperatures swap configurations by the replica-exchange criterion,
//! so the cold walkers get out of the basins they would stay in alone. The two molecules are
//! kept within a cage (a largest distance between their centres): in vacuum a weakly bound
//! dimer would otherwise drift apart for good.
//!
//! While equilibrating, each walker tunes its step sizes towards [`TARGET_ACCEPTANCE`]; then
//! they stay fixed and samples are taken every few steps: the dimer's energy and interaction
//! energy, B's pose ([`Parts::pose`]) and, for every few, the minimum it falls into when
//! quenched (minimised as the search minimises), matched against the search's minima by
//! [`Fingerprint`].
//!
//! The walkers move under the 3D view's restraints when there are any (the energy sampled is the
//! restrained one, so the distributions are the restrained ensemble's); the energies recorded
//! leave the restraints' penalty out. Deterministic: a seed, the same samples.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use molecule_optimizer_rs::tasks::{Engine, JobContext, JobHandle};
use molecule_optimizer_rs::{Error as MoError, Result as MoResult};
use rayon::prelude::*;

use crate::assembly::math::{axis_angle, mat_vec};
use crate::three_d::geom::{self, Vec3};
use crate::three_d::{self, Constraint, Model3d, PeriodicTorsion};

use super::pose::{Frame, Parts, centroid};
use super::rigid::rotation;
use super::search::{self, Fingerprint, Rng, System};
use super::{Kind, Mode, RUNS, Run, Settings};

/// Boltzmann's constant (kcal/(mol·K)).
pub const KB: f64 = 0.001_987_204;

/// The acceptance each walker's step sizes are tuned towards while equilibrating.
pub const TARGET_ACCEPTANCE: f64 = 0.4;

/// The share of steps that turn a bond (when there are bonds to turn).
const TORSION_SHARE: f64 = 0.3;

/// Steps between two tunings of the step sizes while equilibrating.
const TUNE_EVERY: usize = 100;

/// Room (Å) the automatic cage leaves beyond the two molecules' radii.
const CAGE_MARGIN: f64 = 3.0;

/// The step sizes' bounds: B's shift (Å), its turn and a bond's (degrees).
const SHIFT_RANGE: (f64, f64) = (0.005, 2.0);
const TURN_RANGE: (f64, f64) = (0.5, 90.0);
const TORSION_RANGE: (f64, f64) = (1.0, 180.0);

/// What a simulation is asked to do. Serialised as a package saves it; a field left out is the
/// default's.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct McSettings {
    /// The ladder's lowest and highest temperatures (K).
    pub t_min: f64,
    pub t_max: f64,
    /// Walkers, one per temperature (at least 1).
    pub replicas: usize,
    /// Steps each walker takes once equilibrated, and before.
    pub steps: usize,
    pub equilibration: usize,
    /// Steps between two rounds of swaps.
    pub swap_every: usize,
    /// Steps between two samples.
    pub sample_every: usize,
    /// One sample in this many is quenched to tell its minimum (0: none).
    pub quench_every: usize,
    /// The largest distance (Å) between the two molecules' centres; `None` for the molecules'
    /// radii and [`CAGE_MARGIN`].
    pub cage: Option<f64>,
    /// Start from the search's minimum of this rank (0 the lowest); `None` for the model as it
    /// is (the search's lowest minimum when the model is one molecule).
    pub start: Option<usize>,
    pub seed: u64,
}

impl Default for McSettings {
    fn default() -> Self {
        Self {
            t_min: 298.15,
            t_max: 600.0,
            replicas: 6,
            steps: 20_000,
            equilibration: 2_000,
            swap_every: 100,
            sample_every: 10,
            quench_every: 20,
            cage: None,
            start: None,
            seed: 7,
        }
    }
}

impl McSettings {
    /// The temperatures (K), lowest first: a geometric ladder from `t_min` to `t_max`.
    pub fn temperatures(&self) -> Vec<f64> {
        let n = self.replicas.max(1);
        let lo = self.t_min.max(1.0);
        let hi = self.t_max.max(lo);
        if n == 1 {
            return vec![lo];
        }
        (0..n)
            .map(|k| lo * (hi / lo).powf(k as f64 / (n - 1) as f64))
            .collect()
    }

    fn total_steps(&self) -> usize {
        self.equilibration + self.steps.max(1)
    }

    fn blocks(&self) -> usize {
        self.total_steps().div_ceil(self.swap_every.max(1))
    }
}

/// Which minimum a quenched sample fell into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basin {
    /// Not quenched.
    Unknown,
    /// None of the search's.
    Other,
    /// The search's minimum of this rank.
    Minimum(u32),
}

/// One sample: energies in kcal/mol, B's pose in Å and degrees (see [`super::Pose`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// The dimer's energy, the restraints' penalty left out.
    pub energy: f32,
    /// The dimer's energy less A's and B's alone in their shapes here.
    pub interaction: f32,
    pub centres: f32,
    pub distance: f32,
    pub slip: [f32; 2],
    pub tilt: f32,
    pub twist: f32,
    pub basin: Basin,
}

/// A quantity a sample holds, to histogram.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Quantity {
    Interaction,
    Energy,
    Centres,
    Distance,
    SlipX,
    SlipY,
    Tilt,
    Twist,
}

impl Quantity {
    pub const ENERGIES: [Quantity; 2] = [Quantity::Interaction, Quantity::Energy];
    pub const POSE: [Quantity; 6] = [
        Quantity::Centres,
        Quantity::Distance,
        Quantity::SlipX,
        Quantity::SlipY,
        Quantity::Tilt,
        Quantity::Twist,
    ];

    pub fn of(self, s: &Sample) -> f64 {
        f64::from(match self {
            Quantity::Interaction => s.interaction,
            Quantity::Energy => s.energy,
            Quantity::Centres => s.centres,
            Quantity::Distance => s.distance,
            Quantity::SlipX => s.slip[0],
            Quantity::SlipY => s.slip[1],
            Quantity::Tilt => s.tilt,
            Quantity::Twist => s.twist,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Quantity::Interaction => t!("dimer.mc.q_interaction"),
            Quantity::Energy => t!("dimer.mc.q_energy"),
            Quantity::Centres => t!("dimer.mc.q_centres"),
            Quantity::Distance => t!("dimer.mc.q_distance"),
            Quantity::SlipX => t!("dimer.mc.q_slip_x"),
            Quantity::SlipY => t!("dimer.mc.q_slip_y"),
            Quantity::Tilt => t!("dimer.mc.q_tilt"),
            Quantity::Twist => t!("dimer.mc.q_twist"),
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Quantity::Interaction | Quantity::Energy => three_d::ENERGY_UNIT,
            Quantity::Tilt | Quantity::Twist => "°",
            _ => "Å",
        }
    }

    /// Whether the quantity means something for molecules whose frames have `defined` axes
    /// (A's then B's, see [`Frame::defined`]).
    pub fn is_defined(self, defined: [[bool; 2]; 2]) -> bool {
        let [[a_x, a_normal], [b_x, b_normal]] = defined;
        match self {
            Quantity::Interaction | Quantity::Energy | Quantity::Centres => true,
            Quantity::Distance => a_normal,
            Quantity::SlipX | Quantity::SlipY => a_normal && a_x,
            Quantity::Tilt => a_normal && b_normal,
            Quantity::Twist => a_normal && a_x && b_x,
        }
    }
}

/// A histogram: `counts[k]` samples in `[lo + k·width, lo + (k+1)·width)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Histogram {
    pub lo: f64,
    pub width: f64,
    pub counts: Vec<usize>,
}

impl Histogram {
    /// `values` in `bins` bins over `range`, or over their own range when `None`. Values out of
    /// range or not finite are left out.
    pub fn of(
        values: impl Iterator<Item = f64> + Clone,
        bins: usize,
        range: Option<(f64, f64)>,
    ) -> Self {
        let bins = bins.max(1);
        let (lo, hi) = range.unwrap_or_else(|| {
            let finite = values.clone().filter(|v| v.is_finite());
            let lo = finite.clone().fold(f64::INFINITY, f64::min);
            let hi = finite.fold(f64::NEG_INFINITY, f64::max);
            if lo.is_finite() { (lo, hi) } else { (0.0, 1.0) }
        });
        let hi = if hi > lo { hi } else { lo + 1.0 };
        let width = (hi - lo) / bins as f64;
        let mut counts = vec![0; bins];
        for v in values.filter(|v| v.is_finite() && *v >= lo && *v <= hi) {
            let k = (((v - lo) / width) as usize).min(bins - 1);
            counts[k] += 1;
        }
        Self { lo, width, counts }
    }

    /// The bins' centres and the share of all samples in each.
    pub fn densities(&self) -> Vec<(f64, f64)> {
        let total: usize = self.counts.iter().sum();
        let total = total.max(1) as f64;
        self.counts
            .iter()
            .enumerate()
            .map(|(k, &c)| (self.lo + (k as f64 + 0.5) * self.width, c as f64 / total))
            .collect()
    }
}

/// The mean and standard deviation of `values` (NaN when there are none).
pub fn mean_sd(values: impl Iterator<Item = f64>) -> (f64, f64) {
    let (mut n, mut sum, mut sq) = (0usize, 0.0, 0.0);
    for v in values.filter(|v| v.is_finite()) {
        n += 1;
        sum += v;
        sq += v * v;
    }
    if n == 0 {
        return (f64::NAN, f64::NAN);
    }
    let mean = sum / n as f64;
    (mean, (sq / n as f64 - mean * mean).max(0.0).sqrt())
}

/// What a running simulation publishes.
#[derive(Debug, Clone, Default)]
pub(crate) struct McSnapshot {
    /// Blocks of steps done.
    pub blocks: usize,
    /// Per temperature, once equilibrated: moves tried and taken, `[rigid, bond]`.
    pub tried: Vec<[u64; 2]>,
    pub taken: Vec<[u64; 2]>,
    /// Per pair of neighbouring temperatures: swaps `[taken, tried]`.
    pub swaps: Vec<[u64; 2]>,
    /// Per temperature, the samples so far in chunks.
    pub samples: Vec<Vec<Arc<[Sample]>>>,
}

pub(crate) struct McOutcome {
    pub snapshot: McSnapshot,
    pub cancelled: bool,
}

/// Everything a simulation needs besides the system.
#[derive(Clone)]
pub(crate) struct Plan {
    pub settings: McSettings,
    pub temperatures: Vec<f64>,
    pub cage: f64,
    pub start: Vec<Vec3>,
    /// The search's minima, lowest first, and how close a quenched sample must come to one.
    pub minima: Vec<Fingerprint>,
    pub threshold: f64,
    /// How a sample is quenched.
    pub mode: Mode,
}

/// One walker: its configuration and its (restrained) energy.
#[derive(Clone)]
struct Walker {
    coords: Vec<Vec3>,
    energy: f64,
}

/// What stays with a temperature as walkers swap: its random stream and step sizes, and its
/// counts.
struct Stepper {
    rng: Rng,
    shift: f64,
    turn: f64,
    torsion: f64,
    tried: [u64; 2],
    taken: [u64; 2],
    /// Since the last tuning.
    window: [[u64; 2]; 2],
    recorded: usize,
}

/// The distance between A's and B's centres in `coords`.
fn separation(parts: &Parts, coords: &[Vec3]) -> f64 {
    let at = |atoms: &[usize]| centroid(&atoms.iter().map(|&i| coords[i]).collect::<Vec<_>>());
    geom::distance(at(&parts.a), at(&parts.b))
}

/// The cage of [`McSettings::cage`]'s `None`: the molecules' radii and [`CAGE_MARGIN`] (at least
/// the start's separation).
pub(crate) fn auto_cage(parts: &Parts, coords: &[Vec3]) -> f64 {
    let radius = |atoms: &[usize]| {
        let c = centroid(&atoms.iter().map(|&i| coords[i]).collect::<Vec<_>>());
        atoms
            .iter()
            .map(|&i| geom::distance(coords[i], c))
            .fold(0.0, f64::max)
    };
    (radius(&parts.a) + radius(&parts.b) + CAGE_MARGIN).max(separation(parts, coords) + 1.0)
}

/// Run the simulation, publishing a block at a time.
pub(crate) fn run(
    sys: Arc<System>,
    plan: Plan,
    ctx: JobContext<McSnapshot>,
) -> MoResult<McOutcome> {
    let settings = &plan.settings;
    let n = plan.temperatures.len();
    let betas: Vec<f64> = plan.temperatures.iter().map(|t| 1.0 / (KB * t)).collect();
    let energy = System::energy(sys.minimised(), &plan.start);
    if !energy.is_finite() {
        return Err(MoError::ForceField(
            "the starting configuration's energy is not finite".into(),
        ));
    }
    let mut walkers = vec![
        Walker {
            coords: plan.start.clone(),
            energy,
        };
        n
    ];
    let mut steppers: Vec<Stepper> = (0..n)
        .map(|k| Stepper {
            rng: Rng::new(settings.seed, k as u64),
            shift: 0.3,
            turn: 15.0,
            torsion: 30.0,
            tried: [0; 2],
            taken: [0; 2],
            window: [[0; 2]; 2],
            recorded: 0,
        })
        .collect();
    let mut swap_rng = Rng::new(settings.seed, u64::MAX);
    let mut swaps = vec![[0u64; 2]; n.saturating_sub(1)];
    let can_turn = !sys.rotors.is_empty();
    let every = settings.swap_every.max(1);
    let total = settings.total_steps();
    ctx.update(|s| {
        s.tried = vec![[0; 2]; n];
        s.taken = vec![[0; 2]; n];
        s.swaps = swaps.clone();
        s.samples = vec![Vec::new(); n];
    });
    let mut cancelled = false;
    for block in 0..settings.blocks() {
        if ctx.is_cancelled() {
            cancelled = true;
            break;
        }
        let from = block * every;
        let to = (from + every).min(total);
        let stop = || ctx.is_cancelled();
        let chunks: Vec<Vec<Sample>> = walkers
            .par_iter_mut()
            .zip(steppers.par_iter_mut())
            .zip(betas.par_iter())
            .map(|((walker, stepper), &beta)| {
                let mut out = Vec::new();
                for step in from..to {
                    if (step - from) % 256 == 255 && stop() {
                        break;
                    }
                    let equilibrated = step >= settings.equilibration;
                    take_step(
                        &sys,
                        walker,
                        stepper,
                        beta,
                        plan.cage,
                        can_turn,
                        equilibrated,
                    );
                    if !equilibrated && (step + 1) % TUNE_EVERY == 0 {
                        tune(stepper);
                    }
                    if equilibrated
                        && (step - settings.equilibration)
                            .is_multiple_of(settings.sample_every.max(1))
                    {
                        let quench = settings.quench_every > 0
                            && !plan.minima.is_empty()
                            && stepper.recorded % settings.quench_every == 0;
                        stepper.recorded += 1;
                        if let Some(s) = sample(&sys, &plan, walker, quench, &stop) {
                            out.push(s);
                        }
                    }
                }
                out
            })
            .collect();
        if ctx.is_cancelled() {
            cancelled = true;
        }
        // Swaps between neighbours: the even pairs, then the odd, block about.
        for i in (block % 2..n.saturating_sub(1)).step_by(2) {
            let d = (betas[i] - betas[i + 1]) * (walkers[i].energy - walkers[i + 1].energy);
            swaps[i][1] += 1;
            if d >= 0.0 || swap_rng.unit() < d.exp() {
                walkers.swap(i, i + 1);
                swaps[i][0] += 1;
            }
        }
        let (tried, taken): (Vec<_>, Vec<_>) = steppers.iter().map(|s| (s.tried, s.taken)).unzip();
        ctx.update(|s| {
            s.blocks = block + 1;
            s.tried = tried;
            s.taken = taken;
            s.swaps = swaps.clone();
            for (k, chunk) in chunks.into_iter().enumerate() {
                if !chunk.is_empty() {
                    s.samples[k].push(chunk.into());
                }
            }
        });
        ctx.inc_progress();
        if cancelled {
            break;
        }
    }
    let snapshot = {
        let mut out = None;
        ctx.update(|s| out = Some(s.clone()));
        out.unwrap_or_default()
    };
    Ok(McOutcome {
        snapshot,
        cancelled,
    })
}

/// One Metropolis step of `walker` at `beta` (1/kcal·mol⁻¹).
fn take_step(
    sys: &System,
    walker: &mut Walker,
    stepper: &mut Stepper,
    beta: f64,
    cage: f64,
    can_turn: bool,
    counted: bool,
) {
    let bond = can_turn && stepper.rng.unit() < TORSION_SHARE;
    let moved = if bond {
        turn_bond(sys, &walker.coords, stepper.torsion, &mut stepper.rng)
    } else {
        move_b(
            sys,
            &walker.coords,
            stepper.shift,
            stepper.turn,
            &mut stepper.rng,
        )
    };
    let kind = usize::from(bond);
    stepper.window[kind][1] += 1;
    if counted {
        stepper.tried[kind] += 1;
    }
    if separation(&sys.parts, &moved) > cage {
        return;
    }
    let energy = System::energy(sys.minimised(), &moved);
    if !energy.is_finite() {
        return;
    }
    let de = energy - walker.energy;
    if de <= 0.0 || stepper.rng.unit() < (-beta * de).exp() {
        walker.coords = moved;
        walker.energy = energy;
        stepper.window[kind][0] += 1;
        if counted {
            stepper.taken[kind] += 1;
        }
    }
}

/// The step sizes scaled towards [`TARGET_ACCEPTANCE`] by the acceptance since last time.
fn tune(stepper: &mut Stepper) {
    let factor = |[taken, tried]: [u64; 2]| -> f64 {
        if tried < 10 {
            return 1.0;
        }
        let rate = taken as f64 / tried as f64;
        if rate > TARGET_ACCEPTANCE + 0.1 {
            1.15
        } else if rate < TARGET_ACCEPTANCE - 0.1 {
            0.85
        } else {
            1.0
        }
    };
    let clamp = |v: f64, (lo, hi): (f64, f64)| v.clamp(lo, hi);
    let rigid = factor(stepper.window[0]);
    stepper.shift = clamp(stepper.shift * rigid, SHIFT_RANGE);
    stepper.turn = clamp(stepper.turn * rigid, TURN_RANGE);
    stepper.torsion = clamp(stepper.torsion * factor(stepper.window[1]), TORSION_RANGE);
    stepper.window = [[0; 2]; 2];
}

/// `coords` with B turned about its centre by up to `turn` (degrees) about a random axis and
/// shifted by up to `shift` (Å) in a random direction.
fn move_b(sys: &System, coords: &[Vec3], shift: f64, turn: f64, rng: &mut Rng) -> Vec<Vec3> {
    let parts = &sys.parts;
    let centre = centroid(&parts.b.iter().map(|&i| coords[i]).collect::<Vec<_>>());
    let rot = axis_angle(rng.direction(), (rng.unit() * 2.0 - 1.0) * turn);
    let turned = parts.turned(coords, &rot, centre);
    parts.shifted(&turned, geom::scale(rng.direction(), rng.unit() * shift))
}

/// `coords` with one rotatable bond of A or B turned by up to `degrees` either way.
fn turn_bond(sys: &System, coords: &[Vec3], degrees: f64, rng: &mut Rng) -> Vec<Vec3> {
    let mut out = coords.to_vec();
    let k = ((rng.unit() * sys.rotors.len() as f64) as usize).min(sys.rotors.len() - 1);
    let rotor = &sys.rotors[k];
    let [i, j] = rotor.axis;
    let origin = out[i];
    let axis = geom::unit(geom::sub(out[j], out[i])).unwrap_or([0.0, 0.0, 1.0]);
    let angle = (rng.unit() * 2.0 - 1.0) * degrees;
    let rot = rotation(geom::scale(axis, angle.to_radians()));
    for &a in &rotor.side {
        out[a] = geom::add(origin, mat_vec(&rot, geom::sub(out[a], origin)));
    }
    out
}

/// A sample of `walker`, quenched when `quench`; `None` when stopped while quenching.
fn sample(
    sys: &System,
    plan: &Plan,
    walker: &Walker,
    quench: bool,
    stop: &dyn Fn() -> bool,
) -> Option<Sample> {
    let coords = &walker.coords;
    let energy = sys.plain_energy(coords, walker.energy);
    let [ea, eb] = sys.monomer_energies(coords);
    let pose = sys.parts.pose(coords);
    let basin = if quench {
        match search::settle(sys, plan.mode, coords.clone(), stop)? {
            Some((minimum, _, _)) => {
                let print = Fingerprint::of(&sys.parts, &minimum);
                plan.minima
                    .iter()
                    .position(|m| m.matches(&print, plan.threshold))
                    .map_or(Basin::Other, |k| Basin::Minimum(k as u32))
            }
            None => Basin::Other,
        }
    } else {
        Basin::Unknown
    };
    Some(Sample {
        energy: energy as f32,
        interaction: (energy - ea - eb) as f32,
        centres: pose.centres as f32,
        distance: pose.distance as f32,
        slip: pose.slip.map(|v| v as f32),
        tilt: pose.tilt as f32,
        twist: pose.twist as f32,
        basin,
    })
}

type McHandle = JobHandle<McOutcome, McSnapshot>;

/// How far a simulation has got.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct McProgress {
    pub done: usize,
    pub total: usize,
    pub elapsed: Duration,
    pub left: Option<Duration>,
}

/// A replica-exchange Monte Carlo simulation of one model's dimer, running or done.
pub struct McRun {
    id: u64,
    handle: Option<McHandle>,
    pub settings: McSettings,
    /// The search settings it ran under (force field, solvent, which molecule moves, how a
    /// sample is quenched).
    pub search: Settings,
    temperatures: Vec<f64>,
    cage: f64,
    kind: Kind,
    /// The model's molfile and elements, to save the run and to tell whether the model is still
    /// the structure simulated.
    pub(crate) molfile: String,
    pub(crate) elements: Vec<String>,
    pub(crate) terms: Vec<PeriodicTorsion>,
    pub(crate) constraints: Vec<Constraint>,
    pub(crate) formulas: [String; 2],
    /// How many minima samples were matched against (0: populations unknown).
    pub(crate) minima: usize,
    /// Which axes of A's and B's frames mean something (see [`Frame::defined`]).
    pub(crate) defined: [[bool; 2]; 2],
    /// Per temperature, the samples.
    pub(crate) samples: Vec<Vec<Sample>>,
    pub(crate) tried: Vec<[u64; 2]>,
    pub(crate) taken: Vec<[u64; 2]>,
    pub(crate) swaps: Vec<[u64; 2]>,
    blocks: usize,
    pub(crate) cancelled: bool,
    error: Option<String>,
    started: Instant,
    pub(crate) elapsed: Option<Duration>,
    seen: u64,
}

impl McRun {
    /// Start simulating the dimer of `model` in the background. With `search` (a finished
    /// search of this model) its system, settings and minima are used — samples are matched
    /// against its minima, and it may give the start; otherwise the system is set up from
    /// `settings`, `terms` and `constraints` as a search would be.
    pub fn start(
        model: &Model3d,
        settings: &Settings,
        mc: McSettings,
        terms: &[PeriodicTorsion],
        constraints: &[Constraint],
        search: Option<&Run>,
    ) -> Result<McRun, String> {
        super::kind_of(model)?;
        let search = search.filter(|r| !r.is_running() && r.fits(model));
        let (sys, search_settings, kind, minima, threshold, terms, constraints) = match search {
            Some(run) => (
                run.system.clone(),
                run.settings,
                run.kind(),
                run.dimers
                    .iter()
                    .map(|d| d.print.clone())
                    .collect::<Vec<_>>(),
                run.settings.threshold,
                run.terms.clone(),
                run.constraints.clone(),
            ),
            None => {
                let (sys, kind) = Run::system(&model.molfile, settings, terms, constraints)?;
                (
                    Arc::new(sys),
                    *settings,
                    kind,
                    Vec::new(),
                    settings.threshold,
                    terms.to_vec(),
                    constraints.to_vec(),
                )
            }
        };
        let exact = three_d::edit::coords(model);
        let chosen = mc
            .start
            .and_then(|k| search.and_then(|r| r.dimers.get(k)))
            .map(|d| d.coords.clone());
        let start = match chosen {
            Some(coords) => coords,
            None if exact.len() == sys.ab.num_atoms() => exact,
            None => match search.and_then(|r| r.dimers.first()) {
                Some(d) => d.coords.clone(),
                None => placed(&sys, search_settings, mc.seed)?,
            },
        };
        if start.len() != sys.ab.num_atoms() {
            return Err(three_d::Error::Unreadable.to_string());
        }
        let cage = mc
            .cage
            .filter(|c| c.is_finite() && *c > 0.0)
            .unwrap_or_else(|| auto_cage(&sys.parts, &start))
            .max(separation(&sys.parts, &start));
        let defined = [&sys.parts.a, &sys.parts.b]
            .map(|atoms| Frame::defined(Frame::spread(&start, atoms, &sys.parts.heavy)));
        let temperatures = mc.temperatures();
        let plan = Plan {
            settings: mc.clone(),
            temperatures: temperatures.clone(),
            cage,
            start,
            minima: minima.clone(),
            threshold,
            mode: search_settings.mode,
        };
        let job = sys.clone();
        let handle = Engine::global().spawn(McSnapshot::default(), mc.blocks(), move |ctx| {
            run(job, plan, ctx)
        });
        let n = temperatures.len();
        Ok(McRun {
            id: RUNS.fetch_add(1, Ordering::Relaxed),
            handle: Some(handle),
            settings: mc,
            search: search_settings,
            temperatures,
            cage,
            kind,
            molfile: model.molfile.clone(),
            elements: model.atoms.iter().map(|a| a.element.clone()).collect(),
            terms,
            constraints,
            formulas: [sys.a.formula(), sys.b.formula()],
            minima: minima.len(),
            defined,
            samples: vec![Vec::new(); n],
            tried: vec![[0; 2]; n],
            taken: vec![[0; 2]; n],
            swaps: vec![[0; 2]; n.saturating_sub(1)],
            blocks: 0,
            cancelled: false,
            error: None,
            started: Instant::now(),
            elapsed: None,
            seen: 0,
        })
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn temperatures(&self) -> &[f64] {
        &self.temperatures
    }

    /// The cage the run used: the largest distance (Å) between the molecules' centres.
    pub fn cage(&self) -> f64 {
        self.cage
    }

    pub fn formulas(&self) -> [String; 2] {
        self.formulas.clone()
    }

    /// How many of the search's minima samples were matched against (0: none).
    pub fn minima(&self) -> usize {
        self.minima
    }

    pub fn has_restraints(&self) -> bool {
        !self.constraints.is_empty()
    }

    /// The samples at the `k`-th temperature.
    pub fn samples(&self, k: usize) -> &[Sample] {
        self.samples.get(k).map_or(&[], Vec::as_slice)
    }

    /// Whether `quantity` means something for these molecules.
    pub fn is_defined(&self, quantity: Quantity) -> bool {
        quantity.is_defined(self.defined)
    }

    /// The acceptance at the `k`-th temperature, `[rigid, bond]` (NaN when none was tried).
    pub fn acceptance(&self, k: usize) -> [f64; 2] {
        let (Some(tried), Some(taken)) = (self.tried.get(k), self.taken.get(k)) else {
            return [f64::NAN; 2];
        };
        [0, 1].map(|m| {
            if tried[m] == 0 {
                f64::NAN
            } else {
                taken[m] as f64 / tried[m] as f64
            }
        })
    }

    /// The share of swaps taken between the `k`-th and next temperatures.
    pub fn swap_rate(&self, k: usize) -> f64 {
        match self.swaps.get(k) {
            Some(&[taken, tried]) if tried > 0 => taken as f64 / tried as f64,
            _ => f64::NAN,
        }
    }

    /// The share of the quenched samples at the `k`-th temperature in each of the search's
    /// minima, then in none of them (`len` = minima + 1); empty when none was quenched.
    pub fn populations(&self, k: usize) -> Vec<f64> {
        let mut counts = vec![0usize; self.minima + 1];
        for s in self.samples(k) {
            match s.basin {
                Basin::Minimum(m) if (m as usize) < self.minima => counts[m as usize] += 1,
                Basin::Minimum(_) | Basin::Other => counts[self.minima] += 1,
                Basin::Unknown => {}
            }
        }
        let total: usize = counts.iter().sum();
        if total == 0 {
            return Vec::new();
        }
        counts.iter().map(|&c| c as f64 / total as f64).collect()
    }

    pub fn is_running(&self) -> bool {
        self.handle.is_some()
    }

    pub fn cancel(&mut self) {
        if let Some(handle) = &self.handle {
            handle.cancel();
        }
    }

    pub fn was_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Take in what the simulation has done since last asked. Whether anything changed.
    pub fn poll(&mut self) -> bool {
        let Some(handle) = &self.handle else {
            return false;
        };
        if handle.is_finished() {
            let handle = self.handle.take().expect("running");
            self.elapsed = Some(self.started.elapsed());
            match handle.wait_blocking() {
                Ok(outcome) => {
                    self.cancelled = outcome.cancelled;
                    self.take(&outcome.snapshot);
                }
                Err(e) => self.error = Some(e.to_string()),
            }
            return true;
        }
        let snapshot = handle.snapshot();
        if snapshot.version == self.seen {
            return false;
        }
        self.seen = snapshot.version;
        self.take(&snapshot.data);
        true
    }

    fn take(&mut self, snapshot: &McSnapshot) {
        self.blocks = snapshot.blocks;
        if !snapshot.tried.is_empty() {
            self.tried.clone_from(&snapshot.tried);
            self.taken.clone_from(&snapshot.taken);
            self.swaps.clone_from(&snapshot.swaps);
        }
        for (have, chunks) in self.samples.iter_mut().zip(&snapshot.samples) {
            let total: usize = chunks.iter().map(|c| c.len()).sum();
            if total < have.len() {
                have.clear();
            }
            let mut skip = have.len();
            for chunk in chunks {
                if skip >= chunk.len() {
                    skip -= chunk.len();
                    continue;
                }
                have.extend_from_slice(&chunk[skip..]);
                skip = 0;
            }
        }
    }

    /// Block until the simulation ends (tests).
    pub fn wait(&mut self) {
        while self.is_running() {
            self.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn progress(&self) -> McProgress {
        let total = self.settings.blocks().max(1);
        let done = self.blocks.min(total);
        let elapsed = self.elapsed.unwrap_or_else(|| self.started.elapsed());
        let left = (self.is_running() && done > 0 && done < total)
            .then(|| elapsed.mul_f64((total - done) as f64 / done as f64));
        McProgress {
            done,
            total,
            elapsed,
            left,
        }
    }

    /// Whether `model` is still the structure simulated (or, for two copies, the monomer or
    /// the two copies of it).
    pub fn fits(&self, model: &Model3d) -> bool {
        let elements: Vec<&str> = model.atoms.iter().map(|a| a.element.as_str()).collect();
        let simulated: Vec<&str> = self.elements.iter().map(String::as_str).collect();
        if elements == simulated {
            return true;
        }
        let half = |whole: &[&str], part: &[&str]| {
            whole.len() == 2 * part.len()
                && whole[..part.len()] == *part
                && whole[part.len()..] == *part
        };
        self.kind == Kind::Copies && (half(&elements, &simulated) || half(&simulated, &elements))
    }

    /// Every sample as CSV: the temperature, then the sample's values.
    pub fn to_csv(&self) -> String {
        samples_csv(&self.temperatures, &self.samples)
    }

    /// Read samples back from [`McRun::to_csv`]'s text, per temperature of `temperatures`;
    /// `None` when it does not parse.
    pub(crate) fn samples_from_csv(text: &str, temperatures: &[f64]) -> Option<Vec<Vec<Sample>>> {
        let mut out = vec![Vec::new(); temperatures.len()];
        for line in text.lines().skip(1).filter(|l| !l.trim().is_empty()) {
            let fields: Vec<&str> = line.split(',').collect();
            if fields.len() != 10 {
                return None;
            }
            let t: f64 = fields[0].parse().ok()?;
            let k = temperatures.iter().position(|&x| (x - t).abs() < 0.01)?;
            let f = |i: usize| fields[i].parse::<f32>().ok();
            let basin = match fields[9] {
                "" => Basin::Unknown,
                "other" => Basin::Other,
                n => Basin::Minimum(n.parse::<u32>().ok()?.checked_sub(1)?),
            };
            out[k].push(Sample {
                energy: f(1)?,
                interaction: f(2)?,
                centres: f(3)?,
                distance: f(4)?,
                slip: [f(5)?, f(6)?],
                tilt: f(7)?,
                twist: f(8)?,
                basin,
            });
        }
        Some(out)
    }
}

impl Drop for McRun {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// `samples` (per temperature of `temperatures`) as CSV: the temperature, then each value.
fn samples_csv(temperatures: &[f64], samples: &[Vec<Sample>]) -> String {
    let mut out = String::from(
        "temperature_K,energy,interaction,centres,distance,slip_x,slip_y,tilt,twist,minimum\n",
    );
    for (t, samples) in temperatures.iter().zip(samples) {
        for s in samples {
            let basin = match s.basin {
                Basin::Unknown => String::new(),
                Basin::Other => "other".to_owned(),
                Basin::Minimum(k) => (k + 1).to_string(),
            };
            out.push_str(&format!(
                "{t:.2},{},{},{},{},{},{},{},{},{basin}\n",
                s.energy,
                s.interaction,
                s.centres,
                s.distance,
                s.slip[0],
                s.slip[1],
                s.tilt,
                s.twist
            ));
        }
    }
    out
}

/// B put against A at random and settled as a rigid body: a start when there is no dimer yet
/// (one molecule, no search).
fn placed(sys: &System, settings: Settings, seed: u64) -> Result<Vec<Vec3>, String> {
    let mut rng = Rng::new(seed, u64::MAX - 1);
    let coords = search::place(sys, settings.contact, &mut rng);
    match search::settle(sys, Mode::Rigid, coords, &|| false) {
        Some(Some((coords, _, _))) => Ok(coords),
        _ => Err(t!("dimer.mc.no_start").to_owned()),
    }
}

/// A finished simulation, as a package saves it in two parts (see [`crate::io::package`]):
/// `dimers/mc.json` ([`SavedMc::meta_json`]), everything but the samples, and `dimers/mc.csv`
/// ([`SavedMc::to_csv`]), the samples as the window's Export CSV writes them.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedMc {
    pub settings: McSettings,
    pub search: Settings,
    pub molfile: String,
    pub elements: Vec<String>,
    pub terms: Vec<PeriodicTorsion>,
    pub constraints: Vec<Constraint>,
    pub temperatures: Vec<f64>,
    pub cage: f64,
    pub copies: bool,
    pub formulas: [String; 2],
    pub minima: usize,
    pub defined: [[bool; 2]; 2],
    pub samples: Vec<Vec<Sample>>,
    pub tried: Vec<[u64; 2]>,
    pub taken: Vec<[u64; 2]>,
    pub swaps: Vec<[u64; 2]>,
    pub blocks: usize,
    pub cancelled: bool,
    pub elapsed: Duration,
}

/// `dimers/mc.json`, built and taken apart field by field.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct McMeta {
    settings: McSettings,
    search: Settings,
    structure: String,
    elements: Vec<String>,
    #[serde(deserialize_with = "crate::serde_compat::known_elements")]
    terms: Vec<PeriodicTorsion>,
    #[serde(deserialize_with = "crate::serde_compat::known_elements")]
    constraints: Vec<Constraint>,
    temperatures: Vec<f64>,
    cage: f64,
    copies: bool,
    formulas: [String; 2],
    minima: usize,
    defined: [[bool; 2]; 2],
    tried: Vec<[u64; 2]>,
    taken: Vec<[u64; 2]>,
    swaps: Vec<[u64; 2]>,
    blocks: usize,
    cancelled: bool,
    elapsed: Duration,
}

impl SavedMc {
    /// `dimers/mc.json`.
    pub fn meta_json(&self) -> Vec<u8> {
        let meta = McMeta {
            settings: self.settings.clone(),
            search: self.search,
            structure: self.molfile.clone(),
            elements: self.elements.clone(),
            terms: self.terms.clone(),
            constraints: self.constraints.clone(),
            temperatures: self.temperatures.clone(),
            cage: self.cage,
            copies: self.copies,
            formulas: self.formulas.clone(),
            minima: self.minima,
            defined: self.defined,
            tried: self.tried.clone(),
            taken: self.taken.clone(),
            swaps: self.swaps.clone(),
            blocks: self.blocks,
            cancelled: self.cancelled,
            elapsed: self.elapsed,
        };
        serde_json::to_vec_pretty(&meta).expect("a simulation always serialises")
    }

    /// `dimers/mc.csv`.
    pub fn to_csv(&self) -> String {
        samples_csv(&self.temperatures, &self.samples)
    }

    /// The simulation saved in `meta` and `csv`; the error says what does not hold.
    pub fn from_parts(meta: &[u8], csv: &str) -> Result<Self, String> {
        let m: McMeta = serde_json::from_slice(meta).map_err(|e| e.to_string())?;
        let mismatch = || t!("io.package.dimer_mc_mismatch").to_owned();
        let n = m.temperatures.len();
        if n == 0 || m.temperatures.iter().any(|t| !t.is_finite() || *t <= 0.0) {
            return Err(mismatch());
        }
        let samples = McRun::samples_from_csv(csv, &m.temperatures).ok_or_else(mismatch)?;
        let fits = samples.iter().flatten().all(|s| match s.basin {
            Basin::Minimum(k) => (k as usize) < m.minima,
            _ => true,
        });
        if !fits {
            return Err(mismatch());
        }
        let per = |v: Vec<[u64; 2]>, len: usize| if v.len() == len { v } else { vec![[0; 2]; len] };
        Ok(Self {
            settings: m.settings,
            search: m.search,
            molfile: m.structure,
            elements: m.elements,
            terms: m.terms,
            constraints: m.constraints,
            temperatures: m.temperatures,
            cage: m.cage,
            copies: m.copies,
            formulas: m.formulas,
            minima: m.minima,
            defined: m.defined,
            samples,
            tried: per(m.tried, n),
            taken: per(m.taken, n),
            swaps: per(m.swaps, n.saturating_sub(1)),
            blocks: m.blocks,
            cancelled: m.cancelled,
            elapsed: m.elapsed,
        })
    }
}

impl McRun {
    /// The simulation as a package saves it: `None` while it runs or when it failed.
    pub fn to_saved(&self) -> Option<SavedMc> {
        if self.is_running() || self.error.is_some() {
            return None;
        }
        Some(SavedMc {
            settings: self.settings.clone(),
            search: self.search,
            molfile: self.molfile.clone(),
            elements: self.elements.clone(),
            terms: self.terms.clone(),
            constraints: self.constraints.clone(),
            temperatures: self.temperatures.clone(),
            cage: self.cage,
            copies: self.kind == Kind::Copies,
            formulas: self.formulas.clone(),
            minima: self.minima,
            defined: self.defined,
            samples: self.samples.clone(),
            tried: self.tried.clone(),
            taken: self.taken.clone(),
            swaps: self.swaps.clone(),
            blocks: self.blocks,
            cancelled: self.cancelled,
            elapsed: self.progress().elapsed,
        })
    }

    /// The finished simulation `saved` holds, as it was when saved.
    pub fn from_saved(saved: SavedMc) -> McRun {
        McRun {
            id: RUNS.fetch_add(1, Ordering::Relaxed),
            handle: None,
            settings: saved.settings,
            search: saved.search,
            temperatures: saved.temperatures,
            cage: saved.cage,
            kind: if saved.copies {
                Kind::Copies
            } else {
                Kind::Pair
            },
            molfile: saved.molfile,
            elements: saved.elements,
            terms: saved.terms,
            constraints: saved.constraints,
            formulas: saved.formulas,
            minima: saved.minima,
            defined: saved.defined,
            samples: saved.samples,
            tried: saved.tried,
            taken: saved.taken,
            swaps: saved.swaps,
            blocks: saved.blocks,
            cancelled: saved.cancelled,
            error: None,
            started: Instant::now(),
            elapsed: Some(saved.elapsed),
            seen: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dimer::tests::{molecule, search as run_search};
    use crate::three_d::ForceField;

    fn quick() -> McSettings {
        McSettings {
            replicas: 3,
            t_min: 300.0,
            t_max: 600.0,
            steps: 3000,
            equilibration: 500,
            swap_every: 50,
            sample_every: 10,
            quench_every: 10,
            ..McSettings::default()
        }
    }

    #[test]
    fn the_ladder_is_geometric() {
        let t = McSettings {
            t_min: 300.0,
            t_max: 1200.0,
            replicas: 3,
            ..McSettings::default()
        }
        .temperatures();
        assert_eq!(t.len(), 3);
        assert!((t[0] - 300.0).abs() < 1e-9 && (t[1] - 600.0).abs() < 1e-9);
        assert!((t[2] - 1200.0).abs() < 1e-9);
        let one = McSettings {
            replicas: 1,
            ..McSettings::default()
        };
        assert_eq!(one.temperatures(), vec![298.15]);
    }

    #[test]
    fn histograms_and_means() {
        let h = Histogram::of([0.0, 0.1, 0.9, 1.0, f64::NAN].into_iter(), 2, None);
        assert_eq!(h.counts, vec![2, 2]);
        let d = h.densities();
        assert!((d[0].0 - 0.25).abs() < 1e-12 && (d[0].1 - 0.5).abs() < 1e-12);
        let (m, sd) = mean_sd([1.0, 3.0].into_iter());
        assert!((m - 2.0).abs() < 1e-12 && (sd - 1.0).abs() < 1e-12);
        assert!(mean_sd(std::iter::empty()).0.is_nan());
    }

    #[test]
    fn an_ion_pair_stays_in_its_minimum_when_cold() {
        let model = molecule("ammonium_acetate", ForceField::Mmff94);
        let search = run_search(&model, Settings::default());
        assert!(!search.dimers.is_empty());
        let mut mc =
            McRun::start(&model, &search.settings, quick(), &[], &[], Some(&search)).unwrap();
        mc.wait();
        assert!(mc.error().is_none(), "{:?}", mc.error());
        assert_eq!(mc.temperatures().len(), 3);
        let cold = mc.samples(0);
        assert_eq!(cold.len(), 300);
        assert!(
            cold.iter()
                .all(|s| f64::from(s.centres) <= mc.cage() + 1e-4)
        );
        let pops = mc.populations(0);
        assert_eq!(pops.len(), mc.minima() + 1);
        assert!((pops.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        assert!(pops[0] > 0.8, "{pops:?}");
        let [rigid, _] = mc.acceptance(0);
        assert!(rigid > 0.1 && rigid < 0.8, "{rigid}");
        // The energies are the force field's: a sample's matches the dimer's energy nearby.
        let (mean, _) = mean_sd(cold.iter().map(|s| f64::from(s.energy)));
        assert!(mean > search.dimers[0].energy && mean < search.dimers[0].energy + 15.0);
        // Hotter walkers have the higher energies.
        let hot = mean_sd(mc.samples(2).iter().map(|s| f64::from(s.energy))).0;
        assert!(hot > mean, "{hot} {mean}");
        // Same seed, same samples.
        let mut again =
            McRun::start(&model, &search.settings, quick(), &[], &[], Some(&search)).unwrap();
        again.wait();
        assert_eq!(again.samples(1), mc.samples(1));
        // Written and read back.
        let read = McRun::samples_from_csv(&mc.to_csv(), mc.temperatures()).unwrap();
        assert_eq!(read[0].len(), cold.len());
        assert_eq!(read[0][0].basin, cold[0].basin);
        assert!((read[0][5].energy - cold[5].energy).abs() < 1e-3);
        let saved = mc.to_saved().unwrap();
        let back = SavedMc::from_parts(&saved.meta_json(), &saved.to_csv()).unwrap();
        assert_eq!(back.temperatures, saved.temperatures);
        assert_eq!(back.minima, saved.minima);
        assert_eq!(back.samples[0].len(), saved.samples[0].len());
        let reopened = McRun::from_saved(back);
        assert!(!reopened.is_running() && reopened.fits(&model));
        assert_eq!(reopened.populations(0).len(), pops.len());
        assert!(SavedMc::from_parts(&saved.meta_json(), "x\n1,2\n").is_err());
    }

    #[test]
    fn a_restrained_run_needs_no_search() {
        let model = molecule("ammonium_acetate", ForceField::Mmff94);
        let coords = three_d::edit::coords(&model);
        let target = geom::distance(coords[0], coords[4]) + 0.8;
        let constraints = [Constraint::Fix(2), Constraint::Distance([0, 4], target)];
        let settings = Settings {
            move_first: true,
            ..Settings::default()
        };
        let mut mc = McRun::start(
            &model,
            &settings,
            McSettings {
                quench_every: 0,
                ..quick()
            },
            &[],
            &constraints,
            None,
        );
        let mc = mc.as_mut().unwrap();
        mc.wait();
        assert!(mc.error().is_none(), "{:?}", mc.error());
        assert!(mc.populations(0).is_empty(), "no search, no populations");
        assert_eq!(mc.samples(0).len(), 300);
    }

    #[test]
    fn a_run_without_a_search_starts_from_a_placement_and_can_be_cancelled() {
        let model = molecule("benzene", ForceField::Mmff94);
        let mut mc = McRun::start(
            &model,
            &Settings::default(),
            McSettings {
                steps: 10_000_000,
                ..quick()
            },
            &[],
            &[],
            None,
        )
        .unwrap();
        assert!(mc.is_running());
        let asked = Instant::now();
        while mc.progress().done == 0 && asked.elapsed() < Duration::from_secs(20) {
            mc.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        mc.cancel();
        mc.wait();
        assert!(mc.was_cancelled());
        assert!(asked.elapsed() < Duration::from_secs(30));
        assert!(!mc.samples(0).is_empty() || mc.progress().done > 0);
        // Benzene's frame: a normal, but no x axis to twist about.
        assert!(mc.is_defined(Quantity::Tilt));
        assert!(!mc.is_defined(Quantity::Twist));
    }
}
