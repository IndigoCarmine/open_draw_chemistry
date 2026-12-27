//! A long conformer search on the processor and the graphics card together (see
//! [`crate::compute::share`]), as a job like the library's own.
//!
//! What the card does is the library's: many minimisations at once (`GpuMinimizer`) for the
//! methods with starting geometries, whole chains of hops (`basin_hopping_gpu`) for Monte Carlo.
//! It computes UFF, MMFF94 and GAFF, in single precision, without restraints, fixed atoms or
//! dihedral interactions: a search with any of those, or under AM1 or MACE, is not brought here
//! ([`suits`]), and that the card's force field is the app's is checked first ([`tables`]).
//! Every minimum it finds is then minimised further on the processor with the app's own settings:
//! the geometries and energies listed are double precision's, whichever device was there first.
//!
//! The parts shared out ([`Work`]) are the starting geometries, or [`BLOCK`]s of chains; each
//! has its own random numbers. The card takes another path downhill than the processor, so some
//! starts end in another minimum on it (4 to 8 % for small molecules, more for long chains), and
//! its chains of hops part from the processor's.

use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use molecule_optimizer_rs::calc::conformer::deduplicate;
use molecule_optimizer_rs::calc::{
    BasinHoppingOptions, BasinHoppingResult, BasinHoppingSnapshot, BasinMinimum, Conformer,
    ConformerSearchOptions, ConformerSearchResult, ConformerSearchSnapshot, SharedBuilder,
};
use molecule_optimizer_rs::core::geometry::kabsch_rmsd;
use molecule_optimizer_rs::fast::gpu::GpuMinimizeOptions;
use molecule_optimizer_rs::fast::{FastBuilder, FastForceField, FastOptions};
use molecule_optimizer_rs::ff::ForceField as Field;
use molecule_optimizer_rs::optim::{self, IterationInfo, MinimizeStatus};
use molecule_optimizer_rs::tasks::{Engine, JobHandle};
use molecule_optimizer_rs::{Error as MoError, Molecule};
use rayon::prelude::*;

use super::hopping::{GuardedBuilder, is_slow, relaxed};
use crate::compute::gpu::{Card, Session, engine};
use crate::compute::share::{self, Lane, Limits, Pace, Work};
use crate::compute::{self, Devices, Off, Status};
use crate::three_d::geom::{self, Vec3};
use crate::three_d::{self, ForceField};

/// Fewer starting geometries than this are the processor's alone: they are done before a card
/// would be ready, and keep it far from busy.
const FEWEST: usize = 128;
/// Chains of one part. The library numbers a call's chains from 0, so each part has a seed of
/// its own.
const BLOCK: usize = 64;
/// From this many atoms the library has the card do a few chains at a time, each spread over
/// it: a part is then so many.
const LARGE: usize = 300;
const LARGE_BLOCK: usize = 8;
/// The most atoms of those a processor's own card is given: with 624 the window's frames took up
/// to 52 ms on a small one (two compute units), and the library's submissions grow with them.
const INTEGRATED_ATOMS: usize = 650;
/// Minima each part of Monte Carlo hands over at least.
const KEPT_PER_PART: usize = 40;
/// Parts of Monte Carlo the processor has under way at once: each spreads over its threads, and
/// the second fills those the last chains of the first leave idle.
const HOP_LANES: usize = 2;
/// Evaluations of one submission of the library's minimiser.
const EVALUATIONS: usize = 40;
/// What a slow card (a processor's own) computes in one evaluation of a submission within its
/// time: structures times atoms squared.
const FIRST_LOAD: f64 = 7.0e4;
/// How often the search shows what it has found.
const PUBLISH: Duration = Duration::from_millis(100);

/// What a search has the devices do.
pub(super) type Watched = Arc<Mutex<Status>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The card's name for the kind of terms of `force_field`, `None` for one it cannot compute.
fn kind(force_field: ForceField) -> Option<&'static str> {
    match force_field {
        ForceField::Uff => Some("uff"),
        ForceField::Mmff94 | ForceField::Mmff94s => Some("mmff"),
        ForceField::Gaff | ForceField::Gaff2 => Some("gaff"),
        ForceField::Am1 | ForceField::Mace => None,
    }
}

/// Whether to share a search under `force_field` between the devices, and what there is to say
/// about the card if not. `plain`: without restraints, fixed atoms and dihedral interactions.
pub(super) fn suits(
    devices: Devices,
    force_field: ForceField,
    plain: bool,
    parts: Parts,
    atoms: usize,
) -> Result<&'static str, Option<Off>> {
    if devices == Devices::CpuOnly {
        return Err(None);
    }
    let enough = match parts {
        Parts::Starts(n) => n >= FEWEST,
        Parts::Chains(n) => n >= 2 * block(atoms),
    };
    let Some(kind) = kind(force_field).filter(|_| plain) else {
        // Of a search that is over in a moment there is nothing to say.
        let long = enough || is_slow(force_field);
        return Err(long.then_some(Off::Unsupported));
    };
    if !enough {
        return Err(None);
    }
    let kind = match parts {
        Parts::Starts(_) => kind,
        Parts::Chains(_) => hop_kind(kind),
    };
    if compute::known_slower(kind, atoms) {
        return Err(Some(Off::Slower));
    }
    Ok(kind)
}

fn hop_kind(kind: &str) -> &'static str {
    match kind {
        "uff" => "uff hops",
        "mmff" => "mmff hops",
        _ => "gaff hops",
    }
}

/// What a search consists of.
#[derive(Debug, Clone, Copy)]
pub(super) enum Parts {
    Starts(usize),
    Chains(usize),
}

fn block(atoms: usize) -> usize {
    if atoms >= LARGE { LARGE_BLOCK } else { BLOCK }
}

type AppFast = FastBuilder<SharedBuilder>;

