//! A scan running on a background thread: the points' energies stream back over a channel in
//! grid order, so the plot fills as they arrive; the UI polls each frame ([`Run::poll`]) and
//! can cancel between points.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use super::energy::{self, Evaluator, Relaxation};
use super::saved::SavedScan;
use super::source::{Point, Reference, Source};
use super::{Axis, Scan, ScanAxis, grid, previous_neighbour};
use crate::three_d::geom::Vec3;
use crate::three_d::{Constraint, ForceField, RESTRAINED_OPTIMIZE_STEPS, Solvation};

/// What the background thread reports.
#[derive(Debug)]
enum Message {
    /// The structure was read and the force field set up, in `setup`.
    Ready { atoms: usize, setup: Duration },
    /// Point `index`'s energy (NaN when it failed).
    Point { index: usize, energy: f64 },
    /// Point `index`'s relaxed structure, sent before its energy, and whether its minimisation
    /// converged.
    Relaxed {
        index: usize,
        coords: Vec<Vec3>,
        converged: bool,
    },
    /// Every point is done, or the scan was cancelled.
    Finished,
    /// The scan could not start.
    Failed(String),
}

/// Where a run is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub elapsed: Duration,
    /// The time still needed, estimated from the points done so far (none before the first).
    pub remaining: Option<Duration>,
    /// How long reading the structure and setting up the force field took.
    pub setup: Option<Duration>,
}

/// How a relaxed scan minimises each point: everything but the scanned parameters moves.
#[derive(Debug, Clone, PartialEq)]
pub struct Relax {
    /// Restraints kept at every point besides the scanned parameters — those set in the 3D
    /// view (fixed atoms, held lengths…). One over the same atoms as a scanned parameter gives
    /// way to the scanned value. Of the 3D model only: a scan of the assembly holds its
    /// molecules' centroids and orientations instead (see [`super::source::Placed`]) and leaves
    /// these out.
    pub constraints: Vec<Constraint>,
    /// The most minimiser steps per relaxation of a point (a point may be relaxed from two
    /// starts, see [`Run::start_relaxed`]); one still moving after them is unconverged.
    pub steps: u32,
}

impl Relax {
    /// Relaxing under `constraints` with a restrained optimisation's step budget.
    pub fn new(constraints: Vec<Constraint>) -> Self {
        Self {
            constraints,
            steps: RESTRAINED_OPTIMIZE_STEPS,
        }
    }

    /// The atoms fixed in place.
    fn fixed(&self) -> Vec<usize> {
        self.constraints
            .iter()
            .filter_map(|c| match *c {
                Constraint::Fix(a) => Some(a),
                _ => None,
            })
            .collect()
    }

    /// The restraints of the point where `params` take `values`.
    fn at(&self, params: &[super::Param], values: &[f64]) -> Vec<Constraint> {
        let held: Vec<Constraint> = params
            .iter()
            .zip(values)
            .filter_map(|(p, &v)| p.restraint(v))
            .collect();
        self.constraints
            .iter()
            .filter(|c| !held.iter().any(|h| h.same_atoms(c)))
            .copied()
            .chain(held.iter().copied())
            .collect()
    }
}

/// Each run's [`Run::id`], counted from the start of the process.
static RUNS: AtomicU64 = AtomicU64::new(0);

/// A scan: its grid, the energies so far, and the thread computing the rest.
pub struct Run {
    id: u64,
    pub scan: Scan,
    /// What was scanned, kept so a point can be applied to the design or the model.
    pub source: Arc<Source>,
    /// A relaxed scan's minimised structure at each point (`None` until it arrives, and for
    /// every point of a rigid scan).
    structures: Vec<Option<Vec<Vec3>>>,
    /// Atoms in the evaluated structure (known once the thread has read it).
    pub atoms: Option<usize>,
    /// Why the scan stopped early (a failure to start), for the window.
    pub error: Option<String>,
    receiver: Option<Receiver<Message>>,
    cancel: Arc<AtomicBool>,
    started: Instant,
    /// How long the run took, once it has ended (the clock stops then).
    elapsed: Option<Duration>,
    setup: Option<Duration>,
    cancelled: bool,
}

