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
//! The parts shared out ([`Work`]) are the starting geometries, or [`BLOCK`]s of chains, from
//! [`LARGE`] atoms on single chains; each has its own random numbers. The card takes another path
//! downhill than the processor, so some starts end in another minimum on it (4 to 8 % for small
//! molecules, more for long chains), and its chains of hops part from the processor's. A part both
//! did (see [`share`]) counts once: what was there first. Of hops the minima of both are listed.
//!
//! Starting geometries are minimised on threads of the search's own. Hops need the library's
//! pool: while other long searches have all of its threads, a Monte Carlo search waits for them
//! (Cancel still ends it, see [`share`]).
//!
//! Monte Carlo of many chains is done in parts also where no card may help, so that the same
//! seed gives the same list whenever none does. So is every one of several molecules or many atoms
//! ([`quick`]): their hops are minimised by [`super::downhill`].

use std::collections::BTreeMap;
use std::ops::{ControlFlow, Range};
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
use molecule_optimizer_rs::tasks::{Engine, EngineConfig, JobHandle};
use molecule_optimizer_rs::{Error as MoError, Molecule};
use rayon::prelude::*;

use super::downhill::{self, Downhill, Ready, alone, to_the_end};
use super::hopping::{GuardedBuilder, is_slow, patient, prepare, relaxed};
use crate::compute::gpu::{self, Session, engine};
use crate::compute::share::{self, Ended, Lane, Limits, Pace, Work};
use crate::compute::speeds::{self, Speed};
use crate::compute::{self, Devices, Off, Status};
use crate::three_d::ForceField;
use crate::three_d::geom::{self, Vec3};

/// Fewer starting geometries than this are the processor's alone: they are done before a card
/// would be ready, and keep it far from busy.
const FEWEST: usize = 128;
/// Chains of one part. The library numbers a call's chains from 0, so each part has a seed of
/// its own.
const BLOCK: usize = 64;
/// From this many atoms the library has the card do so many chains at a time, each spread over
/// it. A chain is then a part of its own.
const LARGE: usize = 300;
const SIDE_BY_SIDE: usize = 8;
/// The most atoms of those a processor's own card is given: with 624 the window's frames took up
/// to 52 ms on a small one (two compute units), and the library's submissions grow with them, by
/// the square at worst. Others are at least a few times as fast.
const INTEGRATED_ATOMS: usize = 650;
const MOST_ATOMS: usize = 1500;
/// Starts the card is given first, and the most at once.
const FIRST_STARTS: usize = 256;
const MOST_STARTS: usize = 4096;
/// The library's: energies (kcal/mol) this close may be the same minimum not yet minimised to
/// the end, and how far (kcal/mol) above the energy window it may be.
const ROUGH_ENERGY: f64 = 0.01;
const ROUGH_WINDOW: f64 = 0.5;
/// Threads that share the last minimisations where these are fewer (see [`Hops::finished`]).
const POLISHERS: usize = 16;
/// How long the last minimisations of a cancelled search are waited for.
const GRACE: Duration = Duration::from_secs(1);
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

/// How a search is done in parts.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Split {
    /// What [`speeds`] calls it ([`name`]). It counts starting geometries, or hops.
    pub kind: String,
    /// Whether the card may have some.
    pub card: bool,
    /// How fast the devices were with the like.
    pub known: Option<Speed>,
    /// Why not, if there is anything to say.
    pub off: Option<Off>,
}

/// Whether to do a search under `force_field` in parts, to be shared between the devices, or else
/// what there is to say about the card. `plain`: without restraints, fixed atoms and dihedral
/// interactions. `several`: of more than one molecule.
pub(super) fn suits(
    devices: Devices,
    force_field: ForceField,
    plain: bool,
    parts: Parts,
    atoms: usize,
    several: bool,
) -> Result<Split, Option<Off>> {
    let automatic = devices == Devices::Automatic;
    let enough = match parts {
        Parts::Starts(n) => n >= FEWEST,
        Parts::Chains(n) => atoms >= LARGE || n >= 2 * BLOCK,
    };
    let Some(kind) = kind(force_field).filter(|_| plain) else {
        // Of a search that is over in a moment there is nothing to say.
        let long = enough || is_slow(force_field);
        return Err((long && automatic).then_some(Off::Unsupported));
    };
    // The hops of these are minimised in another way than the library's own search does.
    let quick = matches!(parts, Parts::Chains(_)) && quick(atoms, several);
    if !enough && !quick {
        return Err(None);
    }
    let kind = name(kind, parts, quick);
    let most = match parts {
        Parts::Starts(_) => LARGE - 1,
        Parts::Chains(_) => MOST_ATOMS,
    };
    let known = speeds::of(&kind, atoms);
    let off = if !automatic || !enough {
        None
    } else if atoms > most {
        Some(Off::TooLarge)
    } else {
        known.is_some_and(|k| k.slower()).then_some(Off::Slower)
    };
    let card = automatic && enough && off.is_none();
    // The library's own search does the same with starts.
    if matches!(parts, Parts::Starts(_)) && !card {
        return Err(off);
    }
    Ok(Split {
        kind,
        card,
        known,
        off,
    })
}

/// Whether hops are minimised by [`Downhill`]. With several molecules that finds minima as low in
/// an eighth of the time (12 molecules of benzene), and what the library's minimiser leaves
/// unfinished besides (from about 300 atoms on). A small single molecule keeps that: in as many
/// hops it finds slightly more.
fn quick(atoms: usize, several: bool) -> bool {
    several || atoms >= LARGE
}

/// What the speeds of searches of `parts` under terms of a `kind` are remembered as. Those with
/// another minimiser, or of another size, tell nothing: a device is the faster the more it has at
/// once, the processor up to its threads, a card up to thousands. (With 26 chains of 312 atoms one
/// did a quarter of what the processor did, with 200 two thirds.)
fn name(kind: &str, parts: Parts, quick: bool) -> String {
    let (what, count) = match parts {
        Parts::Starts(n) => ("starts", n),
        Parts::Chains(n) if quick => ("quick chains", n),
        Parts::Chains(n) => ("chains", n),
    };
    // Up to twice as many are alike, and all that fill any card.
    let least = 1 << count.clamp(1, MOST_STARTS).ilog2();
    format!("{kind}, {least}+ {what}")
}