/// `builder`'s force field for `mol` as the tables the card computes from, or `None` when they
/// are not all of it: the energy of the model must be that of `field`.
fn tables(
    builder: &SharedBuilder,
    mol: &Molecule,
    field: &dyn Field,
) -> Option<(AppFast, FastForceField)> {
    let fast = FastBuilder::new(builder.clone(), FastOptions::exact());
    let tables = fast.build_fast(mol, &[]).ok()?;
    let at = flat(&mol.coords);
    let (own, theirs) = (field.energy(&at), tables.energy(&at));
    // The library itself refuses restraints and terms its shader lacks.
    ((own - theirs).abs() <= 1.0e-6 * own.abs().max(1.0)).then_some((fast, tables))
}

fn flat(coords: &[Vec3]) -> Vec<f64> {
    coords.iter().flatten().copied().collect()
}

fn points(flat: &[f64]) -> Vec<Vec3> {
    flat.as_chunks::<3>().0.to_vec()
}

/// Have the card, once another calculation is done with it; `None` when it is not needed any
/// more, or cannot be had (`lane` then knows why).
fn session(lane: &mut Lane<'_>) -> Option<Session> {
    loop {
        match Session::open() {
            Some(Ok(session)) => return Some(session),
            Some(Err(off)) => {
                lane.off(off);
                return None;
            }
            None if lane.over() => return None,
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// How many structures of `atoms` atoms `card` is given first.
fn first_load(card: &Card, atoms: usize) -> usize {
    let load = FIRST_LOAD * if card.integrated { 1.0 } else { 10.0 };
    (load / (atoms * atoms).max(1) as f64) as usize
}

/// Ready what `force_field` needs for `mol` (GAFF's charges), and set it up.
fn field(
    mol: &Molecule,
    builder: &SharedBuilder,
    force_field: ForceField,
    stop: &AtomicBool,
) -> Result<Box<dyn Field>, MoError> {
    match three_d::prepare(mol, force_field, Some(stop)) {
        Ok(true) => builder.build_dyn(mol, &[]),
        Ok(false) => Err(MoError::Cancelled),
        Err(e) => Err(MoError::ForceField(e.to_string())),
    }
}

/// A search to share out.
pub(super) struct Search {
    pub mol: Arc<Molecule>,
    pub builder: SharedBuilder,
    pub force_field: ForceField,
    /// See [`suits`].
    pub kind: &'static str,
    pub watched: Watched,
    /// Stops the setting up.
    pub stop: Arc<AtomicBool>,
    /// See [`Work::worth`].
    pub worth: Duration,
}

impl Search {
    fn ended(&self, status: &Status) {
        if status.off == Some(Off::Slower) {
            compute::note_slower(self.kind, self.mol.num_atoms());
        }
        *lock(&self.watched) = status.clone();
    }

    /// Search from starting geometries: what [`Engine::conformer_search`] does.
    pub fn starts(
        self,
        options: ConformerSearchOptions,
    ) -> JobHandle<ConformerSearchResult, ConformerSearchSnapshot> {
        let total = options.num_conformers;
        let first = ConformerSearchSnapshot {
            total,
            ..Default::default()
        };
        engine().spawn(first, total, move |ctx| {
            let field = field(&self.mol, &self.builder, self.force_field, &self.stop)?;
            let warnings = field.warnings().to_vec();
            let work = Arc::new(Starts {
                mol: self.mol.clone(),
                builder: self.builder.clone(),
                field,
                options,
                found: Mutex::default(),
                watched: self.watched.clone(),
                worth: self.worth,
            });
            // What is shown of it: how many of the starts done, and their conformers.
            let (mut shown, mut seen, mut unique) = (Instant::now(), 0, Vec::new());
            let ended = share::run(
                &work,
                Engine::global().num_threads(),
                true,
                Status::default(),
                || {
                    if shown.elapsed() >= PUBLISH {
                        let found = lock(&work.found);
                        let new = &found.order[seen..];
                        unique.extend(new.iter().filter_map(|id| found.by_start[id].clone()));
                        seen = found.order.len();
                        let (done, failed) = found.counts();
                        drop(found);
                        unique = deduplicate(std::mem::take(&mut unique), &work.mol, &work.options);
                        ctx.update(|s| {
                            s.found.clone_from(&unique);
                            s.completed = done;
                            s.failed = failed;
                        });
                        shown = Instant::now();
                    }
                    ctx.is_cancelled()
                },
            );
            self.ended(&ended.status);
            if let Some(why) = ended.panicked {
                return Err(MoError::Job(why));
            }
            let found = std::mem::take(&mut *lock(&work.found));
            let (_, failed) = found.counts();
            let all: Vec<Conformer> = found.by_start.into_values().flatten().collect();
            if all.is_empty() && !ended.cancelled {
                return Err(MoError::Embedding("no conformer could be generated".into()));
            }
            Ok(ConformerSearchResult {
                conformers: deduplicate(all.clone(), &work.mol, &work.options),
                all,
                failed,
                cancelled: ended.cancelled,
                warnings,
            })
        })
    }

    /// Search by hops: what [`Engine::basin_hopping`] does.
    pub fn hops(
        self,
        options: BasinHoppingOptions,
    ) -> JobHandle<BasinHoppingResult, BasinHoppingSnapshot> {
        let total = options.num_chains.saturating_mul(options.num_hops);
        let first = BasinHoppingSnapshot {
            hops: 0,
            total,
            best_energy: f64::INFINITY,
        };
        engine().spawn(first, total, move |ctx| {
            let field = field(&self.mol, &self.builder, self.force_field, &self.stop)?;
            let halt = Arc::new(AtomicBool::new(false));
            let guarded = GuardedBuilder {
                inner: self.builder.clone(),
                force_field: self.force_field,
                fixed: Vec::new(),
                stop: halt.clone(),
            };
            let work = Arc::new(Hops {
                guarded: Arc::new(guarded),
                halt,
                block: block(self.mol.num_atoms()),
                mol: self.mol.clone(),
                builder: self.builder.clone(),
                field,
                options,
                found: Mutex::default(),
                live: Mutex::new(Live {
                    best: f64::INFINITY,
                    ..Live::default()
                }),
                watched: self.watched.clone(),
                worth: self.worth,
            });
            let mut shown = Instant::now();
            let ended = share::run(&work, HOP_LANES, true, Status::default(), || {
                if shown.elapsed() >= PUBLISH {
                    shown = Instant::now();
                    let live = lock(&work.live);
                    let (hops, best) = (live.hops().min(total), live.best);
                    drop(live);
                    ctx.update(|s| {
                        s.hops = hops;
                        s.best_energy = s.best_energy.min(best);
                    });
                }
                ctx.is_cancelled()
            });
            self.ended(&ended.status);
            if let Some(why) = ended.panicked.or_else(|| lock(&work.found).error.take()) {
                return Err(MoError::Job(why));
            }
            let found = std::mem::take(&mut lock(&work.found).parts);
            Ok(merged(&work.mol, &work.options, found, ended.cancelled))
        })
    }
}

// ---------------------------------------------------------------------------
// Starting geometries
// ---------------------------------------------------------------------------

#[derive(Default)]
struct StartsFound {
    /// By starting geometry; `None` for one that failed.
    by_start: BTreeMap<usize, Option<Conformer>>,
    /// The starts in the order they were done.
    order: Vec<usize>,
}

impl StartsFound {
    fn keep(&mut self, start: usize, conformer: Option<Conformer>) {
        // Done on both devices: the first counts.
        if let std::collections::btree_map::Entry::Vacant(place) = self.by_start.entry(start) {
            place.insert(conformer);
            self.order.push(start);
        }
    }

    /// Minimised and failed.
    fn counts(&self) -> (usize, usize) {
        let done = self.by_start.values().filter(|c| c.is_some()).count();
        (done, self.by_start.len() - done)
    }
}

struct Starts {
    mol: Arc<Molecule>,
    builder: SharedBuilder,
    field: Box<dyn Field>,
    options: ConformerSearchOptions,
    found: Mutex<StartsFound>,
    watched: Watched,
    worth: Duration,
}

/// Stops a minimisation once `stop` is raised.
fn until(stop: &AtomicBool) -> impl FnMut(&IterationInfo<'_>) -> ControlFlow<()> {
    move |_: &IterationInfo<'_>| {
        if stop.load(Ordering::Relaxed) {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

impl Starts {
    /// Minimise from `coords`; `None` if stopped.
    fn minimise(&self, start: usize, coords: Vec<f64>, stop: &AtomicBool) -> Option<Conformer> {
        let mut at = coords;
        let options = &self.options.minimize;
        let done = optim::minimize_with(&*self.field, &mut at, options, false, &mut until(stop));
        (done.status != MinimizeStatus::Cancelled).then(|| Conformer {
            id: start,
            coords: points(&at),
            energy: done.energy,
            status: done.status,
            iterations: done.iterations,
        })
    }

    fn start(&self, start: usize, stop: &AtomicBool) -> Result<Vec<f64>, MoError> {
        let generator = &self.options.generator;
        let coords = generator.generate(&self.mol, start, &mut until(stop))?;
        Ok(flat(&coords))
    }
}

impl Work for Starts {
    fn parts(&self) -> usize {
        self.options.num_conformers
    }

    fn worth(&self) -> Duration {
        self.worth
    }

    fn on_cpu(&self, start: usize, stop: &AtomicBool) -> bool {
        // In the library's pool, as its own searches: the threads calling this only wait.
        Engine::global().install(|| {
            let found = match self.start(start, stop) {
                Ok(coords) => match self.minimise(start, coords, stop) {
                    Some(conformer) => Some(conformer),
                    None => return false,
                },
                Err(_) if stop.load(Ordering::Relaxed) => return false,
                Err(_) => None,
            };
            lock(&self.found).keep(start, found);
            true
        })
    }

    fn on_gpu(&self, lane: &mut Lane<'_>) {
        let Some((_, tables)) = tables(&self.builder, &self.mol, &*self.field) else {
            return lane.off(Off::Unsupported);
        };
        let Some(mut session) = session(lane) else {
            return;
        };
        let least = 2 * engine().num_threads();
        let limits = Limits {
            first: first_load(&session.card, self.mol.num_atoms()).max(least),
            least,
            submission: session.card.longest_submission(),
        };
        let name = session.card.name.clone();
        lane.opened(&name, limits);
        // The first is minimised once more before the time is taken, to have the programs compiled.
        let mut last = None;
        let mut compiled = false;
        while let Some(parts) = lane.take(self, last) {
            let stop = lane.stop();
            let starts: Vec<(usize, Result<Vec<f64>, MoError>)> = Engine::global().install(|| {
                let parts = parts.clone().into_par_iter();
                parts.map(|id| (id, self.start(id, stop))).collect()
            });
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let good: Vec<(usize, &[f64])> = starts
                .iter()
                .filter_map(|(id, s)| Some((*id, s.as_ref().ok()?.as_slice())))
                .collect();
            let systems: Vec<(&FastForceField, &[f64])> =
                good.iter().map(|&(_, at)| (&tables, at)).collect();
            let run = session.run(|card| {
                let minimise = |systems: &[(&FastForceField, &[f64])]| {
                    let options = GpuMinimizeOptions {
                        max_iters: self.options.minimize.max_iters,
                        ..Default::default()
                    };
                    engine().install(|| card.minimizer.minimize(systems, &options).ok())
                };
                if !std::mem::replace(&mut compiled, true) {
                    minimise(&systems[..systems.len().min(1)])?;
                }
                let begun = Instant::now();
                let done = minimise(&systems)?;
                Some((done, begun.elapsed()))
            });
            let Ok((minima, took)) = run else {
                return lane.off(Off::Failed);
            };
            // Structures still being minimised in each submission, against all in the first.
            let submissions = |iterations: usize| iterations.div_ceil(EVALUATIONS).max(1);
            let busy: usize = minima.iter().map(|m| submissions(m.iterations)).sum();
            let submission = took.mul_f64(minima.len() as f64 / busy.max(1) as f64);
            let begun = Instant::now();
            let polished: Vec<Option<Conformer>> = Engine::global().install(|| {
                minima
                    .into_par_iter()
                    .zip(&good)
                    .map(|(m, &(id, _))| self.minimise(id, m.coords, stop))
                    .collect()
            });
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let mut found = lock(&self.found);
            for conformer in polished.into_iter().flatten() {
                found.keep(conformer.id, Some(conformer));
            }
            for (id, start) in &starts {
                if start.is_err() {
                    found.keep(*id, None);
                }
            }
            drop(found);
            last = Some(Pace {
                parts: parts.len(),
                took: took + begun.elapsed(),
                submission,
            });
        }
    }

    fn tick(&self, status: &Status) {
        lock(&self.watched).clone_from(status);
    }
}

// ---------------------------------------------------------------------------
// Monte Carlo
// ---------------------------------------------------------------------------

#[derive(Default)]
struct HopsFound {
    /// The first chain of each part, and what its chains found.
    parts: Vec<(usize, BasinHoppingResult)>,
    error: Option<String>,
}

/// How far the parts under way are.
#[derive(Default)]
struct Live {
    /// Hops of the processor's finished parts, and of its parts under way.
    cpu: usize,
    cpu_now: BTreeMap<usize, usize>,
    /// The same of the card.
    gpu: usize,
    gpu_now: usize,
    best: f64,
}

impl Live {
    fn cpu_hops(&self) -> usize {
        self.cpu + self.cpu_now.values().sum::<usize>()
    }

    fn hops(&self) -> usize {
        self.cpu_hops() + self.gpu + self.gpu_now
    }
}

struct Hops {
    /// The force field of the processor's parts, flat once `halt` is raised, so that they end
    /// soon (see [`super::hopping`]).
    guarded: SharedBuilder,
    halt: Arc<AtomicBool>,
    /// Chains of a part.
    block: usize,
    mol: Arc<Molecule>,
    builder: SharedBuilder,
    field: Box<dyn Field>,
    options: BasinHoppingOptions,
    found: Mutex<HopsFound>,
    live: Mutex<Live>,
    watched: Watched,
    worth: Duration,
}

impl Hops {
    /// The options for the chains of `parts`: they are numbered from 0, so the seed is the
    /// first part's own.
    fn options(&self, parts: &std::ops::Range<usize>) -> BasinHoppingOptions {
        let first = parts.start * self.block;
        let last = (parts.end * self.block).min(self.options.num_chains);
        let most = self.options.max_minima;
        BasinHoppingOptions {
            num_chains: last - first,
            seed: part_seed(self.options.seed, parts.start),
            // Minimising each part's minima to the end takes time: what the list could need.
            max_minima: (3 * most / (2 * self.parts()))
                .clamp(KEPT_PER_PART, most.max(KEPT_PER_PART)),
            ..self.options.clone()
        }
    }

    /// Watch `job` to its end, telling `see` its hops and lowest energy.
    fn follow(
        job: JobHandle<BasinHoppingResult, BasinHoppingSnapshot>,
        stop: &AtomicBool,
        mut see: impl FnMut(&BasinHoppingSnapshot),
    ) -> molecule_optimizer_rs::Result<BasinHoppingResult> {
        while !job.is_finished() {
            if stop.load(Ordering::Relaxed) {
                job.cancel();
            }
            see(&job.snapshot().data);
            std::thread::sleep(Duration::from_millis(2));
        }
        job.wait_blocking()
    }

    fn keep(&self, part: usize, result: BasinHoppingResult) {
        let first = part * self.block;
        lock(&self.found).parts.push((first, result));
    }
}

/// The seed of part `part`: the search's own for the first, and far from any other's.
fn part_seed(seed: u64, part: usize) -> u64 {
    // The library folds the seed to 32 bits: spread the part's number over those.
    seed ^ u64::from((part as u32).wrapping_mul(0x9E37_79B9))
}

impl Work for Hops {
    fn parts(&self) -> usize {
        self.options.num_chains.div_ceil(self.block)
    }

    fn worth(&self) -> Duration {
        self.worth
    }

    fn on_cpu(&self, part: usize, stop: &AtomicBool) -> bool {
        let options = self.options(&(part..part + 1));
        let job = Engine::global().basin_hopping(self.mol.clone(), self.guarded.clone(), options);
        let result = Self::follow(job, stop, |now| {
            let mut live = lock(&self.live);
            live.cpu_now.insert(part, now.hops);
            live.best = live.best.min(now.best_energy);
            if stop.load(Ordering::Relaxed) {
                self.halt.store(true, Ordering::Relaxed);
            }
        });
        let mut live = lock(&self.live);
        live.cpu_now.remove(&part);
        match result {
            Ok(mut result) => {
                live.cpu += result.hops;
                drop(live);
                if result.cancelled {
                    let minima = std::mem::take(&mut result.minima);
                    result.minima = relaxed(&self.mol, &*self.builder, minima);
                }
                self.keep(part, result);
                true
            }
            Err(MoError::Cancelled) => false,
            Err(e) => {
                lock(&self.found).error = Some(e.to_string());
                false
            }
        }
    }

    fn cpu_done(&self) -> Option<f64> {
        let per_part = self.block * self.options.num_hops.max(1);
        Some(lock(&self.live).cpu_hops() as f64 / per_part as f64)
    }

    fn on_gpu(&self, lane: &mut Lane<'_>) {
        let Some((fast, _)) = tables(&self.builder, &self.mol, &*self.field) else {
            return lane.off(Off::Unsupported);
        };
        let fast = Arc::new(fast);
        let Some(mut session) = session(lane) else {
            return;
        };
        let atoms = self.mol.num_atoms();
        // From LARGE atoms on, the library sees to the submissions itself.
        let first = if atoms < LARGE {
            first_load(&session.card, atoms) / self.block
        } else {
            usize::from(!session.card.integrated || atoms <= INTEGRATED_ATOMS)
        };
        // Tests want it however slow.
        let first = first.max(usize::from(self.worth.is_zero()));
        if first == 0 {
            return lane.off(Off::Slower);
        }
        let limits = Limits {
            first,
            least: 1,
            submission: session.card.longest_submission(),
        };
        let name = session.card.name.clone();
        lane.opened(&name, limits);
        let mut last = None;
        while let Some(parts) = lane.take(self, last) {
            let options = self.options(&parts);
            let stop = lane.stop();
            let run = session.run(|card| {
                let job = engine().basin_hopping_gpu(
                    self.mol.clone(),
                    fast.clone(),
                    options,
                    card.minimizer.clone(),
                );
                // Each submission reports the hops made: the time between two reports. The
                // first has the programs compiled.
                let (mut reports, mut begun, mut latest) = (0, None, Instant::now());
                let mut hops = 0;
                let result = Self::follow(job, stop, |now| {
                    if now.hops != hops {
                        hops = now.hops;
                        reports += 1;
                        latest = Instant::now();
                        begun.get_or_insert(latest);
                        let mut live = lock(&self.live);
                        live.gpu_now = hops;
                        live.best = live.best.min(now.best_energy);
                    }
                })
                .ok()?;
                let begun = begun.unwrap_or(latest);
                Some((result, begun, latest, reports))
            });
            let mut live = lock(&self.live);
            live.gpu_now = 0;
            let Ok((result, begun, latest, reports)) = run else {
                return lane.off(Off::Failed);
            };
            live.gpu += result.hops;
            drop(live);
            let submission = if atoms < LARGE {
                (latest - begun) / (reports.max(2) - 1)
            } else {
                Duration::ZERO
            };
            self.keep(parts.start, result);
            last = Some(Pace {
                parts: parts.len(),
                took: begun.elapsed(),
                submission,
            });
        }
    }

    fn tick(&self, status: &Status) {
        lock(&self.watched).clone_from(status);
    }
}

/// What the parts found as one search's result: every minimum once, the lowest first.
fn merged(
    mol: &Molecule,
    options: &BasinHoppingOptions,
    mut parts: Vec<(usize, BasinHoppingResult)>,
    cancelled: bool,
) -> BasinHoppingResult {
    parts.sort_by_key(|p| p.0);
    let mut all = BasinHoppingResult {
        cancelled,
        ..Default::default()
    };
    let mut minima: Vec<BasinMinimum> = Vec::new();
    for (first, part) in parts {
        all.hops += part.hops;
        all.accepted += part.accepted;
        all.rejected_structure += part.rejected_structure;
        all.rejected_failed += part.rejected_failed;
        all.chain_best.extend(part.chain_best);
        all.warnings = part.warnings;
        minima.extend(part.minima.into_iter().map(|m| BasinMinimum {
            chain: first + m.chain,
            ..m
        }));
    }
    minima.sort_by(|a, b| a.energy.total_cmp(&b.energy).then(a.chain.cmp(&b.chain)));
    let lowest = minima.first().map_or(0.0, |m| m.energy);
    let same = Same::new(mol, options.rmsd_threshold);
    let mut kept: Vec<(BasinMinimum, Vec<f64>)> = Vec::new();
    for m in minima {
        if m.energy - lowest > options.energy_window || kept.len() >= options.max_minima {
            break;
        }
        let shape = same.shape(&m.coords);
        let known = kept
            .iter()
            .rev()
            .take_while(|k| m.energy - k.0.energy < options.energy_tolerance)
            .any(|k| same.are(&(&k.0.coords, &k.1), &(&m.coords, &shape)));
        if !known {
            kept.push((m, shape));
        }
    }
    all.minima = kept.into_iter().map(|k| k.0).collect();
    all
}

/// When two minima are one, as the library's basin hopping has it: one molecule by the RMSD of
/// its heavy atoms, several by their sorted interatomic distances, which are the same whichever
/// of equal molecules is where.
struct Same<'a> {
    mol: &'a Molecule,
    heavy: Vec<usize>,
    several: bool,
    threshold: f64,
}

impl<'a> Same<'a> {
    fn new(mol: &'a Molecule, threshold: f64) -> Self {
        Same {
            mol,
            heavy: mol.heavy_atoms(),
            several: mol.fragments().len() > 1,
            threshold,
        }
    }

    fn shape(&self, x: &[Vec3]) -> Vec<f64> {
        if !self.several {
            return Vec::new();
        }
        let z = |i: usize| self.mol.atom(i).atomic_num;
        let mut distances: Vec<_> = (0..x.len())
            .flat_map(|i| (0..i).map(move |j| (i, j)))
            .map(|(i, j)| {
                let pair = (z(i).max(z(j)), z(i).min(z(j)));
                (pair, geom::distance(x[i], x[j]))
            })
            .collect();
        distances.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        distances.into_iter().map(|d| d.1).collect()
    }

    fn are(&self, a: &(&Vec<Vec3>, &Vec<f64>), b: &(&Vec<Vec3>, &Vec<f64>)) -> bool {
        let apart = if self.several {
            let squares = a.1.iter().zip(b.1).map(|(x, y)| (x - y).powi(2));
            (squares.sum::<f64>() / a.1.len().max(1) as f64).sqrt()
        } else {
            let of = |x: &[Vec3]| -> Vec<Vec3> { self.heavy.iter().map(|&i| x[i]).collect() };
            kabsch_rmsd(&of(a.0), &of(b.0))
        };
        apart < self.threshold
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Method, Run, Settings};
    use super::*;
    use crate::three_d::{Constraint, Model3d, Solvation};

    const PENTADECANE: &str = "CCCCCCCCCCCCCCC";
    const PEPTIDE: &str = "CC(C)CC(NC(=O)C(C)NC(=O)C(CO)NC(=O)CN)C(=O)NC(C)C(=O)NCC(=O)O";

    fn model(smiles: &str, force_field: ForceField) -> Model3d {
        three_d::generate(
            &crate::mechanism::testkit::molecule(smiles),
            &chembuider_rs::Config::default(),
            force_field,
            Solvation::default(),
        )
        .expect(smiles)
    }

    fn on(devices: Devices, model: &Model3d, settings: Settings) -> Run {
        let mut run = Run::start_on(devices, model, settings, &[], &[]).expect("search starts");
        run.wait();
        assert!(run.error().is_none(), "{:?}", run.error());
        run
    }

    fn search(model: &Model3d, force_field: ForceField, worth: Duration) -> Search {
        let mol = three_d::read_molfile(&model.molfile).unwrap();
        let atoms = mol.num_atoms();
        let solvation = Solvation::default();
        Search {
            builder: three_d::restrained_builder(force_field, solvation, &[], &[], atoms),
            mol: Arc::new(mol),
            force_field,
            kind: "test",
            watched: Watched::default(),
            stop: Arc::default(),
            worth,
        }
    }

    #[test]
    fn only_what_the_card_computes_is_shared() {
        let (auto, ff) = (Devices::Automatic, ForceField::Mmff94);
        let (starts, chains) = (Parts::Starts(1000), Parts::Chains(1000));
        assert_eq!(suits(auto, ff, true, starts, 1001), Ok("mmff"));
        assert_eq!(
            suits(auto, ForceField::Gaff2, true, chains, 1001),
            Ok("gaff hops")
        );
        assert_eq!(suits(Devices::CpuOnly, ff, true, starts, 1001), Err(None));
        // The usual searches are over at once: nothing is said about them.
        assert_eq!(suits(auto, ff, true, Parts::Starts(50), 1001), Err(None));
        assert_eq!(suits(auto, ff, false, Parts::Starts(50), 1001), Err(None));
        assert_eq!(suits(auto, ff, true, Parts::Chains(24), 100), Err(None));
        // Restraints or dihedral interactions, and the force fields it has no code for.
        let cannot = Err(Some(Off::Unsupported));
        assert_eq!(suits(auto, ff, false, starts, 1001), cannot);
        for ff in [ForceField::Am1, ForceField::Mace] {
            assert_eq!(suits(auto, ff, true, Parts::Starts(50), 1001), cannot);
        }
        compute::note_slower("uff", 1001);
        let slower = Err(Some(Off::Slower));
        assert_eq!(suits(auto, ForceField::Uff, true, starts, 1001), slower);
        assert_eq!(
            suits(auto, ForceField::Uff, true, chains, 1001),
            Ok("uff hops")
        );
    }

    /// A restraint is not dropped on the way: the search says so and holds it.
    #[test]
    fn a_restrained_search_stays_with_the_processor() {
        let model = model("CCCC", ForceField::Mmff94);
        let settings = Settings {
            starts: 200,
            ..Settings::default()
        };
        let held = [Constraint::Torsion([0, 1, 2, 3], 65.0)];
        let mut run = Run::start_on(Devices::Automatic, &model, settings, &held, &[]).unwrap();
        run.wait();
        assert_eq!(run.devices().off, Some(Off::Unsupported));
        for found in &run.conformers {
            let c = &found.coords;
            let turn = geom::dihedral(c[0], c[1], c[2], c[3]);
            assert!((turn - 65.0).abs() < 1.0, "{turn}");
        }
    }

    /// The tables say no to terms the card would leave out.
    #[test]
    fn a_force_field_with_more_terms_has_no_tables() {
        let model = model("CCCC", ForceField::Mmff94);
        let mol = three_d::read_molfile(&model.molfile).unwrap();
        let ff = ForceField::Mmff94;
        let plain = three_d::restrained_builder(ff, Solvation::default(), &[], &[], 14);
        let held = [Constraint::Torsion([0, 1, 2, 3], 65.0)];
        let restrained = three_d::restrained_builder(ff, Solvation::default(), &held, &[], 14);
        let own = plain.build_dyn(&mol, &[]).unwrap();
        let penalised = restrained.build_dyn(&mol, &[]).unwrap();
        assert!(tables(&plain, &mol, &*own).is_some());
        assert!(tables(&plain, &mol, &*penalised).is_none());
    }

    /// Never worth a card.
    const NEVER: Duration = Duration::from_secs(3600);

    /// Shared out without a card taking part, the starts end as in the library's own search.
    #[test]
    fn the_processor_alone_finds_the_same_either_way() {
        let ff = ForceField::Mmff94;
        let model = model("CCCCO", ff);
        for method in [Method::Etkdg, Method::RandomTorsion] {
            let settings = Settings {
                method,
                starts: FEWEST,
                ..Settings::default()
            };
            let search = search(&model, ff, NEVER);
            let (mol, builder) = (search.mol.clone(), search.builder.clone());
            let job = search.starts(settings.options());
            let shared = job.wait_blocking().unwrap();
            let library = Engine::global().conformer_search(mol, builder, settings.options());
            let library = library.wait_blocking().unwrap();
            assert_eq!(shared.conformers, library.conformers);
            assert_eq!(shared.all, library.all);
        }
    }

    #[test]
    fn many_chains_in_parts_find_the_lowest_and_repeat() {
        let ff = ForceField::Mmff94;
        let model = model("CCCCO", ff);
        let settings = Settings {
            method: Method::MonteCarlo,
            chains: 2 * BLOCK + 10,
            hops: 5,
            ..Settings::default()
        };
        let shared = || {
            let search = search(&model, ff, NEVER);
            let options = super::super::hopping::options(&settings, &search.mol);
            search.hops(options).wait_blocking().unwrap()
        };
        let (first, again) = (shared(), shared());
        assert_eq!(first.minima, again.minima);
        assert_eq!(first.hops, settings.chains * settings.hops);
        // No minimum is there twice, and none is missed.
        let alone = on(Devices::CpuOnly, &model, settings);
        let gap = first.minima[0].energy - alone.lowest().unwrap();
        assert!(gap.abs() < 1.0e-3, "{gap}");
        assert_eq!(first.minima.len(), alone.conformers.len());
        assert_ne!(part_seed(1, 0), part_seed(1, 1));
        assert_eq!(part_seed(42, 0), 42);
    }

    /// Two molecules of a kind: the pair with its molecules exchanged is the same minimum.
    #[test]
    fn exchanged_molecules_are_one_minimum() {
        let text = |a: f64, b: f64| {
            format!(
                "\n  x\n\n  2  0  0  0  0  0  0  0  0  0999 V2000\n\
                 {a:10.4}    0.0000    0.0000 Ar  0  0  0  0  0  0  0  0  0  0  0  0\n\
                 {b:10.4}    0.0000    0.0000 Ar  0  0  0  0  0  0  0  0  0  0  0  0\n\
                 M  END\n"
            )
        };
        let mol = three_d::read_molfile(&text(0.0, 3.8)).unwrap();
        let minimum = |a: f64, b: f64, energy, chain| BasinMinimum {
            coords: vec![[a, 0.0, 0.0], [b, 0.0, 0.0]],
            energy,
            chain,
            status: MinimizeStatus::Converged,
        };
        let part = |minima| BasinHoppingResult {
            minima,
            hops: 5,
            ..Default::default()
        };
        let options = BasinHoppingOptions {
            energy_tolerance: 0.5,
            energy_window: 10.0,
            rmsd_threshold: 0.5,
            max_minima: 200,
            ..Default::default()
        };
        let parts = vec![
            (64, part(vec![minimum(3.8, 0.0, -1.0, 2)])),
            (
                0,
                part(vec![minimum(0.0, 3.8, -1.0, 1), minimum(0.0, 9.0, -0.9, 0)]),
            ),
        ];
        let all = merged(&mol, &options, parts, false);
        assert_eq!(all.hops, 10);
        let chains: Vec<usize> = all.minima.iter().map(|m| m.chain).collect();
        assert_eq!(chains, [1, 0]);
    }

    /// The card's minima are the app's own: minimised further and evaluated on the processor,
    /// and nearly all those the processor finds from the same starts.
    #[test]
    #[ignore = "needs a graphics card"]
    fn the_card_agrees_with_the_processor() {
        for ff in [ForceField::Mmff94, ForceField::Uff, ForceField::Gaff2] {
            let model = model("CC(C)CC1=CC=C(C=C1)C(C)C(=O)O", ff);
            let settings = Settings {
                method: Method::RandomTorsion,
                starts: 4000,
                force_field: ff,
                ..Settings::default()
            };
            let alone = on(Devices::CpuOnly, &model, settings);
            let search = search(&model, ff, Duration::ZERO);
            let watched = search.watched.clone();
            let found = search.starts(settings.options()).wait_blocking().unwrap();
            let status = lock(&watched).clone();
            println!("{ff}: {}", status.text());
            assert!(status.gpu.is_some() && status.share > 0.0, "{status:?}");
            assert_eq!(found.all.len(), settings.starts);
            let gap = found.conformers[0].energy - alone.lowest().unwrap();
            assert!(gap.abs() < 0.01, "{ff}: {gap}");

            let hops = Settings {
                method: Method::MonteCarlo,
                chains: 640,
                hops: 10,
                ..settings
            };
            let search = self::search(&model, ff, Duration::ZERO);
            let watched = search.watched.clone();
            let options = super::super::hopping::options(&hops, &search.mol);
            let found = search.hops(options).wait_blocking().unwrap();
            let status = lock(&watched).clone();
            println!("{ff}: {}", status.text());
            // The processor may be done with the chains first.
            assert!(status.gpu.is_some() && status.off != Some(Off::Failed));
            let gap = found.minima[0].energy - alone.lowest().unwrap();
            assert!(gap < 0.01, "{ff}: {gap}");
        }
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn cancelling_answers_while_the_card_computes() {
        let model = model("CC(C)CC1=CC=C(C=C1)C(C)C(=O)O", ForceField::Mmff94);
        for hops in [false, true] {
            let search = search(&model, ForceField::Mmff94, Duration::ZERO);
            let watched = search.watched.clone();
            let settings = Settings {
                method: if hops {
                    Method::MonteCarlo
                } else {
                    Method::Etkdg
                },
                starts: 100_000,
                chains: 6400,
                ..Settings::default()
            };
            let busy = || while_no_card(&watched);
            let begun = if hops {
                let options = super::super::hopping::options(&settings, &search.mol);
                let job = search.hops(options);
                busy();
                let begun = Instant::now();
                job.cancel();
                assert!(job.wait_blocking().unwrap().cancelled);
                begun
            } else {
                let job = search.starts(settings.options());
                busy();
                let begun = Instant::now();
                job.cancel();
                let found = job.wait_blocking().unwrap();
                assert!(found.cancelled && !found.conformers.is_empty());
                begun
            };
            println!("cancelled after {:?}", begun.elapsed());
            assert!(begun.elapsed() < Duration::from_secs(1));
        }
    }

    fn while_no_card(watched: &Watched) {
        let begun = Instant::now();
        while lock(watched).gpu.is_none() {
            assert!(begun.elapsed() < Duration::from_secs(20), "no card");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    /// `count` benzenes on a grid, 6 Å apart.
    fn benzenes(count: usize) -> Model3d {
        let one = model("C1=CC=CC=C1", ForceField::Mmff94);
        let single = three_d::read_molfile(&one.molfile).unwrap();
        let mut mol = single.clone();
        let n = single.num_atoms();
        for k in 1..count {
            let at = [k % 3, k / 3 % 3, k / 9].map(|x| 6.0 * x as f64);
            for (atom, p) in single.atoms().iter().zip(&single.coords) {
                mol.add_atom(atom.clone(), [p[0] + at[0], p[1] + at[1], p[2] + at[2]]);
            }
            for bond in single.bonds() {
                mol.add_bond(bond.begin + k * n, bond.end + k * n, bond.order);
            }
        }
        let (ff, solvation) = (ForceField::Mmff94, Solvation::default());
        let grid = three_d::assemble(&mol, &mol.coords, ff, solvation, 0.0);
        three_d::optimize_with(&grid, ff, solvation, &[], &[]).unwrap()
    }

    /// From 300 atoms on the library has the card work in another way.
    #[test]
    #[ignore = "needs a graphics card"]
    fn the_card_packs_a_large_cluster() {
        let model = benzenes(26);
        let search = search(&model, ForceField::Mmff94, Duration::ZERO);
        let watched = search.watched.clone();
        let settings = Settings {
            method: Method::MonteCarlo,
            chains: 32,
            hops: 1,
            ..Settings::default()
        };
        let (mol, builder) = (search.mol.clone(), search.builder.clone());
        let options = super::super::hopping::options(&settings, &search.mol);
        let begun = Instant::now();
        let found = search.hops(options).wait_blocking().unwrap();
        let status = lock(&watched).clone();
        println!("{:?}, {}", begun.elapsed(), status.text());
        let alone = on(Devices::CpuOnly, &model, settings);
        println!("the processor alone {:?}", alone.progress().elapsed);
        let options = super::super::hopping::options(&settings, &mol);
        let fast = Arc::new(FastBuilder::new(builder.clone(), FastOptions::exact()));
        let mut session = Session::open().unwrap().ok().unwrap();
        let begun = Instant::now();
        session
            .run(|card| {
                let card = card.minimizer.clone();
                let job = engine().basin_hopping_gpu(mol.clone(), fast, options, card);
                job.wait_blocking().ok()
            })
            .unwrap();
        println!("the card alone {:?}", begun.elapsed());
        assert!(status.gpu.is_some() && status.off != Some(Off::Failed));
        let field = builder.build_dyn(&mol, &[]).unwrap();
        for m in &found.minima {
            let energy = field.energy(&flat(&m.coords));
            assert!((energy - m.energy).abs() < 1.0e-3, "{energy} {}", m.energy);
        }
        let start = field.energy(&flat(&mol.coords));
        println!("{start} -> {}", found.minima[0].energy);
        assert!(found.minima[0].energy < start + 0.01);
    }

    /// How long the window's device needs for a frame (a cleared picture of the screen's size)
    /// while nothing runs, while the processor searches, and while the card minimises as many
    /// structures at once as a search gives it first.
    #[test]
    #[ignore = "a measurement"]
    fn measure_a_frame() {
        use eframe::wgpu;
        let state = crate::ui::viewport3d::tests::headless_render_state().expect("a device");
        let size = wgpu::Extent3d {
            width: 1920,
            height: 1080,
            depth_or_array_layers: 1,
        };
        let picture = state.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = picture.create_view(&Default::default());
        let frames = |what: &str| {
            let mut times: Vec<Duration> = (0..60)
                .map(|_| {
                    let begun = Instant::now();
                    let mut encoder = state.device.create_command_encoder(&Default::default());
                    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    });
                    state.queue.submit([encoder.finish()]);
                    state
                        .device
                        .poll(wgpu::PollType::wait_indefinitely())
                        .unwrap();
                    let took = begun.elapsed();
                    std::thread::sleep(Duration::from_millis(10));
                    took
                })
                .collect();
            times.sort();
            println!(
                "{what}: median {:?}, 95 % {:?}, longest {:?}",
                times[30], times[57], times[59]
            );
        };
        frames("idle");
        let model = model("CC(C)CC1=CC=C(C=C1)C(C)C(=O)O", ForceField::Mmff94);
        let settings = Settings {
            starts: 1_000_000,
            ..Settings::default()
        };
        let mut run = Run::start_on(Devices::CpuOnly, &model, settings, &[], &[]).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        frames("the processor searches");
        run.cancel();
        run.wait();
        let ff = ForceField::Mmff94;
        let search = search(&model, ff, Duration::ZERO);
        let field = search.builder.build_dyn(&search.mol, &[]).unwrap();
        let (_, tables) = tables(&search.builder, &search.mol, &*field).unwrap();
        let generator = Settings {
            method: Method::RandomTorsion,
            ..Settings::default()
        }
        .options()
        .generator;
        let mut session = Session::open().unwrap().ok().unwrap();
        let load = first_load(&session.card, search.mol.num_atoms());
        let starts: Vec<Vec<f64>> = (0..load)
            .map(|k| {
                flat(
                    &generator
                        .generate(&search.mol, k, &mut optim::NoObserver)
                        .unwrap(),
                )
            })
            .collect();
        let systems: Vec<_> = starts.iter().map(|s| (&tables, s.as_slice())).collect();
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                frames(&format!("the card minimises {load}"));
                done.store(true, Ordering::Relaxed);
            });
            while !done.load(Ordering::Relaxed) {
                session
                    .run(|card| card.minimizer.minimize(&systems, &Default::default()).ok())
                    .unwrap();
            }
        });
        drop(session);
        // Its chains spread over the card, in submissions of the library's own size.
        for count in [26, 52] {
            let search = self::search(&benzenes(count), ff, Duration::ZERO);
            let watched = search.watched.clone();
            let settings = Settings {
                method: Method::MonteCarlo,
                chains: 64,
                ..Settings::default()
            };
            let options = super::super::hopping::options(&settings, &search.mol);
            let job = search.hops(options);
            while_no_card(&watched);
            std::thread::sleep(Duration::from_secs(1));
            frames(&format!("the card packs {count} benzenes"));
            println!("{}", lock(&watched).text());
            job.cancel();
            let begun = Instant::now();
            let _ = job.wait_blocking();
            println!("cancelled after {:?}", begun.elapsed());
        }
    }

    /// Both ways to search: `cargo test --lib -- --ignored --nocapture measure_the_devices`.
    #[test]
    #[ignore = "a measurement"]
    fn measure_the_devices() {
        for (name, smiles, starts, chains, hops) in [
            ("ibuprofen", "CC(C)CC1=CC=C(C=C1)C(C)C(=O)O", 6000, 640, 10),
            ("pentadecane", PENTADECANE, 3000, 320, 10),
            ("peptide", PEPTIDE, 1200, 128, 10),
            ("26 benzene", "", 0, 32, 2),
        ] {
            let model = if smiles.is_empty() {
                benzenes(26)
            } else {
                model(smiles, ForceField::Mmff94)
            };
            println!("{name}, {} atoms", model.atoms.len());
            for method in [Method::Etkdg, Method::RandomTorsion, Method::MonteCarlo] {
                let settings = Settings {
                    method,
                    starts,
                    chains,
                    hops,
                    ..Settings::default()
                };
                if starts == 0 && method != Method::MonteCarlo {
                    continue;
                }
                for devices in Devices::ALL.into_iter().rev() {
                    let run = on(devices, &model, settings);
                    println!(
                        "  {method:?} {devices:?}: {:.2} s, {:.3} kcal/mol, {} found, {}",
                        run.progress().elapsed.as_secs_f64(),
                        run.lowest().unwrap(),
                        run.conformers.len(),
                        run.devices().text()
                    );
                }
            }
        }
    }
}