impl Run {
    /// Start scanning `axes` (any number, the parameters of `source` in order) under
    /// `force_field` in `solvation`.
    pub fn start(
        source: Source,
        axes: &[Axis],
        force_field: ForceField,
        solvation: Solvation,
    ) -> Result<Run, String> {
        let points = grid(axes);
        let work = move |source: &Source, send: &Sender<Message>, cancel: &AtomicBool| {
            let Some((_, mut evaluator)) = set_up(source, force_field, solvation, send) else {
                return;
            };
            for (index, values) in points.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let energy = match source.at(values) {
                    Ok(Point::Coords(coords)) => evaluator.energy(&coords),
                    Ok(Point::Rebuilt { atoms, bonds }) => {
                        energy::single_point(&atoms, &bonds, force_field, solvation)
                    }
                    Err(_) => f64::NAN,
                };
                if send.send(Message::Point { index, energy }).is_err() {
                    // The window went away.
                    return;
                }
            }
        };
        Ok(Self::spawn(source, axes, force_field, solvation, work))
    }

    /// Start a relaxed scan: at every point the scanned parameters are set and held while
    /// everything else is minimised under `relax` (under `force_field` in `solvation`), and
    /// the energy is that of the minimised structure. Each point starts from its neighbour's minimised structure: one step back
    /// along the last axis it is not at the start of ([`previous_neighbour`] — the previous
    /// point, else the first of the previous row, of the previous slab…).
    ///
    /// Of the 3D model, a point is minimised as Optimize minimises ([`Evaluator::relax`]), from
    /// its neighbour's structure and from the scan's starting one, and the lower of the two
    /// kept (see [`relax_model_point`]). The atoms fixed in `relax` stay where they were when
    /// the scan started at every point: each parameter is set by moving a side that holds none
    /// of them (the anchor's side too when there is no other, the minimiser moving the anchor
    /// anyway), so a scan whose fixed atoms sit on both sides of a parameter — which only the
    /// minimiser could reach, if at all — is refused.
    ///
    /// Of the assembly, every molecule keeps the place and orientation the design at the
    /// point's values gives it — the centroid of its atoms and their best-fitting turn — while
    /// its shape relaxes freely (see [`super::source::Placed`] and [`Evaluator::relax_held`]);
    /// the neighbour's shapes are moved to the point's places to start from, and the point is
    /// relaxed from its rigid structure as well when that start does not end converged at most
    /// as high as the rigid structure (see [`relax_placed`]), so no point's energy is above the
    /// rigid scan's. A point whose atoms differ from the start's (see [`Point::Rebuilt`]) has
    /// no neighbour of the same atoms: it is relaxed on its own from its rigid structure, on a
    /// molecule read for it.
    ///
    /// A dimer's coordinates ([`super::Param::Dimer`]) hold molecule B's whole pose in molecule
    /// A's frame at every point — all six of its coordinates, not only those scanned — while
    /// both molecules' shapes relax ([`crate::dimer::Parts::hold`]) under the 3D view's
    /// restraints. A scan of them with other parameters is refused, and so is one whose B has
    /// a fixed atom (it moves as a whole).
    pub fn start_relaxed(
        source: Source,
        axes: &[Axis],
        force_field: ForceField,
        solvation: Solvation,
        relax: Relax,
    ) -> Result<Run, String> {
        let points = grid(axes);
        let params = source.params().to_vec();
        let fixed = relax.fixed();
        if let Some(why) = source.fixed_conflict(&fixed) {
            return Err(why);
        }
        if params.iter().any(super::Param::is_dimer) && !params.iter().all(super::Param::is_dimer) {
            return Err(t!("scan.window.dimer_mixed").into());
        }
        if dimer_parts(&params).is_some_and(|parts| parts.b.iter().any(|i| fixed.contains(i))) {
            return Err(t!("dimer.window.fixed_moving").into());
        }
        let shape: Vec<usize> = axes.iter().map(Axis::count).collect();
        let work = move |source: &Source, send: &Sender<Message>, cancel: &AtomicBool| {
            let steps = relax.steps;
            let relax_point = |evaluator: &mut Evaluator,
                               reference: &Reference,
                               values: &[f64],
                               from: Option<&[Vec3]>| {
                if let Source::Assembly { .. } = source {
                    return relax_placed(source, evaluator, values, from, steps, cancel);
                }
                let held = relax.at(&params, values);
                let relax_from = |evaluator: &mut Evaluator, from: &[Vec3]| {
                    let mut from = from.to_vec();
                    // The minimiser keeps the fixed atoms where they start; put them back
                    // where they were at the scan's start exactly, whatever it left them at.
                    for &a in &fixed {
                        if let (Some(at), Some(&start)) = (from.get_mut(a), reference.coords.get(a))
                        {
                            *at = start;
                        }
                    }
                    match source.at_from(&from, values, &fixed) {
                        // A dimer's coordinates hold B's whole pose in A's frame, the two
                        // molecules' shapes relaxing (see `Parts::hold`).
                        Ok(Point::Coords(coords)) => match dimer_parts(&params) {
                            Some(parts) => {
                                let relative = parts.relative(&coords);
                                let hold = |c: &mut [Vec3]| parts.hold(c, &relative);
                                evaluator.relax_held_under(&coords, &held, steps, cancel, &hold)
                            }
                            None => evaluator.relax(&coords, &held, steps, cancel),
                        },
                        Ok(Point::Rebuilt { .. }) | Err(_) => Relaxation::Failed,
                    }
                };
                let relaxed = relax_model_point(evaluator, &reference.coords, from, relax_from);
                let keep = match &relaxed {
                    Relaxation::Done { coords, .. } => Some(coords.clone()),
                    _ => None,
                };
                (relaxed, keep)
            };
            relax_points(
                source,
                (force_field, solvation),
                &points,
                &shape,
                send,
                cancel,
                relax_point,
            );
        };
        let mut run = Self::spawn(source, axes, force_field, solvation, work);
        run.scan.relaxed = true;
        Ok(run)
    }

    /// Start `work` on a thread for a scan over `axes`. `work` sends the messages; the
    /// finishing one is sent here.
    fn spawn(
        source: Source,
        axes: &[Axis],
        force_field: ForceField,
        solvation: Solvation,
        work: impl FnOnce(&Source, &Sender<Message>, &AtomicBool) + Send + 'static,
    ) -> Run {
        let scan_axes = axes
            .iter()
            .map(|a| ScanAxis {
                param: a.param.clone(),
                label: a.param.label(design_of(&source), model_of(&source)),
                values: a.values(),
            })
            .collect();
        let scan = Scan::new(scan_axes, force_field, solvation, energy::unit(force_field));
        let source = Arc::new(source);
        let cancel = Arc::new(AtomicBool::new(false));
        let (send, receive) = mpsc::channel();
        let (thread_source, thread_cancel) = (source.clone(), cancel.clone());
        let spawned = std::thread::Builder::new()
            .name("param-scan".to_owned())
            .spawn(move || {
                work(&thread_source, &send, &thread_cancel);
                let _ = send.send(Message::Finished);
            });
        let mut run = Run {
            id: RUNS.fetch_add(1, Ordering::Relaxed),
            structures: vec![None; scan.total()],
            scan,
            source,
            atoms: None,
            error: None,
            receiver: Some(receive),
            cancel,
            started: Instant::now(),
            elapsed: None,
            setup: None,
            cancelled: false,
        };
        if let Err(e) = spawned {
            run.error = Some(t!("scan.error.start_failed", error = e));
            run.receiver = None;
            run.elapsed = Some(Duration::ZERO);
        }
        run
    }

    /// A finished run holding `scan` (no thread): for tests and previews.
    pub fn finished(scan: Scan, source: Source) -> Run {
        Run {
            id: RUNS.fetch_add(1, Ordering::Relaxed),
            structures: vec![None; scan.total()],
            scan,
            source: Arc::new(source),
            atoms: None,
            error: None,
            receiver: None,
            cancel: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            elapsed: Some(Duration::ZERO),
            setup: None,
            cancelled: false,
        }
    }

    /// A finished relaxed run holding `scan` and each point's minimised structure (no
    /// thread): for tests and previews.
    pub fn finished_relaxed(
        mut scan: Scan,
        source: Source,
        mut structures: Vec<Option<Vec<Vec3>>>,
    ) -> Run {
        scan.relaxed = true;
        structures.resize(scan.total(), None);
        let mut run = Self::finished(scan, source);
        run.structures = structures;
        run
    }

    /// The scan as a package saves it (see [`SavedScan`]): `None` while it runs (its points
    /// are not all in) or when it could not start (there is nothing to show but why). A
    /// cancelled scan is saved with the points done by then.
    pub fn to_saved(&self) -> Option<SavedScan> {
        if self.is_running() || self.error.is_some() {
            return None;
        }
        Some(SavedScan {
            scan: self.scan.clone(),
            source: (*self.source).clone(),
            structures: self.structures.clone(),
            atoms: self.atoms,
            elapsed: self.progress().elapsed,
            cancelled: self.cancelled,
        })
    }

    /// The finished scan `saved` holds, as it was when saved (a run of its own: another
    /// [`Run::id`]).
    pub fn from_saved(saved: SavedScan) -> Run {
        let SavedScan {
            scan,
            source,
            structures,
            atoms,
            elapsed,
            cancelled,
        } = saved;
        let mut run = Self::finished(scan, source);
        run.structures = structures;
        run.structures.resize(run.scan.total(), None);
        run.atoms = atoms;
        run.elapsed = Some(elapsed);
        run.cancelled = cancelled;
        run
    }

    /// Which run this is: no other in the process has the same. With [`Scan::done`] it says
    /// whether the energies have changed (a point's energy is only ever set once).
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Point `index`'s minimised structure, in a relaxed scan once the point is in.
    pub fn structure(&self, index: usize) -> Option<&[Vec3]> {
        self.structures.get(index)?.as_deref()
    }

    pub fn is_running(&self) -> bool {
        self.receiver.is_some()
    }

    pub fn was_cancelled(&self) -> bool {
        self.cancelled
    }

    /// Stop after the point being computed (a relaxed scan part-way through its minimisation,
    /// that point dropped); the points done so far stay.
    pub fn cancel(&mut self) {
        if self.is_running() {
            self.cancel.store(true, Ordering::Relaxed);
            self.cancelled = true;
        }
    }

    /// Take the energies that have arrived. Returns whether anything changed.
    pub fn poll(&mut self) -> bool {
        let Some(receiver) = &self.receiver else {
            return false;
        };
        let mut changed = false;
        loop {
            match receiver.try_recv() {
                Ok(Message::Ready { atoms, setup }) => {
                    self.atoms = Some(atoms);
                    self.setup = Some(setup);
                }
                Ok(Message::Point { index, energy }) => {
                    if let Some(slot) = self.scan.energies.get_mut(index) {
                        *slot = Some(energy);
                    }
                }
                Ok(Message::Relaxed {
                    index,
                    coords,
                    converged,
                }) => {
                    if let Some(slot) = self.structures.get_mut(index) {
                        *slot = Some(coords);
                    }
                    if let Some(slot) = self.scan.unconverged.get_mut(index) {
                        *slot = !converged;
                    }
                }
                Ok(Message::Failed(e)) => self.error = Some(e),
                Ok(Message::Finished) | Err(TryRecvError::Disconnected) => {
                    self.receiver = None;
                    self.elapsed = Some(self.started.elapsed());
                    return true;
                }
                Err(TryRecvError::Empty) => return changed,
            }
            changed = true;
        }
    }

    /// Wait for the thread to finish (tests, and closing).
    pub fn wait(&mut self) {
        while self.is_running() {
            self.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn progress(&self) -> Progress {
        let done = self.scan.done();
        let total = self.scan.total();
        let elapsed = self.elapsed.unwrap_or_else(|| self.started.elapsed());
        let setup = self.setup;
        let remaining = (done > 0 && self.is_running()).then(|| {
            let per_point = elapsed.saturating_sub(setup.unwrap_or_default()) / done as u32;
            per_point * (total - done) as u32
        });
        Progress {
            done,
            total,
            elapsed,
            remaining,
            setup,
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // A scan nobody will look at stops at the next point.
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Read the structure the scan starts from and set the force field up for it in `solvation`,
/// telling the window how long that took; on failure the window is told why and `None`
/// returned.
fn set_up(
    source: &Source,
    force_field: ForceField,
    solvation: Solvation,
    send: &Sender<Message>,
) -> Option<(Reference, Evaluator)> {
    let started = Instant::now();
    let set_up = source.reference().and_then(|r| {
        Evaluator::with_torsion_terms(&r.molfile, force_field, solvation, r.terms.clone())
            .map(|e| (r, e))
    });
    match set_up {
        Ok((reference, evaluator)) => {
            let _ = send.send(Message::Ready {
                atoms: evaluator.atoms(),
                setup: started.elapsed(),
            });
            Some((reference, evaluator))
        }
        Err(e) => {
            let _ = send.send(Message::Failed(e));
            None
        }
    }
}

/// The points of a relaxed scan, in grid order: each relaxed by `relax_point` (given the
/// evaluator set up for the reference, the reference, the point's values and what its
/// neighbour kept — see [`Run::start_relaxed`]), which returns how it went and what the points
/// after it are to start from (`None` when they cannot: they start afresh). Sends each point's
/// structure, energy and convergence, until done or cancelled. The evaluator is set up under
/// the force field and in the solvent given.
fn relax_points(
    source: &Source,
    (force_field, solvation): (ForceField, Solvation),
    points: &[Vec<f64>],
    shape: &[usize],
    send: &Sender<Message>,
    cancel: &AtomicBool,
    mut relax_point: impl FnMut(
        &mut Evaluator,
        &Reference,
        &[f64],
        Option<&[Vec3]>,
    ) -> (Relaxation, Option<Vec<Vec3>>),
) {
    let Some((reference, mut evaluator)) = set_up(source, force_field, solvation, send) else {
        return;
    };
    // What each point keeps for the points after it (its minimised structure).
    let mut kept: Vec<Option<Vec<Vec3>>> = vec![None; points.len()];
    for (index, values) in points.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let from = previous_neighbour(shape, index).and_then(|n| kept[n].as_deref());
        let (relaxed, keep) = relax_point(&mut evaluator, &reference, values, from);
        let energy = match relaxed {
            Relaxation::Cancelled => break,
            Relaxation::Failed => f64::NAN,
            Relaxation::Done {
                coords,
                energy,
                converged,
            } => {
                let message = Message::Relaxed {
                    index,
                    coords,
                    converged,
                };
                if send.send(message).is_err() {
                    return;
                }
                energy
            }
        };
        kept[index] = keep;
        if send.send(Message::Point { index, energy }).is_err() {
            return;
        }
    }
}

/// Relax the assembly's point at `values` (see [`Run::start_relaxed`]) on `evaluator`, set up
/// for the reference, from the neighbour's molecule shapes `from` (else the rigid structure),
/// holding every molecule in place ([`super::source::Placed::hold`]); or on its own when its
/// atoms are other than the reference's. Returns the molecules' shapes to keep for the points
/// after it.
///
/// A start from the neighbour's shapes can end above the rigid structure (shapes that do not
/// suit this point, or too few steps to leave them): unless it converged at most as high as
/// the rigid structure, the point is relaxed from the rigid structure too — which never ends
/// above it — and the lower of the two kept.
fn relax_placed(
    source: &Source,
    evaluator: &mut Evaluator,
    values: &[f64],
    from: Option<&[Vec3]>,
    steps: u32,
    cancel: &AtomicBool,
) -> (Relaxation, Option<Vec<Vec3>>) {
    let Ok(placed) = source.placed_at(values) else {
        return (Relaxation::Failed, None);
    };
    let hold = |coords: &mut [Vec3]| placed.hold(coords);
    let relaxed = match &placed.point {
        Point::Coords(rigid) => {
            // The neighbour's shapes, placed as the molecules are here.
            match from.and_then(|shapes| placed.place(shapes)) {
                None => evaluator.relax_held(rigid, steps, cancel, &hold),
                Some(warm) => {
                    let warmed = evaluator.relax_held(&warm, steps, cancel, &hold);
                    let rigid_energy = evaluator.energy(rigid);
                    match warmed {
                        Relaxation::Done {
                            energy,
                            converged: true,
                            ..
                        } if energy <= rigid_energy => warmed,
                        Relaxation::Cancelled => Relaxation::Cancelled,
                        warmed => {
                            let fresh = evaluator.relax_held(rigid, steps, cancel, &hold);
                            lower(warmed, fresh)
                        }
                    }
                }
            }
        }
        Point::Rebuilt { atoms, bonds } => {
            let method = (evaluator.force_field(), evaluator.solvation());
            relax_alone(atoms, bonds, &hold, method, steps, cancel)
        }
    };
    let keep = match (&relaxed, &placed.point) {
        (Relaxation::Done { coords, .. }, Point::Coords(_)) => Some(placed.to_local(coords)),
        _ => None,
    };
    (relaxed, keep)
}

/// The molecules of the first dimer coordinate among `params`, if there is one.
fn dimer_parts(params: &[super::Param]) -> Option<&crate::dimer::Parts> {
    params.iter().find_map(|p| match p {
        super::Param::Dimer { parts, .. } => Some(parts),
        _ => None,
    })
}

/// Relax a point of the 3D model with `relax_from` (on `evaluator`, from the structure given)
/// from the neighbour's minimised structure `from`, if there is one, and from `start` (the
/// scan's starting structure), keeping the lower (see [`lower`]).
///
/// Started from its neighbour alone, each point stays on the neighbour's branch — the side
/// chains turned as the neighbour has them — up to wherever that branch ends; and a branch can
/// end well above another the scan's start leads to. A heptyl–propoxy biphenyl (MMFF94s)
/// relaxed along its C–O–C–C dihedral stayed 0.6 and 1.2 kcal/mol high at 130° and 140°, then
/// dropped 1.8 kcal/mol at 150°.
fn relax_model_point(
    evaluator: &mut Evaluator,
    start: &[Vec3],
    from: Option<&[Vec3]>,
    mut relax_from: impl FnMut(&mut Evaluator, &[Vec3]) -> Relaxation,
) -> Relaxation {
    let fresh = relax_from(evaluator, start);
    match from {
        Some(from) if fresh != Relaxation::Cancelled => lower(relax_from(evaluator, from), fresh),
        _ => fresh,
    }
}

/// Of two relaxations of one point, the one of the lower energy (`b` on a tie); one that failed
/// gives way to the other, and either cancelled cancels.
fn lower(a: Relaxation, b: Relaxation) -> Relaxation {
    match (&a, &b) {
        (Relaxation::Cancelled, _) | (_, Relaxation::Cancelled) => Relaxation::Cancelled,
        (Relaxation::Done { energy: x, .. }, Relaxation::Done { energy: y, .. }) if x < y => a,
        (Relaxation::Done { .. }, Relaxation::Failed) => a,
        _ => b,
    }
}

/// Relax a structure other than the scan's reference (an assembly point with other atoms)
/// from where `atoms` are, held by `hold`, on a molecule read for it, under the force field
/// and in the solvent given.
fn relax_alone(
    atoms: &[crate::three_d::Atom3d],
    bonds: &[crate::three_d::Bond3d],
    hold: &dyn Fn(&mut [Vec3]),
    (force_field, solvation): (ForceField, Solvation),
    steps: u32,
    cancel: &AtomicBool,
) -> Relaxation {
    let molfile = energy::molfile(atoms, bonds);
    let Ok(mut evaluator) = Evaluator::new(&molfile, force_field, solvation) else {
        return Relaxation::Failed;
    };
    let coords: Vec<Vec3> = atoms.iter().map(|a| a.pos).collect();
    evaluator.relax_held(&coords, steps, cancel, hold)
}

fn design_of(source: &Source) -> Option<&crate::assembly::Design> {
    match source {
        Source::Assembly { design, .. } => Some(design),
        Source::Model { .. } => None,
    }
}

fn model_of(source: &Source) -> Option<&crate::three_d::Model3d> {
    match source {
        Source::Model { model, .. } => Some(model),
        Source::Assembly { .. } => None,
    }
}

/// `d` as "1 min 05 s", "12.3 s" or "0.04 s" (in Japanese "1 分 05 秒", "12.3 秒", "0.04 秒").
pub fn format_duration(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s < 10.0 {
        t!("scan.duration.seconds", seconds = format!("{s:.2}"))
    } else if s < 60.0 {
        t!("scan.duration.seconds", seconds = format!("{s:.1}"))
    } else if s < 3600.0 {
        t!(
            "scan.duration.minutes",
            minutes = (s / 60.0) as u64,
            seconds = format!("{:02}", (s % 60.0) as u64)
        )
    } else {
        t!(
            "scan.duration.hours",
            hours = (s / 3600.0) as u64,
            minutes = format!("{:02}", ((s % 3600.0) / 60.0) as u64)
        )
    }
}

#[cfg(test)]
impl Run {
    /// A scan that runs until it is cancelled.
    pub fn running_for_test() -> Run {
        // With its molfile, as every real model has (a package refuses a model without).
        let mut model = tests::chain_model();
        model.molfile = energy::molfile(&model.atoms, &model.bonds);
        let source = Source::model(
            &model,
            None,
            vec![crate::scan::Param::Dihedral([0, 1, 2, 3])],
        );
        Run::spawn(
            source,
            &[tests::dihedral_axis(3)],
            ForceField::Uff,
            Solvation::default(),
            |_: &Source, _: &Sender<Message>, cancel: &AtomicBool| {
                while !cancel.load(Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::Param;
    use crate::three_d::edit;
    use crate::three_d::{Atom3d, Bond3d, Model3d};

    /// A model for the plumbing tests (its energy is never asked of a force field).
    pub(super) fn chain_model() -> Model3d {
        let pos = [
            [0.0, 0.0, 0.0],
            [1.5, 0.0, 0.0],
            [2.0, 1.4, 0.0],
            [3.5, 1.4, 0.0],
        ];
        Model3d {
            atoms: pos
                .iter()
                .map(|&pos| Atom3d {
                    element: "C".into(),
                    pos,
                })
                .collect(),
            bonds: (0..3)
                .map(|i| Bond3d {
                    begin: i,
                    end: i + 1,
                    order: 1,
                })
                .collect(),
            force_field: ForceField::Uff,
            solvation: Solvation::default(),
            energy: 0.0,
            energy_unit: "kJ/mol".into(),
            formula: "C4".into(),
            molfile: String::new(),
        }
    }

    pub(super) fn dihedral_axis(points: usize) -> Axis {
        Axis {
            param: Param::Dihedral([0, 1, 2, 3]),
            start: -180.0,
            end: 180.0,
            points,
        }
    }

    /// The work of a real scan, with a made-up energy: the dihedral's cosine, slowly.
    fn fake_work(
        delay: Duration,
    ) -> impl FnOnce(&Source, &Sender<Message>, &AtomicBool) + Send + 'static {
        move |source: &Source, send: &Sender<Message>, cancel: &AtomicBool| {
            let _ = send.send(Message::Ready {
                atoms: 4,
                setup: Duration::ZERO,
            });
            for index in 0.. {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(delay);
                let values = [-180.0 + 10.0 * index as f64];
                let energy = match source.at(&values) {
                    Ok(Point::Coords(c)) if index % 5 != 4 => source.params()[0]
                        .read_coords(&c)
                        .unwrap()
                        .to_radians()
                        .cos(),
                    _ => f64::NAN,
                };
                if send.send(Message::Point { index, energy }).is_err() || index >= 36 {
                    break;
                }
            }
        }
    }

    #[test]
    fn points_stream_in_and_failures_stay_nan() {
        let source = Source::model(&chain_model(), None, vec![Param::Dihedral([0, 1, 2, 3])]);
        let mut run = Run::spawn(
            source,
            &[dihedral_axis(37)],
            ForceField::Uff,
            Solvation::default(),
            fake_work(Duration::ZERO),
        );
        run.wait();
        assert!(!run.is_running());
        assert_eq!(run.scan.done(), 37);
        assert_eq!(run.atoms, Some(4));
        let nan = run
            .scan
            .energies
            .iter()
            .filter(|e| e.unwrap().is_nan())
            .count();
        assert_eq!(nan, 7, "every fifth point failed");
        // cos(dihedral): the minimum at ±180°.
        let (at, _) = run.scan.minimum().unwrap();
        assert!(at == 0 || at == 36, "{at}");
        assert_eq!(run.progress().remaining, None, "done");
    }

    #[test]
    fn cancelling_keeps_the_points_done() {
        let source = Source::model(&chain_model(), None, vec![Param::Dihedral([0, 1, 2, 3])]);
        let mut run = Run::spawn(
            source,
            &[dihedral_axis(37)],
            ForceField::Uff,
            Solvation::default(),
            fake_work(Duration::from_millis(15)),
        );
        while run.scan.done() < 2 {
            run.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        let progress = run.progress();
        assert!(
            progress.remaining.is_some(),
            "an estimate once points are in"
        );
        run.cancel();
        run.wait();
        assert!(run.was_cancelled());
        let done = run.scan.done();
        assert!((2..37).contains(&done), "{done}");
        // The points done are the first ones, in order.
        assert!(run.scan.energies[..done].iter().all(Option::is_some));
        assert!(run.scan.energies[done..].iter().all(Option::is_none));
    }

    /// Setting a parameter for a relaxed scan never moves a fixed atom: the side holding none
    /// moves, even when it holds the anchor or is the larger one.
    #[test]
    fn fixed_atoms_stay_put_when_a_parameter_is_set() {
        let model = chain_model();
        let start = edit::coords(&model);
        let bond = Param::Bond([2, 3]);
        // Unfixed, the smaller side (atom 3) moves; fixed, the rest of the chain does.
        let source = Source::model(&model, Some(0), vec![bond.clone()]);
        let Ok(Point::Coords(rigid)) = source.at(&[1.7]) else {
            panic!("rigid")
        };
        assert_ne!(
            rigid[3], start[3],
            "the rigid scan moves the smaller side, as before"
        );
        assert_eq!(rigid[0], start[0], "never the anchor");
        // The middle bond's sides are the same size; that of atoms 2 and 3 moves unless fixed.
        let middle = Param::Bond([1, 2]);
        for (anchor, fixed, bond) in [
            (Some(0), vec![3], &bond),
            (None, vec![3], &bond),
            (None, vec![2, 3], &middle),
            (Some(0), vec![3, 2], &middle),
        ] {
            let source = Source::model(&model, anchor, vec![bond.clone()]);
            assert_eq!(source.fixed_conflict(&fixed), None);
            let Ok(Point::Coords(c)) = source.at_from(&start, &[1.7], &fixed) else {
                panic!("{anchor:?} {fixed:?}")
            };
            assert!((bond.read_coords(&c).unwrap() - 1.7).abs() < 1e-9);
            for &a in &fixed {
                assert_eq!(c[a], start[a], "{anchor:?} {fixed:?}: fixed atom {a} moved");
            }
        }
        // A fixed atom on the smaller side of a dihedral's bond: the other side turns.
        let dihedral = Param::Dihedral([0, 1, 2, 3]);
        let source = Source::model(&model, None, vec![dihedral.clone()]);
        let Ok(Point::Coords(c)) = source.at_from(&start, &[60.0], &[3]) else {
            panic!("dihedral")
        };
        assert!(
            crate::three_d::geom::wrap_degrees(dihedral.read_coords(&c).unwrap() - 60.0).abs()
                < 1e-6
        );
        assert_eq!(c[3], start[3]);
        assert_eq!(c[2], start[2]);
        // Fixed atoms on both sides: refused, naming the parameter.
        let source = Source::model(&model, None, vec![bond.clone()]);
        let why = source.fixed_conflict(&[0, 3]).expect("both sides fixed");
        assert!(why.contains("both sides") && why.contains("C3–C4"), "{why}");
        assert!(source.at_from(&start, &[1.7], &[0, 3]).is_err());
        let source = Source::model(&model, Some(0), vec![Param::Angle([1, 2, 3])]);
        assert!(source.fixed_conflict(&[0, 3]).is_some());
        assert_eq!(
            source.fixed_conflict(&[0]),
            None,
            "the arm with atom 3 swings"
        );
        let Err(message) = Run::start_relaxed(
            Source::model(&model, None, vec![bond]),
            &[Axis {
                param: Param::Bond([2, 3]),
                start: 1.4,
                end: 1.7,
                points: 2,
            }],
            ForceField::Uff,
            Solvation::default(),
            Relax::new(vec![Constraint::Fix(0), Constraint::Fix(3)]),
        ) else {
            panic!("a scan that must move a fixed atom started");
        };
        assert!(message.contains("both sides"), "{message}");
    }

    /// A rigid scan keeps the anchor as the 編集 tools do: a parameter it blocks on every side
    /// fails (only a relaxed scan lets the anchor go, for the minimiser moves it anyway).
    #[test]
    fn rigid_scans_never_move_the_anchor() {
        // Cyclopropane 0-1-2 with the chain 0-3-4: of the angle 1-0-3, the arm with atom 1 is
        // in the ring, and the other holds the anchor 4.
        let pos = [
            [0.0, 0.0, 0.0],
            [1.5, 0.0, 0.0],
            [0.75, 1.3, 0.0],
            [-1.0, -1.1, 0.0],
            [-2.5, -1.1, 0.0],
        ];
        let model = Model3d {
            atoms: pos
                .iter()
                .map(|&pos| Atom3d {
                    element: "C".into(),
                    pos,
                })
                .collect(),
            bonds: [(0, 1), (1, 2), (2, 0), (0, 3), (3, 4)]
                .into_iter()
                .map(|(begin, end)| Bond3d {
                    begin,
                    end,
                    order: 1,
                })
                .collect(),
            force_field: ForceField::Uff,
            solvation: Solvation::default(),
            energy: 0.0,
            energy_unit: "kJ/mol".into(),
            formula: "C5".into(),
            molfile: String::new(),
        };
        let start = edit::coords(&model);
        let angle = Param::Angle([1, 0, 3]);
        let source = Source::model(&model, Some(4), vec![angle.clone()]);
        let blocked = crate::three_d::geom::set_angle(
            &start,
            &edit::graph(&model),
            [1, 0, 3],
            100.0,
            Some(4),
        );
        assert_eq!(blocked, Err(crate::three_d::geom::EditError::AnchorBlocks));
        for value in [100.0, 130.0] {
            assert_eq!(
                source.at(&[value]),
                Err(crate::three_d::geom::EditError::AnchorBlocks.to_string()),
                "the rigid point at {value}° fails as before"
            );
        }
        // A relaxed scan sets it, moving the anchor.
        let Ok(Point::Coords(c)) = source.at_from(&start, &[100.0], &[]) else {
            panic!("relaxed")
        };
        assert!((angle.read_coords(&c).unwrap() - 100.0).abs() < 1e-6);
    }

    #[test]
    fn durations_read_in_english() {
        assert_eq!(format_duration(Duration::from_millis(12_340)), "12.3 s");
        assert_eq!(format_duration(Duration::from_millis(42)), "0.04 s");
        assert_eq!(format_duration(Duration::from_secs(65)), "1 min 05 s");
        assert_eq!(format_duration(Duration::from_secs(7_260)), "2 h 01 min");
    }

    #[test]
    fn durations_read_in_japanese() {
        let _lang = crate::i18n::ScopedLanguage::new(crate::i18n::Lang::Ja);
        assert_eq!(format_duration(Duration::from_millis(12_340)), "12.3 秒");
        assert_eq!(format_duration(Duration::from_millis(42)), "0.04 秒");
        assert_eq!(format_duration(Duration::from_secs(65)), "1 分 05 秒");
        assert_eq!(format_duration(Duration::from_secs(7_260)), "2 時間 01 分");
    }
}

/// Real scans through the force fields.
#[cfg(test)]
mod energy_tests {
    use super::*;
    use crate::assembly::math;
    use crate::assembly::model::{Component, Design, Instance, Step};
    use crate::assembly::place::centroid;
    use crate::scan::{Param, PoseField, StepField};

    /// Points enough that a scan is still running when cancelled.
    const MAX_POINTS: usize = 200;
    use crate::three_d::edit;
    use crate::three_d::{Model3d, OPTIMIZE_STEPS};
    use chembuider_rs::BondOrder;

    fn generate(drawing: &chembuider_rs::Molecule, force_field: ForceField) -> Model3d {
        crate::three_d::generate(
            drawing,
            &chembuider_rs::Config::default(),
            force_field,
            Solvation::default(),
        )
        .expect("generate")
    }

    /// Butane as [`crate::three_d::generate`] built it once under `force_field`; its carbons
    /// are atoms 0–3, as drawn. The builder places the atoms differently every time, and how a
    /// relaxed scan's minimisations go with them, so the tests start from these. UFF's is a
    /// build one of whose relaxed points used to end unconverged, as about one in forty did
    /// (see `a_pass_out_of_steps_keeps_the_minimum_before_it` in the engine).
    pub(crate) fn butane(force_field: ForceField) -> Model3d {
        let molfile = match force_field {
            ForceField::Mmff94 => include_str!("../../tests/data/optimize/butane_mmff94.mol"),
            ForceField::Uff => include_str!("../../tests/data/optimize/butane_uff.mol"),
            _ => panic!("no butane under {force_field}"),
        };
        // Relaxed under the force field itself: the files are OpenBabel's minima, and a rigid
        // scan turns the methyls with the hydrogens where the start has them.
        let built = crate::three_d::model_from_molfile(molfile, force_field);
        crate::three_d::optimize(&built, force_field, Solvation::default()).expect("relaxed butane")
    }

    /// The butane torsion profile: anti (180°) lowest, gauche (±60°) above it, eclipsed (±120°)
    /// above gauche and syn (0°) the highest — the shape, not the numbers. Under UFF a rigid
    /// turn leaves gauche (its methyls' hydrogens in contact) above eclipsed: RDKit's own UFF
    /// gives 1.765, 6.277, 6.469 and 23.799 kcal/mol at 180°, 120°, 60° and 0° from its
    /// minimum, as here.
    #[test]
    fn a_butane_torsion_scan_has_the_textbook_shape() {
        for force_field in [ForceField::Mmff94, ForceField::Uff] {
            let model = butane(force_field);
            let param = Param::Dihedral([0, 1, 2, 3]);
            let axis = Axis {
                param: param.clone(),
                start: -180.0,
                end: 180.0,
                points: 13,
            };
            let source = Source::model(&model, None, vec![param]);
            let started = Instant::now();
            let mut run = Run::start(
                source,
                std::slice::from_ref(&axis),
                force_field,
                Solvation::default(),
            )
            .expect("start");
            run.wait();
            let elapsed = started.elapsed();
            assert_eq!(run.error, None);
            assert_eq!(run.scan.done(), 13);
            let e: Vec<f64> = run.scan.energies.iter().map(|e| e.unwrap()).collect();
            assert!(e.iter().all(|e| e.is_finite()), "{e:?}");
            // Values: -180, -150, …, 0 (index 6), …, 180.
            let at = |deg: i32| e[((deg + 180) / 30) as usize];
            let (min, _) = run.scan.minimum().unwrap();
            assert!(
                min == 0 || min == 12,
                "{force_field}: minimum at {min}: {e:?}"
            );
            assert!(
                (at(-180) - at(180)).abs() < 1e-3,
                "{force_field}: ±180° differ {e:?}"
            );
            assert!(
                at(0) > at(120) && at(0) > at(-120),
                "{force_field}: syn highest {e:?}"
            );
            if force_field != ForceField::Uff {
                assert!(
                    at(120) > at(60) && at(-120) > at(-60),
                    "{force_field}: {e:?}"
                );
            }
            assert!(at(60) > at(180), "{force_field}: gauche above anti {e:?}");
            assert_eq!(run.scan.unit, model.energy_unit);
            eprintln!(
                "{force_field}: 13 points in {elapsed:?} (setup {:?})",
                run.progress().setup
            );
        }
    }

    fn benzene() -> Component {
        let mut drawing = chembuider_rs::Molecule::default();
        let ids: Vec<u32> = (0..6)
            .map(|i| {
                let t = std::f32::consts::PI / 3.0 * i as f32;
                drawing.add_atom("C".to_owned(), [1.5 * t.cos(), 1.5 * t.sin()], 0)
            })
            .collect();
        for i in 0..6 {
            let order = if i % 2 == 0 {
                BondOrder::Double
            } else {
                BondOrder::Single
            };
            drawing.add_bond(ids[i], ids[(i + 1) % 6], order);
        }
        Component::from_model("benzene", &generate(&drawing, ForceField::Mmff94))
    }

    /// A 2D scan of a stacked dimer: every point computed, the far stack nearly flat, and the
    /// contact minimum at a sensible separation.
    #[test]
    fn a_stack_rise_and_twist_scan_fills_its_grid() {
        let mut stack = Step::new_stack();
        if let Step::Stack(s) = &mut stack {
            s.n = 2;
        }
        let design = Design {
            components: vec![benzene()],
            steps: vec![stack],
            ..Default::default()
        };
        let rise = Param::Step {
            step: 0,
            field: StepField::StackRise,
        };
        let twist = Param::Step {
            step: 0,
            field: StepField::StackTwist,
        };
        let axes = [
            Axis {
                param: rise.clone(),
                start: 3.0,
                end: 6.0,
                points: 7,
            },
            Axis {
                param: twist.clone(),
                start: 0.0,
                end: 60.0,
                points: 5,
            },
        ];
        let source = Source::assembly(&design, vec![rise, twist]);
        let started = Instant::now();
        // UFF: van der Waals without the charges, whose quadrupole repulsion makes MMFF94's
        // face-to-face stack unbound.
        let mut run =
            Run::start(source, &axes, ForceField::Uff, Solvation::default()).expect("start");
        run.wait();
        eprintln!("{:?}", run.scan.energies);
        eprintln!("35 points of 24 atoms: {:?}", started.elapsed());
        assert_eq!(run.error, None);
        assert_eq!(run.scan.total(), 35);
        assert_eq!(run.scan.done(), 35);
        assert!(run.scan.energies.iter().all(|e| e.unwrap().is_finite()));
        let (min, _) = run.scan.minimum().unwrap();
        let rise_at_min = run.scan.values_at(min)[0];
        assert!(
            (3.0..=4.5).contains(&rise_at_min),
            "minimum at {rise_at_min} Å: {:?}",
            run.scan.energies
        );
        // At 6 Å the twist hardly matters.
        let far: Vec<f64> = (0..5)
            .map(|j| run.scan.energies[run.scan.index(6, j)].unwrap())
            .collect();
        let spread = far.iter().cloned().fold(f64::MIN, f64::max)
            - far.iter().cloned().fold(f64::MAX, f64::min);
        assert!(spread < 0.5, "{far:?}");
    }

    /// Timing of a larger assembly: a 40-layer stack of benzene (480 atoms), per point.
    #[test]
    fn a_larger_stack_is_scanned_by_moving_coordinates() {
        let mut stack = Step::new_stack();
        if let Step::Stack(s) = &mut stack {
            s.n = 40;
        }
        let design = Design {
            components: vec![benzene()],
            steps: vec![stack],
            ..Default::default()
        };
        let rise = Param::Step {
            step: 0,
            field: StepField::StackRise,
        };
        let axis = Axis {
            param: rise.clone(),
            start: 3.4,
            end: 4.0,
            points: 10,
        };
        let source = Source::assembly(&design, vec![rise]);
        // The moved structure keeps the reference's atoms: no re-parse per point.
        assert!(matches!(source.at(&[3.7]), Ok(Point::Coords(_))));
        let mut run =
            Run::start(source, &[axis], ForceField::Mmff94, Solvation::default()).expect("start");
        run.wait();
        let p = run.progress();
        eprintln!(
            "480 atoms: setup {:?}, 10 points in {:?}",
            p.setup,
            p.elapsed - p.setup.unwrap_or_default()
        );
        assert_eq!(run.scan.done(), 10);
        assert!(run.scan.energies.iter().all(|e| e.unwrap().is_finite()));
    }

    fn butane_dihedral_axis(points: usize) -> Axis {
        Axis {
            param: Param::Dihedral([0, 1, 2, 3]),
            start: -180.0,
            end: 180.0,
            points,
        }
    }

    /// The largest difference between each point's scanned values and those measured in its
    /// relaxed structure (degrees wrapped).
    fn worst_deviation(run: &Run) -> f64 {
        let params = run.source.params();
        (0..run.scan.total())
            .map(|i| {
                let coords = run.structure(i).expect("a relaxed structure");
                params
                    .iter()
                    .zip(run.scan.values_at(i))
                    .map(|(p, v)| {
                        let now = p.read_coords(coords).unwrap();
                        match p {
                            Param::Dihedral(_) => crate::three_d::geom::wrap_degrees(now - v),
                            _ => now - v,
                        }
                        .abs()
                    })
                    .fold(0.0, f64::max)
            })
            .fold(0.0, f64::max)
    }

    /// How closely the minimiser settles on a minimum (kcal/mol). At
    /// anti the rigid structure is the model itself, minimised in several rounds as it was
    /// generated; even an unrestrained minimisation from the relaxed scan's anti structure
    /// stops ~0.002 kcal/mol (MMFF94) above it.
    const CONVERGED_WITHIN: f64 = 0.005;

    /// The butane torsion relaxed: at every point the dihedral stays at its value while the
    /// rest minimises, so the energy is at most the rigid scan's at the same point (the
    /// anti minimum is the same structure, the eclipsed barriers come down).
    #[test]
    fn a_relaxed_butane_torsion_scan_holds_the_dihedral_and_lies_below_the_rigid_one() {
        for force_field in [ForceField::Mmff94, ForceField::Uff] {
            let model = butane(force_field);
            let axis = butane_dihedral_axis(13);
            let params = vec![axis.param.clone()];
            let mut rigid = Run::start(
                Source::model(&model, None, params.clone()),
                std::slice::from_ref(&axis),
                force_field,
                Solvation::default(),
            )
            .expect("rigid");
            rigid.wait();
            let started = Instant::now();
            let mut relaxed = Run::start_relaxed(
                Source::model(&model, None, params),
                std::slice::from_ref(&axis),
                force_field,
                Solvation::default(),
                Relax::new(Vec::new()),
            )
            .expect("relaxed");
            relaxed.wait();
            let elapsed = started.elapsed();
            assert_eq!(relaxed.error, None);

            assert!(relaxed.scan.relaxed && !rigid.scan.relaxed);
            assert_eq!(relaxed.scan.done(), 13);
            assert!(rigid.scan.unconverged.iter().all(|u| !u));
            let deviation = worst_deviation(&relaxed);
            assert!(
                deviation < 0.5,
                "{force_field}: dihedral off by {deviation}°"
            );
            eprintln!("{force_field}: 13 relaxed points in {elapsed:?}, worst {deviation:.4}°");
            eprintln!(
                "{force_field} ({}) dihedral | rigid | relaxed",
                relaxed.scan.unit
            );
            for i in 0..13 {
                let (r, x) = (
                    rigid.scan.energies[i].unwrap(),
                    relaxed.scan.energies[i].unwrap(),
                );
                eprintln!(
                    "{:>6.0} | {r:>9.3} | {x:>9.3}{}",
                    relaxed.scan.values_at(i)[0],
                    if relaxed.scan.is_unconverged(i) {
                        " (unconverged)"
                    } else {
                        ""
                    }
                );
                assert!(x.is_finite(), "{force_field}: point {i} failed");
                assert!(
                    x <= r + CONVERGED_WITHIN,
                    "{force_field}: point {i}: relaxed {x} above rigid {r}"
                );
            }
            assert!(
                (0..13).all(|i| !relaxed.scan.is_unconverged(i)),
                "{force_field}: butane converges within the budget"
            );
            // The eclipsed barrier (syn, 0°) comes down when the angles may open.
            let syn = 6;
            assert!(
                relaxed.scan.energies[syn].unwrap() < rigid.scan.energies[syn].unwrap() - 0.5,
                "{force_field}: syn not relaxed"
            );
        }
    }

    /// A 2D relaxed scan holds both parameters at every point.
    #[test]
    fn a_2d_relaxed_scan_holds_both_parameters() {
        let model = butane(ForceField::Mmff94);
        let axes = [
            Axis {
                param: Param::Bond([1, 2]),
                start: 1.45,
                end: 1.65,
                points: 3,
            },
            butane_dihedral_axis(4),
        ];
        let params: Vec<Param> = axes.iter().map(|a| a.param.clone()).collect();
        let mut run = Run::start_relaxed(
            Source::model(&model, None, params),
            &axes,
            ForceField::Mmff94,
            Solvation::default(),
            Relax::new(Vec::new()),
        )
        .expect("start");
        run.wait();
        assert_eq!(run.error, None);
        assert_eq!(run.scan.done(), 12);
        assert!(run.scan.energies.iter().all(|e| e.unwrap().is_finite()));
        let deviation = worst_deviation(&run);
        assert!(deviation < 0.5, "off by {deviation}");
        // The bond length is held to a hundredth of an ångström.
        for i in 0..12 {
            let held = Param::Bond([1, 2])
                .read_coords(run.structure(i).unwrap())
                .unwrap();
            let want = run.scan.values_at(i)[0];
            assert!((held - want).abs() < 0.01, "point {i}: {held} for {want}");
        }
    }

    /// A scan in water, rigid or relaxed, gives each point the energy of its structure under
    /// MMFF94 with the charges screened by water — not the vacuum's — and its CSV says so.
    #[test]
    fn a_scan_in_water_matches_single_points_in_water() {
        let water = Solvation {
            solvent: crate::three_d::Solvent::Water,
            distance_dependent: false,
        };
        let model = crate::three_d::model_from_molfile(
            include_str!("../../tests/data/optimize/sodium_acetate_mmff94.mol"),
            ForceField::Mmff94,
        );
        // The carboxylate's C–O⁻ bond, next to the sodium.
        let axis = Axis {
            param: Param::Bond([2, 4]),
            start: 1.24,
            end: 1.34,
            points: 3,
        };
        let source = Source::model(&model, None, vec![axis.param.clone()]);
        let reference = source.reference().unwrap();
        let single_point = |coords: &[Vec3], solvation| {
            let text = edit::molfile_with_coords(&reference.molfile, coords).unwrap();
            Evaluator::new(&text, ForceField::Mmff94, solvation)
                .unwrap()
                .energy(coords)
        };
        let axes = std::slice::from_ref(&axis);
        let mut rigid = Run::start(source.clone(), axes, ForceField::Mmff94, water).unwrap();
        let mut relaxed = Run::start_relaxed(
            source.clone(),
            axes,
            ForceField::Mmff94,
            water,
            Relax::new(Vec::new()),
        )
        .unwrap();
        rigid.wait();
        relaxed.wait();
        for run in [&rigid, &relaxed] {
            assert_eq!(run.error, None);
            assert_eq!(run.scan.done(), 3);
            assert_eq!(run.scan.solvation, water);
            for i in 0..3 {
                let coords = match run.structure(i) {
                    Some(coords) => coords.to_vec(),
                    None => {
                        let Ok(Point::Coords(coords)) = source.at(&run.scan.values_at(i)) else {
                            panic!("point {i}")
                        };
                        coords
                    }
                };
                let scanned = run.scan.energies[i].unwrap();
                let in_water = single_point(&coords, water);
                let in_vacuum = single_point(&coords, Solvation::default());
                assert!(
                    (scanned - in_water).abs() <= 1e-6 * in_water.abs().max(1.0),
                    "point {i}: scanned {scanned}, in water {in_water}"
                );
                assert!(
                    (in_water - in_vacuum).abs() > 1.0,
                    "point {i}: in water {in_water}, in a vacuum {in_vacuum}"
                );
            }
            let csv = run.scan.to_csv();
            assert!(
                csv.lines()
                    .next()
                    .unwrap()
                    .contains("\"E MMFF94/water (ε 78.4) (kcal/mol)\""),
                "{csv}"
            );
        }
        assert!(
            relaxed.structure(0).is_some(),
            "a relaxed scan keeps its structures"
        );
    }

    /// A three-parameter scan of butane: every point's energy is that of the structure with
    /// the three values set, computed afresh (a new force-field setup per point), and the
    /// points come in grid order.
    #[test]
    fn a_3d_scan_matches_single_points_computed_directly() {
        let force_field = ForceField::Mmff94;
        let model = butane(force_field);
        let axes = [
            Axis {
                param: Param::Bond([0, 1]),
                start: 1.45,
                end: 1.6,
                points: 2,
            },
            Axis {
                param: Param::Angle([0, 1, 2]),
                start: 105.0,
                end: 115.0,
                points: 3,
            },
            butane_dihedral_axis(4),
        ];
        let params: Vec<Param> = axes.iter().map(|a| a.param.clone()).collect();
        let source = Source::model(&model, None, params);
        let mut run =
            Run::start(source.clone(), &axes, force_field, Solvation::default()).expect("start");
        run.wait();
        assert_eq!(run.error, None);

        assert_eq!(run.scan.axes.len(), 3);
        assert_eq!(run.scan.total(), 24);
        assert_eq!(run.scan.done(), 24);
        let reference = source.reference().unwrap();
        for i in 0..24 {
            let values = run.scan.values_at(i);
            let [a, b, c] = run.scan.indices_at(i)[..] else {
                panic!()
            };
            assert_eq!(
                values,
                [
                    axes[0].values()[a],
                    axes[1].values()[b],
                    axes[2].values()[c]
                ]
            );
            let Ok(Point::Coords(coords)) = source.at(&values) else {
                panic!("point {i}")
            };
            for (p, v) in source.params().iter().zip(&values) {
                let now = p.read_coords(&coords).unwrap();
                let off = match p {
                    Param::Dihedral(_) => crate::three_d::geom::wrap_degrees(now - v),
                    _ => now - v,
                };
                assert!(off.abs() < 1e-6, "point {i}: {p:?} at {now}, not {v}");
            }
            let text = edit::molfile_with_coords(&reference.molfile, &coords).unwrap();
            let direct = Evaluator::new(&text, force_field, Solvation::default())
                .unwrap()
                .energy(&coords);
            let scanned = run.scan.energies[i].unwrap();
            assert!(direct.is_finite(), "point {i}");
            assert!(
                (scanned - direct).abs() <= 1e-6 * direct.abs().max(1.0),
                "point {i} at {values:?}: scanned {scanned}, direct {direct}"
            );
        }
    }

    /// A three-parameter relaxed scan holds all three at every point, each starting from a
    /// neighbouring point's minimised structure.
    #[test]
    fn a_3d_relaxed_scan_holds_all_three_parameters() {
        let model = butane(ForceField::Mmff94);
        let bond = |atoms| Axis {
            param: Param::Bond(atoms),
            start: 1.48,
            end: 1.58,
            points: 2,
        };
        let axes = [bond([0, 1]), bond([2, 3]), butane_dihedral_axis(3)];
        let params: Vec<Param> = axes.iter().map(|a| a.param.clone()).collect();
        let mut run = Run::start_relaxed(
            Source::model(&model, None, params),
            &axes,
            ForceField::Mmff94,
            Solvation::default(),
            Relax::new(Vec::new()),
        )
        .expect("start");
        run.wait();
        assert_eq!(run.error, None);
        assert_eq!(run.scan.done(), 12);
        assert!(run.scan.energies.iter().all(|e| e.unwrap().is_finite()));
        let deviation = worst_deviation(&run);
        assert!(deviation < 0.5, "off by {deviation}");
        for i in 0..12 {
            let coords = run.structure(i).unwrap();
            let values = run.scan.values_at(i);
            for (k, atoms) in [[0, 1], [2, 3]].into_iter().enumerate() {
                let held = Param::Bond(atoms).read_coords(coords).unwrap();
                assert!(
                    (held - values[k]).abs() < 0.01,
                    "point {i}: {held} for {}",
                    values[k]
                );
            }
        }
    }

    /// The restraints set in the 3D view hold at every point too: a fixed atom stays put.
    #[test]
    fn a_relaxed_scan_keeps_the_restraints_of_the_3d_view() {
        let model = butane(ForceField::Uff);
        let axis = butane_dihedral_axis(7);
        // Atom 0 is the anchor (the dihedral turns the other side) and fixed while relaxing.
        let fixed = model.atoms[0].pos;
        let mut run = Run::start_relaxed(
            Source::model(&model, Some(0), vec![axis.param.clone()]),
            std::slice::from_ref(&axis),
            ForceField::Uff,
            Solvation::default(),
            Relax::new(vec![
                Constraint::Fix(0),
                // Over the scanned atoms: gives way to the scanned value.
                Constraint::Torsion([3, 2, 1, 0], 60.0),
            ]),
        )
        .expect("start");
        run.wait();
        assert_eq!(run.scan.done(), 7);
        for i in 0..7 {
            let at = run.structure(i).unwrap()[0];
            assert!(
                crate::three_d::geom::distance(at, fixed) < 1e-3,
                "point {i}: the fixed atom moved to {at:?}"
            );
        }
        let deviation = worst_deviation(&run);
        assert!(deviation < 0.5, "off by {deviation}°");
    }

    /// Fixed atoms on the side that setting the parameter would move (the smaller side, or the
    /// anchor's other side) stay where they were at the scan's start at every point, several
    /// of them, with or without an anchor elsewhere, and the scanned value is still held.
    #[test]
    fn fixed_atoms_on_the_moving_side_stay_put_through_a_relaxed_scan() {
        let model = butane(ForceField::Uff);
        let graph = edit::graph(&model);
        let start = edit::coords(&model);
        // A hydrogen on C4 (atom 3), the end the C3–C4 bond and the dihedral would move.
        let h4 = graph
            .neighbors(3)
            .iter()
            .copied()
            .find(|&n| model.atoms[n].element == "H")
            .expect("a hydrogen on C4");
        let bond = Axis {
            param: Param::Bond([2, 3]),
            start: 1.45,
            end: 1.65,
            points: 3,
        };
        for (anchor, fixed, axis) in [
            // The review's case: the anchor on the other end.
            (Some(0), vec![3], bond.clone()),
            (None, vec![3, h4], bond),
            (None, vec![h4], butane_dihedral_axis(5)),
            (Some(1), vec![3, h4], butane_dihedral_axis(5)),
        ] {
            let mut run = Run::start_relaxed(
                Source::model(&model, anchor, vec![axis.param.clone()]),
                std::slice::from_ref(&axis),
                ForceField::Uff,
                Solvation::default(),
                Relax::new(fixed.iter().map(|&a| Constraint::Fix(a)).collect()),
            )
            .expect("start");
            run.wait();
            assert_eq!(run.error, None);
            assert_eq!(run.scan.done(), axis.points);
            for i in 0..axis.points {
                assert!(
                    run.scan.energies[i].unwrap().is_finite(),
                    "point {i} failed"
                );
                let coords = run.structure(i).unwrap();
                for &a in &fixed {
                    let moved = crate::three_d::geom::distance(coords[a], start[a]);
                    assert!(
                        moved < 1e-6,
                        "{anchor:?} {fixed:?} point {i}: fixed atom {a} moved {moved} Å"
                    );
                }
            }
            let deviation = worst_deviation(&run);
            assert!(deviation < 0.5, "{anchor:?} {fixed:?}: off by {deviation}");
        }
    }

    /// A point whose minimisation runs out of steps still moving keeps its energy but is
    /// marked unconverged, unlike a failed one.
    #[test]
    fn points_out_of_minimiser_steps_are_marked_unconverged() {
        // OpenBabel's minimum, not the force field's: no point starts at its minimum.
        let model = model_from_molfile(
            include_str!("../../tests/data/optimize/butane_uff.mol"),
            ForceField::Uff,
        );
        let axis = butane_dihedral_axis(5);
        let relax = Relax {
            constraints: Vec::new(),
            steps: 2,
        };
        let mut run = Run::start_relaxed(
            Source::model(&model, None, vec![axis.param.clone()]),
            std::slice::from_ref(&axis),
            ForceField::Uff,
            Solvation::default(),
            relax,
        )
        .expect("start");
        run.wait();
        assert_eq!(run.scan.done(), 5);
        for i in 0..5 {
            assert!(run.scan.energies[i].unwrap().is_finite(), "point {i}");
            assert!(run.scan.is_unconverged(i), "point {i}");
        }
        let csv = run.scan.to_csv();
        assert!(
            csv.lines().next().unwrap().ends_with(",\"converged\""),
            "{csv}"
        );
        assert!(csv.lines().skip(1).all(|l| l.ends_with(",false")), "{csv}");
    }

    /// 4-heptyl-4'-propoxybiphenyl, C22H30O: 53 atoms, a biphenyl with seven carbons of chain on
    /// one ring and a propoxy on the other, as Generate built it under MMFF94s once — fixed, so
    /// every run scans from the same structure. Atoms 16, 19, 20 and 21 are the propoxy's
    /// C(ring)–O–C–C.
    const HEPTYL_PROPOXY_BIPHENYL: &str =
        include_str!("../../tests/data/heptyl_propoxy_biphenyl_3d.mol");

    use crate::three_d::model_from_molfile;

    /// The energy `coords` reach minimised further, for twenty times the iterations a point
    /// has, holding `dihedral` at `degrees` as a scan does.
    fn minimised_further(
        reference: &str,
        coords: &[Vec3],
        force_field: ForceField,
        dihedral: [usize; 4],
        degrees: f64,
    ) -> f64 {
        let mol = crate::three_d::read_molfile(reference).expect("molfile");
        let held = [Constraint::Torsion(dihedral, degrees)];
        let steps = 20 * crate::three_d::RESTRAINED_OPTIMIZE_STEPS;
        match crate::three_d::relax(
            &mol,
            coords,
            force_field,
            Solvation::default(),
            &held,
            &[],
            steps,
            None,
        ) {
            Ok(crate::three_d::Relaxed::Done { energy, .. }) => energy,
            other => panic!("not minimised: {other:?}"),
        }
    }

    /// The case reported: a 37-point relaxed scan of a dihedral of a 53-atom molecule with
    /// several rotors, under MMFF94s. Under OpenBabel's minimisers 15 of the 37 points once
    /// ended unconverged, up to 2.9 kcal/mol above their minima, and E(180°) 0.87 above
    /// E(−180°); and BFGS stopping on RDKit's convergence test left one 0.66 above (see
    /// `three_d::engine::relax`). Every point converges at its restrained minimum (the same
    /// minimisation given twenty times the steps gets no lower), so the curve is periodic.
    #[test]
    fn a_relaxed_scan_of_a_flexible_molecule_converges_at_every_point() {
        let force_field = ForceField::Mmff94s;
        let model = model_from_molfile(HEPTYL_PROPOXY_BIPHENYL, force_field);
        assert_eq!(model.atoms.len(), 53);
        let dihedral = [16, 19, 20, 21];
        let axis = Axis {
            param: Param::Dihedral(dihedral),
            start: -180.0,
            end: 180.0,
            points: 37,
        };
        let started = Instant::now();
        let mut run = Run::start_relaxed(
            Source::model(&model, None, vec![axis.param.clone()]),
            std::slice::from_ref(&axis),
            force_field,
            Solvation::default(),
            Relax::new(Vec::new()),
        )
        .expect("start");
        run.wait();
        eprintln!("37 relaxed points in {:?}", started.elapsed());
        assert_eq!(run.error, None);
        assert_eq!(run.scan.done(), 37);
        let energies: Vec<f64> = run.scan.energies.iter().map(|e| e.unwrap()).collect();
        let unconverged: Vec<usize> = (0..37).filter(|&i| run.scan.is_unconverged(i)).collect();
        for (i, e) in energies.iter().enumerate() {
            let further = minimised_further(
                HEPTYL_PROPOXY_BIPHENYL,
                run.structure(i).unwrap(),
                force_field,
                dihedral,
                run.scan.values_at(i)[0],
            );
            eprintln!(
                "{:>5.0}° {e:>9.4} (further {further:>9.4}){}",
                run.scan.values_at(i)[0],
                if unconverged.contains(&i) { " U" } else { "" }
            );
            assert!(
                e - further < 0.01,
                "point {i}: {e}, minimised further to {further}"
            );
        }
        assert!(unconverged.is_empty(), "unconverged: {unconverged:?}");
        assert!(worst_deviation(&run) < 0.5, "a dihedral not held");
        // −180° and 180° are one structure.
        let (first, last) = (energies[0], energies[36]);
        assert!(
            (first - last).abs() < 0.01,
            "E(-180) {first}, E(180) {last}"
        );
        // The slope is not checked: every point is at its restrained minimum (above), but the
        // branch a point relaxes onto — whether another rotor has turned — depends on the
        // structures it starts from, and between -80° and -70° the propoxy's chain turns.
    }

    /// Cancelling a relaxed scan stops it part-way through, also inside a point's minimisation.
    #[test]
    fn a_relaxed_scan_can_be_cancelled() {
        let model = butane(ForceField::Mmff94);
        let axis = butane_dihedral_axis(MAX_POINTS);
        let mut run = Run::start_relaxed(
            Source::model(&model, None, vec![axis.param.clone()]),
            std::slice::from_ref(&axis),
            ForceField::Mmff94,
            Solvation::default(),
            Relax::new(Vec::new()),
        )
        .expect("start");
        while run.scan.done() < 1 && run.is_running() {
            run.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
        run.cancel();
        run.wait();
        assert!(run.was_cancelled());
        let done = run.scan.done();
        assert!((1..MAX_POINTS).contains(&done), "{done}");
        assert!(run.scan.energies[..done].iter().all(Option::is_some));
        assert!(run.scan.energies[done..].iter().all(Option::is_none));
        assert!((0..done).all(|i| run.structure(i).is_some()));

        // Within a point: a raised flag stops the minimiser before its budget is spent.
        let source = Source::model(&model, None, vec![axis.param.clone()]);
        let reference = source.reference().unwrap();
        let mut evaluator =
            Evaluator::new(&reference.molfile, ForceField::Mmff94, Solvation::default()).unwrap();
        let cancel = AtomicBool::new(true);
        let relaxed = evaluator.relax(&reference.coords, &[], OPTIMIZE_STEPS, &cancel);
        assert_eq!(relaxed, Relaxation::Cancelled);
    }

    /// A flag raised from another thread while a point minimises stops it at the next
    /// segment, long before the point would have finished.
    #[test]
    fn a_relaxed_point_can_be_cancelled_part_way() {
        // ~100 atoms: a point takes a second or more (see `relaxed_point_timing`), one
        // segment tens of milliseconds.
        let model = alkane(33, ForceField::Uff);
        let param = Param::Dihedral([0, 1, 2, 3]);
        let source = Source::model(&model, None, vec![param.clone()]);
        let reference = source.reference().unwrap();
        let mut evaluator =
            Evaluator::new(&reference.molfile, ForceField::Uff, Solvation::default()).unwrap();
        let Ok(Point::Coords(syn)) = source.at(&[0.0]) else {
            panic!("syn")
        };
        let held = [param.restraint(0.0).unwrap()];
        let never = AtomicBool::new(false);
        let started = Instant::now();
        let whole = evaluator.relax(&syn, &held, OPTIMIZE_STEPS, &never);
        let whole_took = started.elapsed();
        assert!(matches!(whole, Relaxation::Done { .. }), "{whole:?}");

        let cancel = Arc::new(AtomicBool::new(false));
        let raise = {
            let cancel = cancel.clone();
            let after = whole_took / 10;
            std::thread::spawn(move || {
                std::thread::sleep(after);
                cancel.store(true, Ordering::Relaxed);
            })
        };
        let started = Instant::now();
        let relaxed = evaluator.relax(&syn, &held, OPTIMIZE_STEPS, &cancel);
        let took = started.elapsed();
        raise.join().unwrap();
        assert_eq!(
            relaxed,
            Relaxation::Cancelled,
            "after {took:?} of {whole_took:?}"
        );
        assert!(
            took < whole_took / 2,
            "cancelled after {took:?}, the whole point takes {whole_took:?}"
        );
    }

    fn stack_rise() -> Param {
        Param::Step {
            step: 0,
            field: StepField::StackRise,
        }
    }

    /// `n` copies of `component` stacked, 3.5 Å apart and untwisted.
    fn stack_of(component: Component, n: u32) -> Design {
        let mut stack = Step::new_stack();
        if let Step::Stack(s) = &mut stack {
            s.n = n;
        }
        Design {
            components: vec![component],
            steps: vec![stack],
            ..Default::default()
        }
    }

    /// `component` moved so that its centroid is at the origin.
    fn centred(mut component: Component) -> Component {
        let points: Vec<Vec3> = component.atoms.iter().map(|a| a.pos).collect();
        let centre = centroid(&points);
        for a in &mut component.atoms {
            a.pos = math::sub(a.pos, centre);
        }
        component
    }

    /// Two stacked benzenes at z = 0 and 3.5 in a P-1 cell `reps` cells long in a: the
    /// inversion copy of the upper one is at c − 3.5, the same molecule when c = 7 (the cell
    /// then holds two molecules, else three).
    fn inverted_stack(reps: u32, c: f64) -> Design {
        let mut lattice = Step::new_lattice();
        if let Step::Lattice(l) = &mut lattice {
            l.symops = crate::assembly::symop::PRESETS[1].symops();
            l.reps = [reps, 1, 1];
            l.cell.c = c;
        }
        let mut design = stack_of(centred(benzene()), 2);
        design.steps.push(lattice);
        design
    }

    fn cell_c() -> Param {
        Param::Step {
            step: 1,
            field: StepField::CellC,
        }
    }

    /// `points` less their centroid.
    fn about_centroid(points: &[Vec3]) -> Vec<Vec3> {
        let c = centroid(points);
        points.iter().map(|&p| math::sub(p, c)).collect()
    }

    /// The rotation fitting `now` (a molecule's atoms) best onto `want` (the same atoms), both
    /// about their centroids: the molecule's orientation against `want`'s frame.
    fn orientation(now: &[Vec3], want: &[Vec3]) -> math::Mat3 {
        math::fit_rotation(&about_centroid(now), &about_centroid(want))
    }

    /// Every point of a relaxed assembly scan has its minimised structure, and in it every
    /// molecule is where the design at the point's values places it: the centroid of all its
    /// atoms on the rigid molecule's, and turned against it by no rotation (its best fit); and
    /// — a check of that fit not by it — the Eckart condition: Σ (t − t̄) × (x − x̄) = 0.
    fn assert_molecules_held(run: &Run) {
        for i in 0..run.scan.total() {
            let coords = run.structure(i).expect("a relaxed structure");
            let placed = run.source.placed_at(&run.scan.values_at(i)).unwrap();
            let rigid = placed.rigid();
            assert_eq!(coords.len(), rigid.len(), "point {i}");
            for atoms in placed.molecules() {
                let (now, want) = (&coords[atoms.clone()], &rigid[atoms.clone()]);
                let off = math::distance(centroid(now), centroid(want));
                assert!(off < 1e-6, "point {i}, {atoms:?}: centroid {off} Å off");
                let rot = orientation(now, want);
                assert!(
                    math::Rigid::rotation(rot).approx_eq(&math::Rigid::IDENTITY, 1e-6),
                    "point {i}, {atoms:?}: turned {rot:?}"
                );
                let eckart = about_centroid(want)
                    .iter()
                    .zip(&about_centroid(now))
                    .fold([0.0; 3], |s, (&t, &x)| math::add(s, math::cross(t, x)));
                assert!(
                    math::norm(eckart) < 1e-6,
                    "point {i}, {atoms:?}: {eckart:?}"
                );
            }
        }
    }

    /// A relaxed and a rigid scan of `source` over `axis` under `force_field`, both finished.
    fn relaxed_and_rigid(source: &Source, axis: &Axis, force_field: ForceField) -> (Run, Run) {
        let axes = std::slice::from_ref(axis);
        let mut rigid =
            Run::start(source.clone(), axes, force_field, Solvation::default()).expect("rigid");
        rigid.wait();
        let mut relaxed = Run::start_relaxed(
            source.clone(),
            axes,
            force_field,
            Solvation::default(),
            Relax::new(vec![]),
        )
        .expect("relaxed");
        relaxed.wait();
        assert_eq!(relaxed.error, None);
        assert!(relaxed.scan.relaxed && !rigid.scan.relaxed);
        assert_eq!(relaxed.scan.done(), axis.points);
        (relaxed, rigid)
    }

    /// A relaxed scan of a dimer's slip holds B's whole pose in A's frame, the scanned slip
    /// and the rest, while the two molecules' shapes relax below the rigid scan's energies;
    /// mixed with a bond it is refused. The parameter is saved and read back as it was.
    #[test]
    fn a_relaxed_dimer_scan_holds_bs_pose() {
        let monomer = crate::dimer::tests::molecule("acetic_acid", ForceField::Uff);
        let settings = crate::dimer::Settings {
            mode: crate::dimer::Mode::Rigid,
            trials: 2,
            hops: 1,
            force_field: ForceField::Uff,
            ..Default::default()
        };
        let mut search = crate::dimer::Run::start(&monomer, settings, &[], &[]).unwrap();
        search.wait();
        let model = search.model_of(&search.dimers[0]);
        let parts = crate::dimer::parts_of(&model, false).expect("two molecules");
        let slip = Param::Dimer {
            parts: parts.clone(),
            field: crate::scan::DimerField::SlipX,
        };
        let json = serde_json::to_string(&slip).unwrap();
        assert_eq!(serde_json::from_str::<Param>(&json).unwrap(), slip);

        let coords = crate::three_d::edit::coords(&model);
        let now = slip.read_coords(&coords).unwrap();
        let axis = Axis {
            param: slip.clone(),
            start: now - 1.0,
            end: now + 1.0,
            points: 3,
        };
        let source = Source::model(&model, None, vec![slip.clone()]);
        let (relaxed, rigid) = relaxed_and_rigid(&source, &axis, ForceField::Uff);
        assert!(worst_deviation(&relaxed) < 1e-6, "the slip is held");
        let distance = Param::Dimer {
            parts,
            field: crate::scan::DimerField::Distance,
        };
        for i in 0..3 {
            let held = distance.read_coords(rigid.structure(i).unwrap_or(&coords));
            let relaxed_at = distance.read_coords(relaxed.structure(i).unwrap()).unwrap();
            if let Some(held) = held {
                assert!((relaxed_at - held).abs() < 0.05, "{relaxed_at} vs {held}");
            }
            assert!(
                relaxed.scan.energies[i].unwrap() <= rigid.scan.energies[i].unwrap() + 0.01,
                "point {i}"
            );
        }

        let mixed = [
            axis.clone(),
            Axis {
                param: Param::Bond([0, 1]),
                start: 1.2,
                end: 1.4,
                points: 2,
            },
        ];
        let Err(message) = Run::start_relaxed(
            Source::model(
                &model,
                None,
                mixed.iter().map(|a| a.param.clone()).collect(),
            ),
            &mixed,
            ForceField::Uff,
            Solvation::default(),
            Relax::new(vec![]),
        ) else {
            panic!("a dimer's coordinate with a bond");
        };
        assert!(!message.is_empty());

        // The 3D view's restraints hold: A's fixed atom stays, a distance within A keeps its
        // length, and the energy is the molecules' own. B fixed is refused.
        let n = monomer.atoms.len();
        let (c, o) = (1, 2);
        let length = crate::three_d::geom::distance(coords[c], coords[o]) + 0.05;
        let constraints = vec![Constraint::Fix(0), Constraint::Distance([c, o], length)];
        let axes = [axis.clone()];
        let mut run = Run::start_relaxed(
            Source::model(&model, None, vec![slip.clone()]),
            &axes,
            ForceField::Uff,
            Solvation::default(),
            Relax::new(constraints),
        )
        .expect("relaxed under restraints");
        run.wait();
        assert_eq!(run.error, None);
        for i in 0..3 {
            let at = run.structure(i).unwrap();
            assert!(crate::three_d::geom::distance(at[0], coords[0]) < 1e-9);
            let held = crate::three_d::geom::distance(at[c], at[o]);
            assert!((held - length).abs() < 0.01, "{held} vs {length}");
            let mut plain = super::super::energy::Evaluator::new(
                &model.molfile,
                ForceField::Uff,
                Solvation::default(),
            )
            .unwrap();
            let energy = plain.energy(at);
            assert!((energy - run.scan.energies[i].unwrap()).abs() < 1e-6);
        }
        let Err(message) = Run::start_relaxed(
            Source::model(&model, None, vec![slip.clone()]),
            &axes,
            ForceField::Uff,
            Solvation::default(),
            Relax::new(vec![Constraint::Fix(n)]),
        ) else {
            panic!("B fixed");
        };
        assert_eq!(message, t!("dimer.window.fixed_moving"));
    }

    /// Every relaxed point's energy is at most the rigid one's at the same point; and how much
    /// the most relaxing lowered one.
    fn assert_relaxed_below_rigid(relaxed: &Run, rigid: &Run) -> f64 {
        let mut most = 0.0f64;
        for i in 0..relaxed.scan.total() {
            let (r, x) = (
                rigid.scan.energies[i].unwrap(),
                relaxed.scan.energies[i].unwrap(),
            );
            eprintln!(
                "{:?} | rigid {r:>10.3} | relaxed {x:>10.3}",
                relaxed.scan.values_at(i)
            );
            assert!(x.is_finite() && r.is_finite(), "point {i}: {r} {x}");
            assert!(
                x <= r + CONVERGED_WITHIN,
                "point {i}: relaxed {x} above rigid {r}"
            );
            most = most.max(r - x);
        }
        most
    }

    /// A relaxed scan of a stacked benzene dimer's rise: at every point both molecules keep
    /// the places the rise gives them — the centroid of one exactly `rise` above the other's —
    /// while their shapes relax (MMFF94's benzene, under UFF), so every energy is at most the
    /// rigid scan's.
    #[test]
    fn a_relaxed_stack_scan_holds_the_rise_and_lies_below_the_rigid_one() {
        let source = Source::assembly(&stack_of(benzene(), 2), vec![stack_rise()]);
        let axis = Axis {
            param: stack_rise(),
            start: 3.2,
            end: 4.4,
            points: 4,
        };
        let (relaxed, rigid) = relaxed_and_rigid(&source, &axis, ForceField::Uff);
        assert_molecules_held(&relaxed);
        for i in 0..4 {
            let coords = relaxed.structure(i).unwrap();
            let rise = relaxed.scan.values_at(i)[0];
            let step = math::sub(centroid(&coords[12..]), centroid(&coords[..12]));
            let off = math::distance(step, [0.0, 0.0, rise]);
            assert!(
                off < 1e-6,
                "point {i}: the copies {step:?} apart, not {rise}"
            );
        }
        let lowered = assert_relaxed_below_rigid(&relaxed, &rigid);
        assert!(lowered > 0.1, "relaxing lowered no point: {lowered}");
        assert!(
            (0..4).all(|i| !relaxed.scan.is_unconverged(i)),
            "a dimer converges within the budget"
        );
    }

    /// A cell constant and a hand-placed molecule's position, relaxed: at every point the
    /// copies' centroids are one cell apart, and the molecule's pose read back from its relaxed
    /// atoms — the centroid of them all, and their best-fitting turn from its component's
    /// atoms — is the scanned one.
    #[test]
    fn relaxed_scans_hold_cell_constants_and_hand_placed_poses() {
        let mut lattice = Step::new_lattice();
        if let Step::Lattice(l) = &mut lattice {
            l.reps = [2, 1, 1];
        }
        let design = Design {
            components: vec![benzene()],
            steps: vec![lattice],
            ..Default::default()
        };
        let a = Param::Step {
            step: 0,
            field: StepField::CellA,
        };
        let axis = Axis {
            param: a.clone(),
            start: 7.0,
            end: 8.0,
            points: 3,
        };
        let source = Source::assembly(&design, vec![a]);
        let (relaxed, rigid) = relaxed_and_rigid(&source, &axis, ForceField::Uff);
        assert_molecules_held(&relaxed);
        for i in 0..3 {
            let coords = relaxed.structure(i).unwrap();
            let a = relaxed.scan.values_at(i)[0];
            let step = math::sub(centroid(&coords[12..]), centroid(&coords[..12]));
            let off = math::distance(step, [a, 0.0, 0.0]);
            assert!(off < 1e-6, "point {i}: {step:?} apart, not {a}");
        }
        assert!(assert_relaxed_below_rigid(&relaxed, &rigid) > 0.1);

        // A benzene placed by hand above the base one, tilted, scanned along z.
        let component = benzene();
        let local = crate::assembly::place::local_positions(&component);
        let tilt = [10.0, 20.0, 30.0];
        let pose = crate::assembly::place::Pose {
            position: [0.0, 0.0, 3.8],
            euler_deg: tilt,
        };
        let design = Design {
            components: vec![component.clone()],
            steps: Vec::new(),
            manual: vec![Instance {
                component: 0,
                transform: crate::assembly::place::transform_of(&pose, centroid(&local)),
            }],
            ..Default::default()
        };
        let z = Param::Pose {
            index: 0,
            field: PoseField::Position(2),
        };
        let axis = Axis {
            param: z.clone(),
            start: 3.6,
            end: 4.6,
            points: 3,
        };
        let source = Source::assembly(&design, vec![z]);
        let (relaxed, rigid) = relaxed_and_rigid(&source, &axis, ForceField::Uff);
        assert_molecules_held(&relaxed);
        let n = local.len();
        for i in 0..3 {
            let coords = relaxed.structure(i).unwrap();
            let mine = &coords[n..];
            assert!(
                mine.iter().zip(&local).any(|(p, q)| {
                    let (p, q) = (
                        math::sub(*p, centroid(mine)),
                        math::sub(*q, centroid(&local)),
                    );
                    (math::norm(p) - math::norm(q)).abs() > 1e-4
                }),
                "point {i}: its shape relaxed"
            );
            let want = relaxed.scan.values_at(i)[0];
            let at = centroid(mine);
            let off = math::distance(at, [0.0, 0.0, want]);
            assert!(off < 1e-6, "point {i}: at {at:?}, not z = {want}");
            let turned = orientation(&local, mine);
            assert!(
                math::Rigid::rotation(turned)
                    .approx_eq(&math::Rigid::rotation(math::euler_xyz(tilt)), 1e-6),
                "point {i}: turned {turned:?}"
            );
        }
        assert!(assert_relaxed_below_rigid(&relaxed, &rigid) > 0.1);
    }

    /// An asymmetric, flexible molecule (1-chlorobutan-2-ol, MMFF94's) and a water drawn far
    /// from its force-field shape (O–H 1.10 Å, H–O–H 120°) placed by hand above it, the water's
    /// distance scanned under UFF: every molecule's centroid and orientation stay where the
    /// design puts them, while the water's bonds and angle relax towards UFF's and the other
    /// molecule's shape relaxes too.
    #[test]
    fn a_relaxed_scan_holds_centroids_and_orientations_and_relaxes_the_shapes() {
        let mut drawing = chembuider_rs::Molecule::default();
        let c1 = drawing.add_atom("Cl".to_owned(), [0.0, 0.0], 0);
        let c2 = drawing.add_atom("C".to_owned(), [1.3, 0.75], 0);
        let c3 = drawing.add_atom("C".to_owned(), [2.6, 0.0], 0);
        let c4 = drawing.add_atom("C".to_owned(), [3.9, 0.75], 0);
        let o = drawing.add_atom("O".to_owned(), [2.6, -1.5], 0);
        for (a, b) in [(c1, c2), (c2, c3), (c3, c4), (c3, o)] {
            drawing.add_bond(a, b, BondOrder::Single);
        }
        let flexible = Component::from_model("x", &generate(&drawing, ForceField::Mmff94));
        let atom = |e: &str, pos| crate::three_d::Atom3d {
            element: e.into(),
            pos,
        };
        let half = 60f64.to_radians();
        let water = Component {
            name: "water".into(),
            atoms: vec![
                atom("O", [0.0, 0.0, 0.0]),
                atom("H", [1.1 * half.sin(), 1.1 * half.cos(), 0.0]),
                atom("H", [-1.1 * half.sin(), 1.1 * half.cos(), 0.0]),
            ],
            bonds: (1..3)
                .map(|h| crate::three_d::Bond3d {
                    begin: 0,
                    end: h,
                    order: 1,
                })
                .collect(),
            orient: None,
            ..Default::default()
        };
        let local: Vec<Vec3> = water.atoms.iter().map(|a| a.pos).collect();
        let flexible_atoms: Vec<Vec3> = flexible.atoms.iter().map(|a| a.pos).collect();
        // Above the molecule, clear of it however the generated structure is turned.
        let above = centroid(&flexible_atoms);
        let clear = crate::assembly::place::radius(&flexible_atoms) + 2.4;
        let tilt = [0.0, 40.0, 10.0];
        let pose_at = |z: f64| crate::assembly::place::Pose {
            position: math::add(above, [0.5, 0.3, z]),
            euler_deg: tilt,
        };
        let design = Design {
            components: vec![flexible.clone(), water],
            manual: vec![Instance {
                component: 1,
                transform: crate::assembly::place::transform_of(&pose_at(clear), centroid(&local)),
            }],
            ..Default::default()
        };
        let z = Param::Pose {
            index: 0,
            field: PoseField::Position(2),
        };
        let axis = Axis {
            param: z.clone(),
            start: above[2] + clear,
            end: above[2] + clear + 1.0,
            points: 3,
        };
        let source = Source::assembly(&design, vec![z]);
        let (relaxed, rigid) = relaxed_and_rigid(&source, &axis, ForceField::Uff);
        assert_molecules_held(&relaxed);
        assert!(assert_relaxed_below_rigid(&relaxed, &rigid) > 0.1);
        let n = flexible_atoms.len();
        for i in 0..3 {
            let coords = relaxed.structure(i).unwrap();
            let mine = &coords[n..];
            let want = pose_at(relaxed.scan.values_at(i)[0] - above[2]).position;
            let off = math::distance(centroid(mine), want);
            assert!(
                off < 1e-6,
                "point {i}: water at {:?}, not {want:?}",
                centroid(mine)
            );
            let turned = orientation(&local, mine);
            assert!(
                math::Rigid::rotation(turned)
                    .approx_eq(&math::Rigid::rotation(math::euler_xyz(tilt)), 1e-6),
                "point {i}: water turned {turned:?}"
            );
            let bonds = [1, 2].map(|h| math::distance(mine[0], mine[h]));
            let angle = crate::three_d::geom::angle(mine[1], mine[0], mine[2]);
            eprintln!("point {i}: O–H {bonds:?} Å, H–O–H {angle:.1}°");
            assert!(bonds.iter().all(|&r| r < 1.05), "point {i}: O–H {bonds:?}");
            assert!(angle < 115.0, "point {i}: H–O–H {angle}°");
            let moved = coords[..n]
                .iter()
                .zip(&flexible_atoms)
                .enumerate()
                .flat_map(|(a, (p, q))| {
                    coords[..n]
                        .iter()
                        .zip(&flexible_atoms)
                        .skip(a + 1)
                        .map(move |(r, s)| (math::distance(*p, *r) - math::distance(*q, *s)).abs())
                })
                .fold(0.0f64, f64::max);
            assert!(
                moved > 0.01,
                "point {i}: the flexible molecule's shape kept ({moved})"
            );
        }
    }

    /// A point whose atoms differ from the start's (a copy on a special position dropped as
    /// the cell shrinks) is relaxed on its own, from its rigid structure, its molecules held
    /// in place too.
    #[test]
    fn a_relaxed_point_with_other_atoms_is_relaxed_on_its_own() {
        let axis = Axis {
            param: cell_c(),
            start: 7.0,
            end: 13.0,
            points: 3,
        };
        let source = Source::assembly(&inverted_stack(1, 10.0), vec![cell_c()]);
        assert!(matches!(source.at(&[7.0]), Ok(Point::Rebuilt { .. })));
        assert!(matches!(source.at(&[10.0]), Ok(Point::Coords(_))));
        let (relaxed, rigid) = relaxed_and_rigid(&source, &axis, ForceField::Uff);
        assert_molecules_held(&relaxed);
        assert_eq!(
            relaxed.structure(0).unwrap().len(),
            24,
            "two benzenes at c = 7"
        );
        assert_eq!(relaxed.structure(1).unwrap().len(), 36);
        assert!(assert_relaxed_below_rigid(&relaxed, &rigid) > 0.1);
    }

    /// A point started from a neighbour's shapes that are worse than its rigid structure — and
    /// too few steps to recover — keeps no more than the rigid structure's energy: it is
    /// relaxed from the rigid structure too, and the lower kept.
    #[test]
    fn a_warm_start_worse_than_the_rigid_point_is_not_kept() {
        let source = Source::assembly(&stack_of(benzene(), 2), vec![stack_rise()]);
        let reference = source.reference().unwrap();
        let mut evaluator =
            Evaluator::new(&reference.molfile, ForceField::Uff, Solvation::default()).unwrap();
        let never = AtomicBool::new(false);
        let placed = source.placed_at(&[3.6]).unwrap();
        let Point::Coords(rigid) = &placed.point else {
            panic!("the same atoms")
        };
        let rigid_energy = evaluator.energy(rigid);
        // A transferred shape far off: every atom knocked 0.25 Å aside.
        let mut bad = placed.to_local(rigid);
        for (i, p) in bad.iter_mut().enumerate() {
            let k = i as f64;
            *p = math::add(
                *p,
                math::scale([k.sin(), (1.7 * k).cos(), (2.3 * k).sin()], 0.25),
            );
        }
        let warm = placed.place(&bad).unwrap();
        let hold = |c: &mut [Vec3]| placed.hold(c);
        let Relaxation::Done { energy: alone, .. } = evaluator.relax_held(&warm, 4, &never, &hold)
        else {
            panic!("relaxed")
        };
        assert!(
            alone > rigid_energy,
            "the warm start alone ends above rigid: {alone} {rigid_energy}"
        );
        for steps in [4, 200] {
            let (relaxed, keep) =
                relax_placed(&source, &mut evaluator, &[3.6], Some(&bad), steps, &never);
            let Relaxation::Done { coords, energy, .. } = relaxed else {
                panic!("relaxed")
            };
            assert!(
                energy <= rigid_energy,
                "{steps} steps: {energy} above rigid {rigid_energy}"
            );
            assert!(
                (evaluator.energy(&coords) - energy).abs() < 1e-6,
                "the held structure's"
            );
            assert_eq!(
                keep.map(|k| placed.place(&k).unwrap().len()),
                Some(coords.len())
            );
        }
    }

    /// The lowest held energy from `start`: nonlinear conjugate gradients on the held energy,
    /// its gradient by finite differences.
    fn held_reference(
        evaluator: &mut Evaluator,
        hold: &dyn Fn(&mut [Vec3]),
        start: &[Vec3],
    ) -> (Vec<Vec3>, f64) {
        let mut f = |x: &[Vec3]| {
            let mut y = x.to_vec();
            hold(&mut y);
            evaluator.energy(&y)
        };
        let mut x = start.to_vec();
        hold(&mut x);
        let mut fx = f(&x);
        let mut step = 1e-3;
        let mut prev_g: Option<Vec<f64>> = None;
        let mut dir = vec![0.0; x.len() * 3];
        for it in 0..5000 {
            let mut g = vec![0.0; x.len() * 3];
            for k in 0..g.len() {
                let h = 1e-5;
                let mut p = x.clone();
                p[k / 3][k % 3] += h;
                let fp = f(&p);
                p[k / 3][k % 3] -= 2.0 * h;
                let fm = f(&p);
                g[k] = (fp - fm) / (2.0 * h);
            }
            let beta = match &prev_g {
                Some(pg) if it % 50 != 0 => {
                    let num: f64 = g.iter().zip(pg).map(|(a, b)| a * (a - b)).sum();
                    let den: f64 = pg.iter().map(|a| a * a).sum();
                    (num / den).max(0.0)
                }
                _ => 0.0,
            };
            for k in 0..g.len() {
                dir[k] = -g[k] + beta * dir[k];
            }
            let slope: f64 = dir.iter().zip(&g).map(|(d, g)| d * g).sum();
            if slope >= 0.0 {
                dir = g.iter().map(|v| -v).collect();
            }
            let gnorm = g.iter().map(|v| v * v).sum::<f64>().sqrt();
            if gnorm < 1e-4 {
                break;
            }
            let mut t = step * 2.0;
            let mut moved = false;
            for _ in 0..40 {
                let mut p = x.clone();
                for k in 0..g.len() {
                    p[k / 3][k % 3] += t * dir[k];
                }
                hold(&mut p);
                let fp = f(&p);
                if fp < fx {
                    x = p;
                    fx = fp;
                    step = t;
                    moved = true;
                    break;
                }
                t *= 0.5;
            }
            prev_g = Some(g);
            if !moved {
                break;
            }
        }
        (x, fx)
    }

    /// A benzene tilted `tilt` (degrees) with its centroid `z` Å above another's.
    fn tilted_pair(tilt: [f64; 3], z: f64) -> Source {
        let component = benzene();
        let local = crate::assembly::place::local_positions(&component);
        let pose = crate::assembly::place::Pose {
            position: [0.0, 0.0, z],
            euler_deg: tilt,
        };
        let design = Design {
            components: vec![component],
            steps: Vec::new(),
            manual: vec![Instance {
                component: 0,
                transform: crate::assembly::place::transform_of(&pose, centroid(&local)),
            }],
            ..Default::default()
        };
        let z = Param::Pose {
            index: 0,
            field: PoseField::Position(2),
        };
        Source::assembly(&design, vec![z])
    }

    /// A benzene tilted 45° and 20° with its centroid 3.6 Å above another's, in close contact:
    /// the forces between them mostly push the molecules about rigidly, which holding them
    /// undoes. Relaxed held, it ends converged where fine segments with steps to spare end, and
    /// at the held minimum — that of conjugate gradients on the held energy itself — to within
    /// a small tolerance, far below the rigid structure; out of steps, it is marked unconverged.
    #[test]
    fn a_held_relaxation_of_molecules_in_close_contact_reaches_the_held_minimum() {
        let z = 3.6;
        let source = tilted_pair([45.0, 20.0, 0.0], z);
        let reference = source.reference().unwrap();
        let mut evaluator =
            Evaluator::new(&reference.molfile, ForceField::Uff, Solvation::default()).unwrap();
        let never = AtomicBool::new(false);
        let placed = source.placed_at(&[z]).unwrap();
        let Point::Coords(rigid) = &placed.point else {
            panic!("the same atoms")
        };
        let hold = |c: &mut [Vec3]| placed.hold(c);
        let rigid_energy = evaluator.energy(rigid);
        let steps = Relax::new(Vec::new()).steps;
        let Relaxation::Done {
            coords,
            energy,
            converged,
        } = evaluator.relax_held(rigid, steps, &never, &hold)
        else {
            panic!("relaxed")
        };
        let Relaxation::Done {
            energy: fine,
            converged: fine_converged,
            ..
        } = evaluator.relax_held_from(rigid, 50_000, &never, &hold, 1)
        else {
            panic!("relaxed in single steps")
        };
        let (_, minimum) = held_reference(&mut evaluator, &hold, rigid);
        let (_, lower) = held_reference(&mut evaluator, &hold, &coords);
        eprintln!(
            "rigid {rigid_energy:.3} | relaxed {energy:.3} | single steps {fine:.3} | held minimum {minimum:.3}, from the relaxed {lower:.3}"
        );
        assert!(converged && fine_converged);
        assert!(
            (energy - fine).abs() < 0.1,
            "{energy} against single steps' {fine}"
        );
        assert!(
            energy - minimum < 0.2 && energy - lower < 0.2,
            "{energy} above the held minimum {minimum} ({lower} from it)"
        );
        // 400 kJ/mol, as it was under OpenBabel's UFF.
        assert!(energy < rigid_energy - 95.0, "{energy} {rigid_energy}");
        assert!(
            (evaluator.energy(&coords) - energy).abs() < 1e-6,
            "the held structure's"
        );
        let Relaxation::Done {
            energy: short,
            converged,
            ..
        } = evaluator.relax_held(rigid, 30, &never, &hold)
        else {
            panic!("relaxed")
        };
        assert!(!converged, "out of steps at {short}");
        assert!(
            energy + 1.0 < short && short < rigid_energy,
            "{short} {energy}"
        );
    }

    /// A relaxed assembly point out of minimiser steps is marked unconverged (its molecules
    /// still held, its energy no higher than the rigid point's), and cancelling stops the scan
    /// part-way, keeping the points done.
    #[test]
    fn a_relaxed_assembly_scan_marks_unconverged_points_and_can_be_cancelled() {
        let source = Source::assembly(&stack_of(benzene(), 2), vec![stack_rise()]);
        let axis = Axis {
            param: stack_rise(),
            start: 3.2,
            end: 4.4,
            points: 3,
        };
        let relax = Relax {
            constraints: Vec::new(),
            steps: 2,
        };
        let mut run = Run::start_relaxed(
            source.clone(),
            std::slice::from_ref(&axis),
            ForceField::Uff,
            Solvation::default(),
            relax,
        )
        .expect("start");
        run.wait();
        let mut rigid = Run::start(
            source.clone(),
            std::slice::from_ref(&axis),
            ForceField::Uff,
            Solvation::default(),
        )
        .expect("rigid");
        rigid.wait();
        assert_eq!(run.scan.done(), 3);
        for i in 0..3 {
            assert!(run.scan.energies[i].unwrap().is_finite(), "point {i}");
            assert!(run.scan.is_unconverged(i), "point {i}");
        }
        assert_molecules_held(&run);
        assert_relaxed_below_rigid(&run, &rigid);

        let axis = Axis {
            points: MAX_POINTS,
            ..axis
        };
        let mut run = Run::start_relaxed(
            source,
            std::slice::from_ref(&axis),
            ForceField::Uff,
            Solvation::default(),
            Relax::new(Vec::new()),
        )
        .expect("start");
        while run.scan.done() < 1 && run.is_running() {
            run.poll();
            std::thread::sleep(Duration::from_millis(1));
        }
        run.cancel();
        run.wait();
        assert!(run.was_cancelled());
        let done = run.scan.done();
        assert!((1..MAX_POINTS).contains(&done), "{done}");
        assert!(run.scan.energies[..done].iter().all(Option::is_some));
        assert!(run.scan.energies[done..].iter().all(Option::is_none));
    }

    /// An alkane of `carbons` carbons (3n + 2 atoms), drawn as a zig-zag.
    fn alkane(carbons: usize, force_field: ForceField) -> Model3d {
        let mut drawing = chembuider_rs::Molecule::default();
        let mut prev = drawing.add_atom("C".to_owned(), [0.0, 0.0], 0);
        for i in 1..carbons {
            let y = 0.75 * (i % 2) as f32;
            let next = drawing.add_atom("C".to_owned(), [1.3 * i as f32, y], 0);
            drawing.add_bond(prev, next, BondOrder::Single);
            prev = next;
        }
        generate(&drawing, force_field)
    }

    /// The cost of a relaxed point — from the scan's start and from its neighbour's structure,
    /// as [`relax_model_point`] relaxes it — and of one minimiser segment (the cancel latency)
    /// as the atoms grow, behind [`crate::scan::relax_estimate`]
    /// (`cargo test --release -- --ignored --nocapture relaxed_point_timing`).
    #[test]
    #[ignore = "timing report"]
    fn relaxed_point_timing() {
        let steps = Relax::new(Vec::new()).steps;
        for carbons in [33, 100, 166] {
            for ff in [ForceField::Mmff94, ForceField::Uff] {
                let model = alkane(carbons, ff);
                let param = Param::Dihedral([0, 1, 2, 3]);
                let source = Source::model(&model, None, vec![param.clone()]);
                let reference = source.reference().unwrap();
                let mut ev = Evaluator::new(&reference.molfile, ff, Solvation::default()).unwrap();
                let never = AtomicBool::new(false);
                let mut point = Duration::ZERO;
                for target in [60.0, 0.0, -120.0] {
                    // The neighbour 10° back, relaxed first (not timed).
                    let Ok(Point::Coords(c)) = source.at(&[target - 10.0]) else {
                        panic!()
                    };
                    let held = [param.restraint(target - 10.0).unwrap()];
                    let Relaxation::Done {
                        coords: neighbour, ..
                    } = ev.relax(&c, &held, steps, &never)
                    else {
                        panic!()
                    };
                    let held = [param.restraint(target).unwrap()];
                    let t = Instant::now();
                    let Ok(Point::Coords(c)) = source.at(&[target]) else {
                        panic!()
                    };
                    let _ = ev.relax(&c, &held, steps, &never);
                    let Ok(Point::Coords(c)) = source.at_from(&neighbour, &[target], &[]) else {
                        panic!()
                    };
                    let _ = ev.relax(&c, &held, steps, &never);
                    point += t.elapsed() / 3;
                }
                let Ok(Point::Coords(c)) = source.at(&[0.0]) else {
                    panic!()
                };
                let held = [param.restraint(0.0).unwrap()];
                let t = Instant::now();
                let _ = ev.relax(&c, &held, 50, &never);
                let segment = t.elapsed();
                let atoms = reference.atoms as f64;
                eprintln!(
                    "{ff} {} atoms: point {point:?} ({:.2e} s/atom²), 50 steps {segment:?} ({:.2e} s/atom²)",
                    reference.atoms,
                    point.as_secs_f64() / (atoms * atoms),
                    segment.as_secs_f64() / (atoms * atoms),
                );
            }
        }
    }

    /// Per-point cost of replacing the coordinates against re-reading the molfile, for each
    /// force field (`cargo test --release -- --ignored --nocapture scan_timing`).
    #[test]
    #[ignore = "timing report"]
    fn scan_timing() {
        let mut stack = Step::new_stack();
        if let Step::Stack(s) = &mut stack {
            s.n = 40;
        }
        let design = Design {
            components: vec![benzene()],
            steps: vec![stack],
            ..Default::default()
        };
        let rise = Param::Step {
            step: 0,
            field: StepField::StackRise,
        };
        let source = Source::assembly(&design, vec![rise]);
        let reference = source.reference().unwrap();
        for ff in ForceField::ALL {
            let t = Instant::now();
            let mut ev =
                energy::Evaluator::new(&reference.molfile, ff, Solvation::default()).unwrap();
            let setup = t.elapsed();
            let t = Instant::now();
            for k in 0..10 {
                let Ok(Point::Coords(c)) = source.at(&[3.4 + 0.05 * k as f64]) else {
                    panic!()
                };
                assert!(ev.energy(&c).is_finite());
            }
            let in_place = t.elapsed() / 10;
            let t = Instant::now();
            for k in 0..10 {
                let Ok(Point::Coords(c)) = source.at(&[3.4 + 0.05 * k as f64]) else {
                    panic!()
                };
                let text = crate::three_d::edit::molfile_with_coords(&reference.molfile, &c);
                let mut fresh =
                    energy::Evaluator::new(&text.unwrap(), ff, Solvation::default()).unwrap();
                assert!(fresh.energy(&c).is_finite());
            }
            let reparse = t.elapsed() / 10;
            eprintln!(
                "{ff} ({} atoms): setup {setup:?}, per point in place {in_place:?}, re-parsed {reparse:?}",
                reference.atoms
            );
        }
    }
}