/// What a search consists of.
#[derive(Debug, Clone, Copy)]
pub(super) enum Parts {
    Starts(usize),
    Chains(usize),
}

fn block(atoms: usize) -> usize {
    if atoms >= LARGE { 1 } else { BLOCK }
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

/// Ready what `force_field` needs for `mol` (GAFF's charges), and set it up.
fn field(
    mol: &Molecule,
    builder: &SharedBuilder,
    force_field: ForceField,
    stop: &AtomicBool,
) -> Result<Box<dyn Field>, MoError> {
    prepare(mol, force_field, stop)?;
    builder.build_dyn(mol, &[])
}

/// A search to share out.
pub(super) struct Search {
    pub mol: Arc<Molecule>,
    pub builder: SharedBuilder,
    pub force_field: ForceField,
    pub split: Split,
    pub watched: Watched,
    /// Stops the setting up.
    pub stop: Arc<AtomicBool>,
    /// See [`Work::worth`].
    pub worth: Duration,
}

impl Search {
    fn field(&self) -> Result<Box<dyn Field>, MoError> {
        engine().install(|| field(&self.mol, &self.builder, self.force_field, &self.stop))
    }

    fn status(&self) -> Status {
        Status {
            off: self.split.off,
            ..Status::default()
        }
    }

    /// Of `ended`, with so many `units` ([`Split::kind`]) in a part.
    fn ended(&self, ended: &Ended, units: usize) {
        // Cancelled, the hops under way end before their time.
        if let Some(speed) = ended.speed.filter(|_| self.split.card && !ended.cancelled) {
            let speed = speed.per(1.0 / units as f64);
            speeds::note(&self.split.kind, self.mol.num_atoms(), speed);
        }
        *lock(&self.watched) = ended.status.clone();
    }

    /// [`Split::known`] in parts of so many `units`.
    fn known(&self, units: usize) -> Option<Speed> {
        self.split.known.map(|speed| speed.per(units as f64))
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
        gpu::spawn(first, total, move |ctx| {
            let field = self.field()?;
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
                self.split.card,
                self.known(1),
                self.status(),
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
            self.ended(&ended, 1);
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
        gpu::spawn(first, total, move |ctx| {
            let work = Arc::new(self.hop_work(options)?);
            let mut shown = Instant::now();
            let mut show = |work: &Hops| {
                if shown.elapsed() >= PUBLISH {
                    shown = Instant::now();
                    let found = lock(&work.found);
                    let (hops, best) = (found.hops().min(total), found.best);
                    drop(found);
                    ctx.update(|s| {
                        s.hops = hops;
                        s.best_energy = s.best_energy.min(best);
                    });
                }
                ctx.is_cancelled()
            };
            let (card, status) = (self.split.card, self.status());
            // Parts the processor has under way at once: enough for all its threads, and of many
            // chains one more, for those the last of the others leave idle.
            let threads = Engine::global().num_threads();
            let lanes = threads.div_ceil(work.block) + usize::from(work.block > 1);
            let units = work.block * work.options.num_hops.max(1);
            let known = self.known(units);
            let ended = share::run(&work, lanes, card, known, status, || show(&work));
            self.ended(&ended, units);
            let mut found = lock(&work.found);
            if let Some(why) = ended.panicked.or_else(|| found.error.take()) {
                return Err(MoError::Job(why));
            }
            let parts = std::mem::take(&mut found.parts);
            drop(found);
            let mut all = work.together(parts);
            all.cancelled = ended.cancelled;
            all.minima = work.finished(std::mem::take(&mut all.minima), || {
                all.cancelled |= ctx.is_cancelled();
                all.cancelled
            })?;
            Ok(all)
        })
    }

    fn hop_work(&self, options: BasinHoppingOptions) -> Result<Hops, MoError> {
        let field: Arc<dyn Field> = self.field()?.into();
        let halt = Arc::new(AtomicBool::new(false));
        let several = self.mol.fragments().len() > 1;
        let tables = quick(self.mol.num_atoms(), several)
            .then(|| tables(&self.builder, &self.mol, &*field))
            .flatten()
            .map(|t| Arc::new(t.1));
        let start = flat(&self.mol.coords);
        let downhill = tables.clone().and_then(|tables| {
            let flat = options.hop_grad_tol;
            Downhill::new(tables, &start, flat, &self.stop, halt.clone())
        });
        let (guarded, tables): (SharedBuilder, _) = match downhill {
            Some(downhill) => (Arc::new(Ready(Arc::new(downhill))), tables),
            None => (
                Arc::new(GuardedBuilder {
                    inner: self.builder.clone(),
                    force_field: self.force_field,
                    fixed: Vec::new(),
                    stop: halt.clone(),
                }),
                None,
            ),
        };
        let options = if tables.is_none() {
            patient(options, self.mol.num_atoms())
        } else {
            options
        };
        Ok(Hops {
            guarded,
            tables,
            halt,
            block: block(self.mol.num_atoms()),
            mol: self.mol.clone(),
            builder: self.builder.clone(),
            field,
            options,
            found: Mutex::new(HopsFound {
                best: f64::INFINITY,
                ..HopsFound::default()
            }),
            watched: self.watched.clone(),
            worth: self.worth,
        })
    }
}

/// How long one submission may take the card. Where a test wants the card at any price, it has
/// more: small molecules stay far below what would be felt.
fn budget(session: &Session, worth: Duration) -> Duration {
    session.card.longest_submission() * if worth.is_zero() { 4 } else { 1 }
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
pub(super) fn until(stop: &AtomicBool) -> impl FnMut(&IterationInfo<'_>) -> ControlFlow<()> {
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

/// Run `work` on the calling thread's own pool of one thread. The library spreads one evaluation
/// of a large molecule over the pool it is in: in one shared by all starts, a thread that waits
/// for the rest of its evaluation takes up another start meanwhile (a third slower with 200
/// atoms), and there may be none free for as long as another search runs.
fn on_one_thread<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    thread_local! {
        static OWN: Option<Engine> = compute::one_thread();
    }
    OWN.with(|own| own.as_ref().unwrap_or(Engine::global()).install(work))
}

impl Work for Starts {
    fn parts(&self) -> usize {
        self.options.num_conformers
    }

    fn worth(&self) -> Duration {
        self.worth
    }

    fn on_cpu(&self, start: usize, stop: &AtomicBool) -> bool {
        on_one_thread(|| {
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
        let coords = flat(&self.mol.coords);
        let budget = budget(&session, self.worth);
        let stop = lane.stop();
        let most = gpu::at_once(&mut session, &tables, &coords, budget, MOST_STARTS, stop);
        let most = match most {
            Ok(most) => most,
            Err(off) => return lane.off(off),
        };
        // The library leaves the last of a call to the processor, one for each thread.
        let least = 2 * engine().num_threads();
        if most < least {
            return lane.too_large();
        }
        let limits = Limits {
            first: FIRST_STARTS.min(most),
            least,
            most,
        };
        let name = session.card.name.clone();
        lane.opened(&name, limits);
        let mut last = None;
        while let Some(parts) = lane.take(self, last) {
            let begun = Instant::now();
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
            lane.computing();
            let systems: Vec<(&FastForceField, &[f64])> =
                good.iter().map(|&(_, at)| (&tables, at)).collect();
            let run = session.run(|card| {
                let options = GpuMinimizeOptions {
                    max_iters: self.options.minimize.max_iters,
                    ..Default::default()
                };
                engine().install(|| card.minimizer.minimize(&systems, &options).ok())
            });
            let Ok(minima) = run else {
                return lane.off(Off::Failed);
            };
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
                took: begun.elapsed(),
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

/// What one part's chains did and found.
#[derive(Debug, Default)]
struct Part {
    hops: usize,
    accepted: usize,
    rejected_structure: usize,
    rejected_failed: usize,
    chain_best: Vec<f64>,
    /// Minimised as far as the hops go, their chains numbered through all parts.
    minima: Vec<BasinMinimum>,
}

/// What is done, and how far the parts under way are.
#[derive(Default)]
struct HopsFound {
    parts: BTreeMap<usize, Part>,
    /// Hops of `parts`, and of those the processor's.
    kept: usize,
    kept_cpu: usize,
    /// All hops of parts the processor has done, also of those the card was done with first.
    cpu_made: usize,
    /// The hops of the parts under way on the processor, and of those on the card together.
    cpu_now: BTreeMap<usize, usize>,
    gpu_now: Option<(Range<usize>, usize)>,
    best: f64,
    error: Option<String>,
}

impl HopsFound {
    /// Keep `parts`, `whole` if their chains ran to their end. Where both devices did a part, the
    /// first counts. Of the second only the minima are kept, and only of a whole one: once every
    /// part is there, no copy stopped halfway gets in. (They are kept because a minimum several
    /// chains found is handed over once, under one of them: a chain of another part may count on
    /// it.)
    fn keep(&mut self, parts: Vec<(usize, Part)>, cpu: bool, whole: bool) {
        use std::collections::btree_map::Entry;
        for (number, part) in parts {
            match self.parts.entry(number) {
                Entry::Vacant(place) => {
                    self.kept += part.hops;
                    self.kept_cpu += if cpu { part.hops } else { 0 };
                    place.insert(part);
                }
                Entry::Occupied(mut first) if whole => first.get_mut().minima.extend(part.minima),
                Entry::Occupied(_) => {}
            }
        }
    }

    fn cpu_hops(&self) -> usize {
        let new = |(part, _): &(&usize, &usize)| !self.parts.contains_key(part);
        let now = self.cpu_now.iter().filter(new);
        self.kept_cpu + now.map(|(_, hops)| hops).sum::<usize>()
    }

    /// Hops so far, those of a part on both devices once.
    fn hops(&self) -> usize {
        let mut now = self.cpu_now.clone();
        if let Some((parts, hops)) = &self.gpu_now {
            for (k, part) in parts.clone().enumerate() {
                let hops = share_of(*hops, k, parts.len());
                let most = now.entry(part).or_default();
                *most = hops.max(*most);
            }
        }
        now.retain(|part, _| !self.parts.contains_key(part));
        self.kept + now.values().sum::<usize>()
    }
}

/// The `k`th of `n` equal shares of `count`, as whole numbers that add up to it.
fn share_of(count: usize, k: usize, n: usize) -> usize {
    count * (k + 1) / n - count * k / n
}

struct Hops {
    /// The force field of the processor's parts, flat once `halt` is raised, so that they end
    /// soon (see [`super::hopping`]).
    guarded: SharedBuilder,
    /// For the quick minimiser, where it knows all terms (see [`super::downhill`]).
    tables: Option<Arc<FastForceField>>,
    halt: Arc<AtomicBool>,
    /// Chains of a part.
    block: usize,
    mol: Arc<Molecule>,
    builder: SharedBuilder,
    field: Arc<dyn Field>,
    options: BasinHoppingOptions,
    found: Mutex<HopsFound>,
    watched: Watched,
    worth: Duration,
}

impl Hops {
    /// The options for the chains of `parts`: they are numbered from 0, so the seed is the
    /// first part's own. They hand over what the library itself would minimise to the end, not
    /// yet minimised: only the lowest of all parts are ([`Hops::finished`]).
    fn options(&self, parts: &Range<usize>) -> BasinHoppingOptions {
        let first = parts.start * self.block;
        let last = (parts.end * self.block).min(self.options.num_chains);
        let mut options = BasinHoppingOptions {
            num_chains: last - first,
            seed: part_seed(self.options.seed, parts.start),
            max_minima: self.options.max_minima.saturating_mul(2),
            energy_window: self.options.energy_window + ROUGH_WINDOW,
            energy_tolerance: self.options.energy_tolerance + ROUGH_ENERGY,
            ..self.options.clone()
        };
        options.minimize.max_iters = 0;
        options
    }

    /// `result` of the chains of `parts` as those parts'. Its counts are of all together: each
    /// part has its share.
    fn split(&self, parts: &Range<usize>, result: BasinHoppingResult) -> Vec<(usize, Part)> {
        let n = parts.len();
        let mut split: Vec<(usize, Part)> = (parts.clone().enumerate())
            .map(|(k, number)| {
                let part = Part {
                    hops: share_of(result.hops, k, n),
                    accepted: share_of(result.accepted, k, n),
                    rejected_structure: share_of(result.rejected_structure, k, n),
                    rejected_failed: share_of(result.rejected_failed, k, n),
                    ..Part::default()
                };
                (number, part)
            })
            .collect();
        for (chain, best) in result.chain_best.into_iter().enumerate() {
            split[chain / self.block].1.chain_best.push(best);
        }
        for m in result.minima {
            split[m.chain / self.block].1.minima.push(BasinMinimum {
                chain: parts.start * self.block + m.chain,
                // As the library has those of its hops: they are minimised further all the same.
                status: MinimizeStatus::Converged,
                ..m
            });
        }
        split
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

    /// The parts as one search's result, the minima still to be sorted out.
    fn together(&self, parts: BTreeMap<usize, Part>) -> BasinHoppingResult {
        let mut all = BasinHoppingResult {
            warnings: self.field.warnings().to_vec(),
            ..Default::default()
        };
        for part in parts.into_values() {
            all.hops += part.hops;
            all.accepted += part.accepted;
            all.rejected_structure += part.rejected_structure;
            all.rejected_failed += part.rejected_failed;
            all.chain_best.extend(part.chain_best);
            all.minima.extend(part.minima);
        }
        all
    }

    /// The `minima` of all parts as the library ends a search: every one once, the lowest
    /// minimised to the end. Those `cancelled` cuts short stay as they were.
    fn finished(
        &self,
        minima: Vec<BasinMinimum>,
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<Vec<BasinMinimum>, MoError> {
        let o = &self.options;
        let rough = unique(
            &self.mol,
            minima,
            o.rmsd_threshold,
            o.energy_tolerance + ROUGH_ENERGY,
            o.energy_window + ROUGH_WINDOW,
            o.max_minima.saturating_mul(2),
        );
        let stop = Arc::new(AtomicBool::new(cancelled()));
        // The last digits must not depend on how many threads this processor has. A few minima are
        // each spread over a pool of the same size on every one, more have one thread each.
        // (Without tables the usual minimiser adds up the same on any number.)
        let quick = self.tables.is_some();
        let many = quick && rough.len() >= POLISHERS;
        let own = (quick && !many).then(|| {
            let config = EngineConfig {
                num_threads: Some(POLISHERS),
                ..EngineConfig::default()
            };
            Engine::new(config)
        });
        let own = own.transpose()?;
        let job = {
            let options = patient(o.clone(), self.mol.num_atoms()).minimize;
            let (field, stop) = (self.field.clone(), stop.clone());
            let tables = self.tables.clone();
            let rough = rough.clone();
            let pool = own.as_ref().unwrap_or(Engine::global());
            pool.spawn((), 0, move |_| {
                let minimise = |m: BasinMinimum| {
                    let mut at = flat(&m.coords);
                    let (field, tables) = (field.clone(), tables.clone());
                    let (options, stop) = (options.clone(), stop.clone());
                    let work = move || {
                        let done = to_the_end(&*field, tables.as_deref(), &mut at, &options, &stop);
                        (at, done)
                    };
                    let (at, done) = if many { alone(work) } else { work() };
                    if done.status == MinimizeStatus::Cancelled {
                        return m;
                    }
                    BasinMinimum {
                        coords: points(&at),
                        energy: done.energy,
                        status: done.status,
                        ..m
                    }
                };
                Ok(rough.into_par_iter().map(minimise).collect::<Vec<_>>())
            })
        };
        let mut asked: Option<Instant> = None;
        while !job.is_finished() {
            if cancelled() {
                stop.store(true, Ordering::Relaxed);
                // Other calculations may have all the threads.
                if asked.get_or_insert_with(Instant::now).elapsed() >= GRACE {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let fine = if job.is_finished() {
            job.wait_blocking()?
        } else {
            rough
        };
        Ok(unique(
            &self.mol,
            fine,
            o.rmsd_threshold,
            o.energy_tolerance,
            o.energy_window,
            o.max_minima,
        ))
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
        let parts = part..part + 1;
        let mut options = self.options(&parts);
        if self.tables.is_some() {
            options.hop_grad_tol = downhill::TOLERANCE;
        }
        let job = Engine::global().basin_hopping(self.mol.clone(), self.guarded.clone(), options);
        let result = Self::follow(job, stop, |now| {
            let mut found = lock(&self.found);
            found.cpu_now.insert(part, now.hops);
            found.best = found.best.min(now.best_energy);
            if stop.load(Ordering::Relaxed) {
                self.halt.store(true, Ordering::Relaxed);
            }
        });
        let result = result.map(|mut result| {
            let whole = !result.cancelled;
            if !whole {
                let minima = std::mem::take(&mut result.minima);
                result.minima = relaxed(&self.mol, &*self.builder, minima);
            }
            (self.split(&parts, result), whole)
        });
        let mut found = lock(&self.found);
        found.cpu_now.remove(&part);
        match result {
            Ok((done, whole)) => {
                found.cpu_made += done.iter().map(|(_, part)| part.hops).sum::<usize>();
                found.keep(done, true, whole);
                true
            }
            Err(MoError::Cancelled) => false,
            Err(e) => {
                found.error = Some(e.to_string());
                false
            }
        }
    }

    fn cpu_made(&self) -> Option<f64> {
        let found = lock(&self.found);
        let hops = found.cpu_made + found.cpu_now.values().sum::<usize>();
        Some(hops as f64 / (self.block * self.options.num_hops.max(1)) as f64)
    }

    fn cpu_done(&self) -> Option<f64> {
        let per_part = self.block * self.options.num_hops.max(1);
        Some(lock(&self.found).cpu_hops() as f64 / per_part as f64)
    }

    fn on_gpu(&self, lane: &mut Lane<'_>) {
        let Some((fast, tables)) = tables(&self.builder, &self.mol, &*self.field) else {
            return lane.off(Off::Unsupported);
        };
        let fast = Arc::new(fast);
        let Some(mut session) = session(lane) else {
            return;
        };
        let atoms = self.mol.num_atoms();
        let most = if atoms < LARGE {
            // All chains at once, 50 evaluations a submission instead of the minimiser's 40.
            let budget = budget(&session, self.worth).mul_f64(0.8);
            let coords = flat(&self.mol.coords);
            let wanted = self.block * self.parts().min(MOST_STARTS / self.block);
            match gpu::at_once(&mut session, &tables, &coords, budget, wanted, lane.stop()) {
                Ok(chains) => chains / self.block,
                Err(off) => return lane.off(off),
            }
        } else if atoms <= INTEGRATED_ATOMS || !session.card.integrated {
            // A few chains at once however many it is given.
            usize::MAX
        } else {
            0
        };
        if most == 0 {
            return lane.too_large();
        }
        let limits = Limits {
            first: if atoms < LARGE { 1 } else { SIDE_BY_SIDE },
            least: 1,
            most,
        };
        let name = session.card.name.clone();
        lane.opened(&name, limits);
        let mut last = None;
        let mut compiled = false;
        while let Some(parts) = lane.take(self, last) {
            let options = self.options(&parts);
            let stop = lane.stop();
            let begun = Instant::now();
            let run = session.run(|card| {
                let job = engine().basin_hopping_gpu(
                    self.mol.clone(),
                    fast.clone(),
                    options,
                    card.minimizer.clone(),
                );
                let mut first = None;
                let result = Self::follow(job, stop, |now| {
                    if now.hops > 0 && first.is_none() {
                        first = Some((Instant::now(), now.hops));
                        lane.computing();
                    }
                    let mut found = lock(&self.found);
                    found.gpu_now = Some((parts.clone(), now.hops));
                    found.best = found.best.min(now.best_energy);
                });
                Some((result.ok()?, first))
            });
            let mut found = lock(&self.found);
            found.gpu_now = None;
            let Ok((result, first)) = run else {
                // The processor's pace is asked for with the lane locked: not both at once.
                drop(found);
                return lane.off(Off::Failed);
            };
            let (whole, hops) = (!result.cancelled, result.hops);
            found.keep(self.split(&parts, result), false, whole);
            drop(found);
            // The first time the programs are compiled before there is a hop.
            let first = first.filter(|_| !std::mem::replace(&mut compiled, true));
            last = Some(Pace {
                parts: parts.len(),
                took: whole_time(begun, first, hops, Instant::now()),
            });
        }
    }

    fn tick(&self, status: &Status) {
        lock(&self.watched).clone_from(status);
    }
}

/// How long `hops` took that began at `begun` and are done `now`, without what went before the
/// `first`: when some were done, and how many. If those were most of them, the rest does not tell.
/// (Chains of one hop are all done at once.)
fn whole_time(
    begun: Instant,
    first: Option<(Instant, usize)>,
    hops: usize,
    now: Instant,
) -> Duration {
    match first {
        Some((at, done)) if 2 * done <= hops => {
            (now - at).mul_f64(hops as f64 / (hops - done).max(1) as f64)
        }
        _ => now - begun,
    }
}

/// `minima` lowest first, those within `window` of the lowest, at most `most`, each once: closer
/// than `tolerance` in energy and `threshold` in shape two are one, as the library has it.
fn unique(
    mol: &Molecule,
    mut minima: Vec<BasinMinimum>,
    threshold: f64,
    tolerance: f64,
    window: f64,
    most: usize,
) -> Vec<BasinMinimum> {
    minima.sort_by(|a, b| a.energy.total_cmp(&b.energy).then(a.chain.cmp(&b.chain)));
    let lowest = minima.first().map_or(0.0, |m| m.energy);
    minima.retain(|m| m.energy - lowest <= window);
    // Chains often hand over the very same structure.
    minima.dedup_by(|b, a| a.energy == b.energy && a.coords == b.coords);
    let same = Same::new(mol, threshold);
    // Only neighbours in energy are compared. (A shape takes a while: of 300 atoms it is 45,000
    // distances, sorted.)
    let close = |k: usize| minima[k].energy - minima[k - 1].energy < tolerance;
    let near: Vec<bool> = (0..minima.len())
        .map(|k| (k > 0 && close(k)) || (k + 1 < minima.len() && close(k + 1)))
        .collect();
    let mut kept: Vec<(BasinMinimum, Vec<f64>)> = Vec::new();
    // Some at a time: `most` may be far fewer than there are.
    for (minima, near) in minima.chunks(256).zip(near.chunks(256)) {
        let shapes: Vec<Vec<f64>> = engine().install(|| {
            let both = minima.par_iter().zip(near);
            both.map(|(m, near)| {
                if *near {
                    same.shape(&m.coords)
                } else {
                    Vec::new()
                }
            })
            .collect()
        });
        for (m, shape) in minima.iter().zip(shapes) {
            if kept.len() >= most {
                break;
            }
            let known = kept
                .iter()
                .rev()
                .take_while(|k| m.energy - k.0.energy < tolerance)
                .any(|k| same.are(&(&k.0.coords, &k.1), &(&m.coords, &shape)));
            if !known {
                kept.push((m.clone(), shape));
            }
        }
    }
    kept.into_iter().map(|k| k.0).collect()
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
    use crate::three_d::{self, Constraint, Model3d, Solvation};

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
            split: Split {
                kind: "test".to_owned(),
                card: true,
                known: None,
                off: None,
            },
            watched: Watched::default(),
            stop: Arc::default(),
            worth,
        }
    }

    #[test]
    fn only_what_the_card_computes_is_shared() {
        let (auto, ff) = (Devices::Automatic, ForceField::Mmff94);
        let (starts, chains) = (Parts::Starts(1000), Parts::Chains(1000));
        let one = |devices, ff, plain, parts, atoms| suits(devices, ff, plain, parts, atoms, false);
        let split = |kind: &str, card, known, off| {
            Ok(Split {
                kind: kind.to_owned(),
                card,
                known,
                off,
            })
        };
        let shared = |kind| split(kind, true, None, None);
        assert_eq!(
            one(auto, ff, true, starts, 201),
            shared("mmff, 512+ starts")
        );
        let gaff = ForceField::Gaff2;
        assert_eq!(
            one(auto, gaff, true, chains, 201),
            shared("gaff, 512+ chains")
        );
        // The usual searches are over at once: nothing is said about them.
        assert_eq!(one(auto, ff, true, Parts::Starts(50), 201), Err(None));
        assert_eq!(one(auto, ff, false, Parts::Starts(50), 201), Err(None));
        assert_eq!(one(auto, ff, true, Parts::Chains(24), 100), Err(None));
        // Restraints or dihedral interactions, and the force fields it has no code for.
        let cannot = Err(Some(Off::Unsupported));
        assert_eq!(one(auto, ff, false, starts, 201), cannot);
        for ff in [ForceField::Am1, ForceField::Mace] {
            assert_eq!(one(auto, ff, true, Parts::Starts(50), 201), cannot);
            assert_eq!(one(Devices::CpuOnly, ff, true, starts, 201), Err(None));
        }
        // Not wanted, or known not to help: chains are done in the same parts all the same.
        let (uff, only) = (ForceField::Uff, Devices::CpuOnly);
        let alone = |kind, off| split(kind, false, None, off);
        let (small, large) = ("uff, 512+ chains", "uff, 512+ quick chains");
        assert_eq!(one(only, uff, true, starts, 201), Err(None));
        assert_eq!(one(only, uff, true, chains, 201), alone(small, None));
        let speed = |gpu| Speed {
            cpu: 100.0,
            gpu: Some(gpu),
        };
        speeds::note("uff, 512+ starts", 201, speed(1.0));
        assert_eq!(one(auto, uff, true, starts, 201), Err(Some(Off::Slower)));
        // (More starts may fill a card better.)
        let more = one(auto, uff, true, Parts::Starts(4000), 201);
        assert_eq!(more, shared("uff, 2048+ starts"));
        assert_eq!(one(auto, uff, true, chains, 201), shared(small));
        speeds::note(large, 900, speed(1.0));
        let slower = split(large, false, Some(speed(1.0)), Some(Off::Slower));
        assert_eq!(one(auto, uff, true, chains, 900), slower);
        speeds::note(large, 900, speed(500.0));
        let faster = split(large, true, Some(speed(500.0)), None);
        assert_eq!(one(auto, uff, true, chains, 900), faster);
        // One submission of the library's would be too long.
        let too_large = Some(Off::TooLarge);
        assert!(one(auto, uff, true, starts, LARGE - 1).is_ok());
        assert_eq!(one(auto, uff, true, starts, LARGE), Err(too_large));
        assert_eq!(
            one(auto, uff, true, chains, MOST_ATOMS + 1),
            alone(large, too_large)
        );
        // A few chains of a large model can be shared as well; of a small one with several
        // molecules only the processor's way is another.
        let few = Parts::Chains(8);
        assert_eq!(
            one(auto, ff, true, few, LARGE),
            shared("mmff, 8+ quick chains")
        );
        let own = split("mmff, 8+ quick chains", false, None, None);
        assert_eq!(suits(auto, ff, true, few, 100, true), own);
        assert_eq!(suits(auto, ff, false, few, 100, true), Err(None));
        // One molecule and several of as many atoms are minimised in different ways: what a card
        // is worth beside the one says nothing about the other.
        let gaff = ForceField::Gaff;
        speeds::note("gaff, 512+ quick chains", 144, speed(1.0));
        let several = suits(auto, gaff, true, chains, 144, true).unwrap();
        assert_eq!(several.off, Some(Off::Slower));
        assert_eq!(
            one(auto, gaff, true, chains, 146),
            shared("gaff, 512+ chains")
        );
        assert_eq!(
            name("a", Parts::Chains(24), true),
            name("a", Parts::Chains(31), true)
        );
        assert_ne!(
            name("a", Parts::Chains(2), true),
            name("a", Parts::Chains(24), true)
        );
        let filled = name("a", Parts::Starts(MOST_STARTS), false);
        assert_eq!(filled, name("a", Parts::Starts(100_000), false));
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

    /// Nonane has hundreds of conformers: parts must not hand over less than the library, which
    /// ends one search of all chains, would list. The same seed gives the same list, and with a
    /// card that may but does not take part that of the processor alone.
    #[test]
    fn chains_in_parts_list_as_much_as_in_one_search() {
        let ff = ForceField::Mmff94;
        let model = model("CCCCCCCCC", ff);
        let settings = Settings {
            method: Method::MonteCarlo,
            chains: 3 * BLOCK,
            hops: 8,
            ..Settings::default()
        };
        let search = search(&model, ff, NEVER);
        let options = super::super::hopping::options(&settings, &search.mol);
        let first = search.hops(options).wait_blocking().unwrap();
        assert_eq!(first.hops, settings.chains * settings.hops);
        assert_eq!(first.chain_best.len(), settings.chains);
        let search = self::search(&model, ff, NEVER);
        let options = super::super::hopping::options(&settings, &search.mol);
        // (On threads of its own: other tests wait for the library's.)
        let own = Engine::new(EngineConfig {
            num_threads: Some(2),
            ..EngineConfig::default()
        });
        let own = own.unwrap();
        let whole = own.basin_hopping(search.mol, search.builder, options);
        let whole = whole.wait_blocking().unwrap();
        assert_eq!(whole.minima.len(), super::super::hopping::MAX_LISTED);
        assert_eq!(first.minima.len(), whole.minima.len());
        // As good all the way down the list, not only at its head.
        let last = |r: &BasinHoppingResult| r.minima.last().unwrap().energy - r.minima[0].energy;
        let (parts, whole) = (last(&first), last(&whole));
        assert!((parts - whole).abs() < 0.5, "{parts} {whole}");
        let done = |m: &BasinMinimum| m.status == MinimizeStatus::Converged;
        assert!(first.minima.iter().all(done));
        // Choosing CPU only is the same search.
        let run = on(Devices::CpuOnly, &model, settings);
        let energies: Vec<f64> = run.conformers.iter().map(|c| c.energy).collect();
        let shared: Vec<f64> = first.minima.iter().map(|m| m.energy).collect();
        assert_eq!(energies, shared);
        assert_ne!(part_seed(1, 0), part_seed(1, 1));
        assert_eq!(part_seed(42, 0), 42);
    }

    fn work(smiles: &str, chains: usize, hops: usize) -> Hops {
        let ff = ForceField::Mmff94;
        let settings = Settings {
            method: Method::MonteCarlo,
            chains,
            hops,
            ..Settings::default()
        };
        let search = search(&model(smiles, ff), ff, NEVER);
        let options = super::super::hopping::options(&settings, &search.mol);
        search.hop_work(options).unwrap()
    }

    /// Both devices did parts 1 and 2: their hops are not counted twice. What either found is
    /// listed, except by a copy cut short.
    #[test]
    fn a_part_done_on_both_devices_counts_once() {
        let work = work("CCCC", 4 * BLOCK, 10);
        let minimum = |chain, energy| BasinMinimum {
            coords: work.mol.coords.clone(),
            energy,
            chain,
            status: MinimizeStatus::Converged,
        };
        let result = |chains: usize, hops, minima| BasinHoppingResult {
            minima,
            hops,
            chain_best: vec![0.0; chains],
            ..Default::default()
        };
        let mut found = lock(&work.found);
        found.cpu_now.insert(1, 200);
        found.gpu_now = Some((1..4, 900));
        assert_eq!(found.hops(), 900);
        found.cpu_now.insert(1, 400);
        assert_eq!((found.hops(), found.cpu_hops()), (1000, 400));
        found.keep(
            work.split(&(1..2), result(BLOCK, 640, vec![minimum(3, -2.0)])),
            true,
            true,
        );
        // A copy still under way is not counted beside it.
        assert_eq!((found.hops(), found.cpu_hops()), (640 + 600, 640));
        found.cpu_now.clear();
        found.gpu_now = None;
        // The card has made a few more hops than asked for.
        let both = vec![minimum(3, -2.001), minimum(BLOCK + 1, -1.0)];
        found.keep(
            work.split(&(1..4), result(3 * BLOCK, 1923, both)),
            false,
            true,
        );
        assert_eq!((found.hops(), found.cpu_hops()), (640 + 2 * 641, 640));
        // The processor's copy of a part the card had done, cut short: left out.
        let rough = BasinHoppingResult {
            cancelled: true,
            ..result(BLOCK, 7, vec![minimum(0, -9.0)])
        };
        found.keep(work.split(&(2..3), rough), true, false);
        let parts = std::mem::take(&mut found.parts);
        drop(found);
        let all = work.together(parts);
        assert_eq!((all.hops, all.chain_best.len()), (640 + 2 * 641, 3 * BLOCK));
        let seen: Vec<_> = all.minima.iter().map(|m| (m.chain, m.energy)).collect();
        let kept = [
            (BLOCK + 3, -2.0),
            (BLOCK + 3, -2.001),
            (2 * BLOCK + 1, -1.0),
        ];
        assert_eq!(seen, kept);
        // The same minimum from both is listed once.
        let listed = work.finished(all.minima, || true).unwrap();
        let listed: Vec<f64> = listed.iter().map(|m| m.energy).collect();
        assert_eq!(listed, [-2.001, -1.0]);
    }

    /// Compiling the card's programs is not held against it, and hops nearly all done when the
    /// first are seen do not make it look faster than it is.
    #[test]
    fn a_cards_time_is_that_of_its_hops() {
        let begun = Instant::now();
        let at = |s: u64| begun + Duration::from_secs(s);
        let took = |first, now| whole_time(begun, first, 100, at(now)).as_secs_f64();
        assert_eq!(took(None, 10), 10.0);
        assert!((took(Some((at(4), 20)), 8) - 5.0).abs() < 1.0e-6);
        assert_eq!(took(Some((at(9), 90)), 10), 10.0);
        assert_eq!(took(Some((at(10), 100)), 10), 10.0);
    }

    /// Chains of parts 0 and 1 found the lowest minimum on the card, which hands it over under
    /// part 0's; the processor had done part 0 without finding it. It is in the list all the same.
    #[test]
    fn a_minimum_found_in_two_parts_outlives_the_copy_it_is_listed_under() {
        let work = work("CCCC", 2 * BLOCK, 10);
        // Apart in shape as in energy.
        let minimum = |chain, energy: f64| BasinMinimum {
            coords: work
                .mol
                .coords
                .iter()
                .map(|p| p.map(|x| x * (1.0 - energy)))
                .collect(),
            energy,
            chain,
            status: MinimizeStatus::Converged,
        };
        let mut found = lock(&work.found);
        let first = BasinHoppingResult {
            minima: vec![minimum(0, -1.0)],
            chain_best: vec![-1.0; BLOCK],
            hops: 640,
            ..Default::default()
        };
        found.keep(work.split(&(0..1), first), true, true);
        let card = BasinHoppingResult {
            minima: vec![minimum(5, -5.0)],
            chain_best: vec![-5.0; 2 * BLOCK],
            hops: 1280,
            ..Default::default()
        };
        found.keep(work.split(&(0..2), card), false, true);
        let parts = std::mem::take(&mut found.parts);
        drop(found);
        let all = work.together(parts);
        assert_eq!((all.hops, all.chain_best.len()), (1280, 2 * BLOCK));
        let best = all.chain_best.iter().copied().fold(f64::INFINITY, f64::min);
        let listed = work.finished(all.minima, || true).unwrap();
        assert_eq!((listed[0].energy, best), (-5.0, -5.0));
    }

    /// Searches that wait for others: each has a thread of its own, so the next one starts and
    /// answers Cancel however many there are.
    #[test]
    fn a_search_starts_and_cancels_while_many_others_wait() {
        let ff = ForceField::Mmff94;
        let butane = model("CCCC", ff);
        let hold = Arc::new(AtomicBool::new(true));
        let others: Vec<_> = (0..2 * Engine::global().num_threads())
            .map(|_| {
                let hold = hold.clone();
                gpu::spawn((), 0, move |_| {
                    while hold.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(())
                })
            })
            .collect();
        // And one that has all of the library's threads.
        for _ in 0..Engine::global().num_threads() {
            let hold = hold.clone();
            Engine::global().pool().spawn(move || {
                while hold.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(5));
                }
            });
        }
        let starts = |starts| {
            let settings = Settings {
                starts,
                ..Settings::default()
            };
            search(&butane, ff, NEVER).starts(settings.options())
        };
        // These would wait for ever.
        assert!(!starts(200).wait_blocking().unwrap().conformers.is_empty());
        let long = starts(10_000_000);
        long.cancel();
        assert!(long.wait_blocking().is_ok_and(|found| found.cancelled));
        hold.store(false, Ordering::Relaxed);
        for other in others {
            other.wait_blocking().unwrap();
        }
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
        let found = vec![
            minimum(3.8, 0.0, -1.0, 66),
            minimum(0.0, 3.8, -1.0, 1),
            minimum(0.0, 9.0, -0.9, 0),
            minimum(0.0, 30.0, 12.0, 0),
        ];
        let kept = |most| -> Vec<usize> {
            let kept = unique(&mol, found.clone(), 0.5, 0.5, 10.0, most);
            kept.iter().map(|m| m.chain).collect()
        };
        assert_eq!(kept(200), [1, 0]);
        assert_eq!(kept(1), [1]);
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
                // Enough that the processor is not done before the card's first ones.
                starts: 10_000,
                force_field: ff,
                ..Settings::default()
            };
            let alone = on(Devices::CpuOnly, &model, settings);
            let search = search(&model, ff, Duration::ZERO);
            let watched = search.watched.clone();
            let found = search.starts(settings.options()).wait_blocking().unwrap();
            let status = lock(&watched).clone();
            println!("{ff}: {}", status.text(false));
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
            println!("{ff}: {}", status.text(false));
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
    /// Every chain of a large model is a part of its own: eight can be shared, or done again by
    /// the faster device.
    #[test]
    fn a_few_chains_of_a_large_model_are_as_many_parts() {
        let ff = ForceField::Mmff94;
        let settings = Settings {
            method: Method::MonteCarlo,
            chains: 8,
            hops: 1,
            ..Settings::default()
        };
        let parts = |model: Model3d| {
            let search = search(&model, ff, NEVER);
            let options = super::super::hopping::options(&settings, &search.mol);
            search.hop_work(options).unwrap().parts()
        };
        assert_eq!(parts(packed(26)), 8);
        assert_eq!(parts(packed(2)), 1);
    }

    /// What is remembered about this computer changes where a search runs, not what the processor
    /// finds.
    #[test]
    fn remembered_speeds_do_not_change_what_the_processor_finds() {
        let model = packed(2);
        let settings = Settings {
            method: Method::MonteCarlo,
            chains: 2 * BLOCK,
            hops: 1,
            ..Settings::default()
        };
        let found = |known, card| {
            let mut search = search(&model, ForceField::Mmff94, NEVER);
            (search.split.known, search.split.card) = (known, card);
            let options = super::super::hopping::options(&settings, &search.mol);
            search.hops(options).wait_blocking().unwrap().minima
        };
        let first = found(None, false);
        assert!(!first.is_empty());
        for gpu in [None, Some(1.0e-3), Some(1.0e9)] {
            let known = Some(Speed { cpu: 1.0e3, gpu });
            assert_eq!(found(known, true), first);
        }
    }

    /// To the last digit, from the first hop to the list: a processor with fewer threads is only
    /// slower. (The library's threads are counted once, so each count has a process of its own.)
    #[test]
    fn the_number_of_threads_does_not_change_the_list() {
        let list = |threads: &str| {
            let done = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", "--nocapture"])
                .arg("conformer::shared::tests::print_a_list")
                .env("RAYON_NUM_THREADS", threads)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&done.stdout).into_owned();
            let why = String::from_utf8_lossy(&done.stderr);
            let at = |mark| text.find(mark).unwrap_or_else(|| panic!("{text}{why}"));
            assert!(text.contains(&format!("threads {threads}\n")), "{text}");
            text[at("list begins")..at("list ends")].to_owned()
        };
        assert_eq!(list("7"), list("2"));
    }

    #[test]
    #[ignore = "the other half of the_number_of_threads_does_not_change_the_list"]
    fn print_a_list() {
        println!("\nthreads {}", Engine::global().num_threads());
        println!("list begins");
        // A few minima, and many: they are minimised to the end in different ways.
        for (model, chains, hops, few) in [
            (packed(12), 4, 1, true),
            (several("CCCCO", 2), 32, 12, false),
        ] {
            let settings = Settings {
                method: Method::MonteCarlo,
                chains,
                hops,
                ..Settings::default()
            };
            let search = search(&model, ForceField::Mmff94, NEVER);
            let options = super::super::hopping::options(&settings, &search.mol);
            let found = search.hops(options).wait_blocking().unwrap().minima;
            assert!(
                !found.is_empty() && (found.len() < POLISHERS) == few,
                "{}",
                found.len()
            );
            for m in &found {
                println!("{:?} {:?}", m.energy, m.coords);
            }
        }
        println!("list ends");
    }

    /// Molecules of benzene, side by side.
    fn packed(count: usize) -> Model3d {
        several("C1=CC=CC=C1", count)
    }

    fn several(smiles: &str, count: usize) -> Model3d {
        let one = model(smiles, ForceField::Mmff94);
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
        three_d::assemble(&mol, &mol.coords, ff, solvation, 0.0)
    }

    /// The same, relaxed.
    fn benzenes(count: usize) -> Model3d {
        let (ff, solvation) = (ForceField::Mmff94, Solvation::default());
        three_d::optimize_with(&packed(count), ff, solvation, &[], &[]).unwrap()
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
        println!("{:?}, {}", begun.elapsed(), status.text(false));
        let alone = on(Devices::CpuOnly, &model, settings);
        println!("the processor alone {:?}", alone.progress().elapsed);
        let options = super::super::hopping::options(&settings, &mol);
        let fast = Arc::new(FastBuilder::new(builder.clone(), FastOptions::exact()));
        // The search may have ended while the card was still at its last hops.
        let mut session = loop {
            match Session::open() {
                Some(session) => break session.ok().unwrap(),
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        };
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
    /// while nothing runs, while the processor searches, and while the card is opened, tried and
    /// used.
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
            let mut times: Vec<Duration> = (0..200)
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
                times[100], times[190], times[199]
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
        let long = self::model(&"C".repeat(66), ff);
        // At any price (four times the budget), then as the app has it.
        for (name, model, worth) in [
            ("ibuprofen, forced", &model, Duration::ZERO),
            ("200 atoms", &long, share::WORTH),
        ] {
            let search = search(model, ff, worth);
            let watched = search.watched.clone();
            let settings = Settings {
                starts: 1_000_000,
                ..Settings::default()
            };
            let job = search.starts(settings.options());
            for _ in 0..3 {
                frames(name);
            }
            println!("{}", lock(&watched).text(true));
            job.cancel();
            let _ = job.wait_blocking();
        }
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
            println!("{}", lock(&watched).text(true));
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
            ("200 atoms", &"C".repeat(66), 300, 0, 0),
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
                if (method == Method::MonteCarlo && chains == 0)
                    || (method != Method::MonteCarlo && starts == 0)
                {
                    continue;
                }
                for devices in Devices::ALL.into_iter().rev() {
                    let run = on(devices, &model, settings);
                    println!(
                        "  {method:?} {devices:?}: {:.2} s, {:.3} kcal/mol, {} found, {}",
                        run.progress().elapsed.as_secs_f64(),
                        run.lowest().unwrap(),
                        run.conformers.len(),
                        run.devices().text(false)
                    );
                }
            }
        }
    }
}
