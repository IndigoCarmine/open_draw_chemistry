//! Conformational search (配座探索) of the 3D model: many starting geometries, each minimised
//! under the chosen force field, the duplicates dropped, the rest listed lowest energy first.
//!
//! The search itself is molecule_optimizer_rs's (`calc::conformer`), run on its engine's thread
//! pool, cancellable, with the conformers found so far readable while it runs. The starting
//! geometries come from one of the first two [`Method`]s, or it walks from the model:
//!
//! - [`Method::Etkdg`]: the structure embedded afresh with ETKDG, as RDKit's
//!   `EmbedMultipleConfs` does — rings and all are sampled, the stereo of the model kept;
//! - [`Method::RandomTorsion`]: the model's own geometry with every rotatable bond turned to a
//!   random angle — the rings stay as they are (the first start is the model itself);
//! - [`Method::MonteCarlo`]: independent chains of hops from the model, each a random change,
//!   minimised, and kept or not by the Metropolis criterion (see [`hopping`]). The conformers
//!   can be read once it has ended; until then the lowest energy reached is ([`Run::best`]).
//!
//! Every conformer is superposed (Kabsch, heavy atoms) on the model the search started from,
//! so putting one into the 3D view leaves the molecule where it was.
//!
//! The 3D view's constraints (when in use) hold in every conformer, as in Optimize: each
//! minimisation holds them, the energies are the molecule's own (the restraints' penalty left
//! out). Fixed atoms stay where they are in the model — the starts are placed so, and the
//! conformers are not superposed then — and a random-torsion start turns no bond that would
//! move a fixed atom or change a restrained length, angle or dihedral. (Monte Carlo hops: see
//! [`hopping`].)
//!
//! Of several molecules, the first two methods keep each about where it is against the others;
//! Monte Carlo moves them too, which is how the packing of three or more is searched (of two,
//! `crate::dimer` does it more thoroughly).
//!
//! A long search is shared with the graphics card where that is faster and can be (see
//! [`shared`]; [`compute::devices`] is the user's choice).
//!
//! The 3D view's dihedral interactions (when in use, see [`three_d::PeriodicTorsion`]) are part
//! of the energy every conformer is minimised under, and of the energies listed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use molecule_optimizer_rs::calc::conformer::{ConformerGenerator, RandomTorsionGenerator};
use molecule_optimizer_rs::calc::{
    BasinHoppingResult, BasinHoppingSnapshot, Conformer, ConformerSearchOptions,
    ConformerSearchResult, ConformerSearchSnapshot, SharedBuilder,
};
use molecule_optimizer_rs::core::geometry::kabsch;
use molecule_optimizer_rs::core::geometry::rotate_about_axis;
use molecule_optimizer_rs::distgeom::EmbedParams;
use molecule_optimizer_rs::optim::{MinimizeStatus, Observer};
use molecule_optimizer_rs::tasks::{Engine, JobHandle};
use molecule_optimizer_rs::{Error as MoError, Molecule};

use crate::compute::{self, Devices, Status};
use crate::three_d::geom::Vec3;
use crate::three_d::{self, Constraint, ForceField, Model3d, PeriodicTorsion, Solvation};

mod downhill;
pub mod hopping;
pub mod saved;
mod shared;

pub use saved::SavedConformers;

/// Two conformers closer than the RMSD threshold are the same one only if their energies are
/// also within this (kcal/mol): minimisations of one conformer end a little apart.
const ENERGY_TOLERANCE: f64 = 0.5;

/// Where the starting geometries come from. One a later version added reads as the default
/// (see [`crate::serde_compat`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(remote = "Self")]
pub enum Method {
    /// Embedded afresh with ETKDG (rings sampled too).
    #[default]
    Etkdg,
    /// The model with its rotatable bonds turned at random (rings kept).
    RandomTorsion,
    /// Chains of random hops from the model, each minimised and kept or not by the Metropolis
    /// criterion.
    MonteCarlo,
}
crate::serde_compat::lenient_unit_enum!(Method);

impl Method {
    pub const ALL: [Method; 3] = [Method::Etkdg, Method::RandomTorsion, Method::MonteCarlo];

    pub fn label(self) -> &'static str {
        match self {
            Method::Etkdg => t!("conformer.method.etkdg"),
            Method::RandomTorsion => t!("conformer.method.random_torsion"),
            Method::MonteCarlo => t!("conformer.method.monte_carlo"),
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            Method::Etkdg => t!("conformer.method.etkdg_tip"),
            Method::RandomTorsion => t!("conformer.method.random_torsion_tip"),
            Method::MonteCarlo => t!("conformer.method.monte_carlo_tip"),
        }
    }
}

/// What a search is asked to do. Serialised as a package saves it (see [`saved`]); a field
/// left out is the default's.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub method: Method,
    /// How many starting geometries (at least 1); for [`Method::MonteCarlo`] how many of the
    /// minima found are minimised under a slow force field (see [`hopping`]), else nothing.
    pub starts: usize,
    /// [`Method::MonteCarlo`]: how many independent chains (at least 1).
    pub chains: usize,
    /// [`Method::MonteCarlo`]: how many hops each chain makes.
    pub hops: usize,
    /// [`Method::MonteCarlo`]: the temperature (K) of the Metropolis criterion.
    pub temperature: f64,
    /// Conformers whose heavy atoms superpose within this (Å) are one.
    pub rmsd_threshold: f64,
    /// Keep conformers at most this far (kcal/mol) above the lowest; not finite keeps all
    /// (written `null`, as serde_json writes it).
    #[serde(deserialize_with = "saved::infinite_for_null")]
    pub energy_window: f64,
    pub force_field: ForceField,
    /// The solvent the charges are screened by while minimising (as far as it applies: see
    /// [`Solvation::under`]).
    pub solvation: Solvation,
    /// The random stream's seed: the same seed, the same search, on the processor alone (see
    /// [`shared`]).
    pub seed: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            method: Method::default(),
            starts: 50,
            chains: 24,
            hops: 50,
            temperature: 400.0,
            rmsd_threshold: 0.5,
            energy_window: 10.0,
            force_field: ForceField::default(),
            solvation: Solvation::default(),
            seed: 42,
        }
    }
}

impl Settings {
    /// The hops of every chain together.
    fn hop_count(&self) -> usize {
        self.chains.max(1).saturating_mul(self.hops)
    }

    /// How many minimisations under the force field are asked for: the starts, or every chain's
    /// hops (under a slow one, at most so many of the minima they find: see [`hopping`]).
    pub fn total(&self) -> usize {
        match self.method {
            Method::Etkdg | Method::RandomTorsion => self.starts.max(1),
            Method::MonteCarlo if hopping::is_slow(self.force_field) => self.starts.max(1),
            Method::MonteCarlo => self.hop_count(),
        }
    }

    fn options(&self) -> ConformerSearchOptions {
        let mut options = match self.method {
            Method::Etkdg => {
                let params = EmbedParams {
                    random_seed: (self.seed & 0x7fff_ffff) as i32,
                    ..EmbedParams::etkdg_v3()
                };
                ConformerSearchOptions::etkdg(params, 0)
            }
            // Monte Carlo takes the rest of the options from here ([`hopping::options`]).
            Method::RandomTorsion | Method::MonteCarlo => {
                ConformerSearchOptions::new(Arc::new(RandomTorsionGenerator { seed: self.seed }))
            }
        };
        options.num_conformers = self.starts.max(1);
        options.minimize = three_d::minimizer(self.force_field, three_d::OPTIMIZE_STEPS as usize);
        options.rmsd_threshold = self.rmsd_threshold.max(0.0);
        options.energy_tolerance = ENERGY_TOLERANCE;
        options.energy_window = if self.energy_window.is_finite() && self.energy_window > 0.0 {
            self.energy_window
        } else {
            f64::INFINITY
        };
        options
    }
}

/// One conformer found: its geometry (superposed on the starting model) and energy.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Found {
    /// The starting geometry (or the Monte Carlo chain) it came from.
    pub start: usize,
    pub coords: Vec<Vec3>,
    /// The force field's energy (kcal/mol).
    pub energy: f64,
    /// Whether the minimiser converged before its iterations ran out.
    pub converged: bool,
}

/// How far a search has got.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    /// Starts minimised, or failed; hops made, or refused.
    pub done: usize,
    pub failed: usize,
    pub total: usize,
    pub elapsed: Duration,
    /// Estimated from the pace so far; `None` before the first start is done, or once all are.
    pub left: Option<Duration>,
}

/// The library's job.
enum Handle {
    Starts {
        job: JobHandle<ConformerSearchResult, ConformerSearchSnapshot>,
        /// Stops the force field's setting up (GAFF's charges).
        stop: Arc<AtomicBool>,
    },
    Hops {
        job: JobHandle<BasinHoppingResult, BasinHoppingSnapshot>,
        /// The same.
        stop: Arc<AtomicBool>,
        /// The force field of the hops.
        walker: SharedBuilder,
        /// The force field the minima found are minimised under then, if not the hops' own.
        then: Option<SharedBuilder>,
    },
}

impl Handle {
    fn cancel(&self) {
        match self {
            Handle::Starts { job, stop } => {
                job.cancel();
                stop.store(true, Ordering::Relaxed);
            }
            Handle::Hops { job, stop, .. } => {
                job.cancel();
                stop.store(true, Ordering::Relaxed);
            }
        }
    }

    fn is_finished(&self) -> bool {
        match self {
            Handle::Starts { job, .. } => job.is_finished(),
            Handle::Hops { job, .. } => job.is_finished(),
        }
    }
}

/// Each run's [`Run::id`], counted from the start of the process.
static RUNS: AtomicU64 = AtomicU64::new(0);

/// A conformational search of one model, running or done.
pub struct Run {
    id: u64,
    handle: Option<Handle>,
    /// The model's molfile the search read [`Run::mol`] from, kept for a package to save.
    molfile: String,
    /// The structure searched (the model's, hydrogens explicit, atom order kept).
    mol: Molecule,
    /// The model's elements, to tell whether the model is still that structure.
    elements: Vec<String>,
    pub settings: Settings,
    /// The constraints held (those that fit the structure).
    constraints: Vec<Constraint>,
    /// The unique conformers, lowest energy first (those found so far while running).
    pub conformers: Vec<Found>,
    completed: usize,
    failed: usize,
    /// The lowest energy a running Monte Carlo search has reached.
    best: Option<f64>,
    cancelled: bool,
    error: Option<String>,
    started: Instant,
    /// How long the search took, once it has ended (the clock stops then).
    elapsed: Option<Duration>,
    /// The snapshot version last read.
    seen: u64,
    /// How many starts there are, when it is not what the settings say.
    total: Option<usize>,
    /// What it runs on.
    devices: shared::Watched,
}

impl Run {
    /// Start searching `model`'s conformers in the background, holding `constraints`, with the
    /// dihedral interactions `terms` in the energy.
    pub fn start(
        model: &Model3d,
        settings: Settings,
        constraints: &[Constraint],
        terms: &[PeriodicTorsion],
    ) -> Result<Run, String> {
        Self::start_on(compute::devices(), model, settings, constraints, terms)
    }

    /// [`Run::start`] on `devices`.
    fn start_on(
        devices: Devices,
        model: &Model3d,
        settings: Settings,
        constraints: &[Constraint],
        terms: &[PeriodicTorsion],
    ) -> Result<Run, String> {
        let mol = three_d::read_molfile(&model.molfile).map_err(|e| e.to_string())?;
        if mol.num_atoms() != model.atoms.len() {
            return Err(three_d::Error::Unreadable.to_string());
        }
        // Checked once here, so an atom the force field cannot type is said at once.
        let constraints: Vec<Constraint> = constraints
            .iter()
            .filter(|c| c.is_valid_for(mol.num_atoms()))
            .copied()
            .collect();
        three_d::check(&mol, settings.force_field).map_err(|e| e.to_string())?;
        let builder = three_d::restrained_builder(
            settings.force_field,
            settings.solvation,
            &constraints,
            terms,
            mol.num_atoms(),
        );
        let plain =
            constraints.is_empty() && !terms.iter().any(|t| t.is_valid_for(mol.num_atoms()));
        let watched = shared::Watched::default();
        // The search as one to share between the devices, where it suits that.
        let share = |force_field: ForceField, parts: shared::Parts, builder: &SharedBuilder| {
            let atoms = mol.num_atoms();
            let several = mol.fragments().len() > 1;
            match shared::suits(devices, force_field, plain, parts, atoms, several) {
                Ok(split) => Some(shared::Search {
                    mol: Arc::new(mol.clone()),
                    builder: builder.clone(),
                    force_field,
                    split,
                    watched: watched.clone(),
                    stop: Arc::default(),
                    worth: compute::share::WORTH,
                }),
                Err(off) => {
                    watched.lock().unwrap_or_else(|e| e.into_inner()).off = off;
                    None
                }
            }
        };
        let handle = match settings.method {
            Method::Etkdg | Method::RandomTorsion => {
                let parts = shared::Parts::Starts(settings.starts);
                match share(settings.force_field, parts, &builder) {
                    Some(search) => Handle::Starts {
                        stop: search.stop.clone(),
                        job: search.starts(settings.options()),
                    },
                    None => Self::start_starts(&mol, &settings, &constraints, builder),
                }
            }
            Method::MonteCarlo => {
                Self::start_hops(&mol, &settings, &constraints, terms, builder, share)?
            }
        };
        Ok(Run {
            id: RUNS.fetch_add(1, Ordering::Relaxed),
            handle: Some(handle),
            molfile: model.molfile.clone(),
            mol,
            elements: model.atoms.iter().map(|a| a.element.clone()).collect(),
            settings,
            constraints,
            conformers: Vec::new(),
            completed: 0,
            failed: 0,
            best: None,
            cancelled: false,
            error: None,
            started: Instant::now(),
            elapsed: None,
            seen: 0,
            total: None,
            devices: watched,
        })
    }

    /// Start the minimisations of [`Method::Etkdg`] or [`Method::RandomTorsion`].
    fn start_starts(
        mol: &Molecule,
        settings: &Settings,
        constraints: &[Constraint],
        builder: SharedBuilder,
    ) -> Handle {
        let mut options = settings.options();
        if !constraints.is_empty() {
            options.generator = match settings.method {
                Method::RandomTorsion | Method::MonteCarlo => Arc::new(HeldTorsions {
                    seed: settings.seed,
                    constraints: constraints.to_vec(),
                }),
                Method::Etkdg => Arc::new(Anchored {
                    inner: options.generator,
                    fixed: fixed_atoms(constraints),
                }),
            };
        }
        if settings.force_field == ForceField::Am1 {
            options.generator = Arc::new(Untangled {
                inner: options.generator,
                force_field: settings.force_field,
                constraints: constraints.to_vec(),
            });
        }
        let stop = Arc::new(AtomicBool::new(false));
        let builder = Arc::new(hopping::Stoppable {
            inner: builder,
            force_field: settings.force_field,
            stop: stop.clone(),
        });
        let job = Engine::global().conformer_search(Arc::new(mol.clone()), builder, options);
        Handle::Starts { job, stop }
    }

    /// Start the hops of [`Method::MonteCarlo`] (see [`hopping`]).
    fn start_hops(
        mol: &Molecule,
        settings: &Settings,
        constraints: &[Constraint],
        terms: &[PeriodicTorsion],
        builder: SharedBuilder,
        share: impl Fn(ForceField, shared::Parts, &SharedBuilder) -> Option<shared::Search>,
    ) -> Result<Handle, String> {
        let options = hopping::options(settings, mol);
        let fixed = fixed_atoms(constraints);
        hopping::can_hop(mol, &options, &fixed).map_err(|stuck| match stuck {
            hopping::Stuck::Rigid => t!("conformer.window.nothing_to_move"),
            hopping::Stuck::Fixed => t!("conformer.window.all_held"),
        })?;
        let stop = Arc::new(AtomicBool::new(false));
        let walker = hopping::walker(settings.force_field, mol);
        let (inner, then) = if walker == settings.force_field {
            (builder, None)
        } else {
            let inner = three_d::restrained_builder(
                walker,
                Solvation::default(),
                constraints,
                terms,
                mol.num_atoms(),
            );
            (inner, Some(builder))
        };
        if let Some(search) = share(walker, shared::Parts::Chains(settings.chains), &inner) {
            let stop = search.stop.clone();
            let job = search.hops(options);
            return Ok(Handle::Hops {
                job,
                stop,
                walker: inner,
                then,
            });
        }
        let guarded = hopping::GuardedBuilder {
            inner: inner.clone(),
            force_field: walker,
            fixed,
            stop: stop.clone(),
        };
        let options = hopping::patient(options, mol.num_atoms());
        let job = Engine::global().basin_hopping(Arc::new(mol.clone()), Arc::new(guarded), options);
        Ok(Handle::Hops {
            job,
            stop,
            walker: inner,
            then,
        })
    }

    /// Which run this is: no other in the process has the same (a search opened from a file is
    /// a run of its own).
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn is_running(&self) -> bool {
        self.handle.is_some()
    }

    /// Ask the search to stop; the conformers minimised by then are kept.
    pub fn cancel(&mut self) {
        if let Some(handle) = &self.handle {
            handle.cancel();
        }
    }

    pub fn was_cancelled(&self) -> bool {
        self.cancelled
    }

    /// Why the search failed, if it did.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Take in what the search has done since last asked. Whether anything changed.
    pub fn poll(&mut self) -> bool {
        let Some(handle) = &self.handle else {
            return false;
        };
        if handle.is_finished() {
            let handle = self.handle.take().expect("running");
            self.elapsed = Some(self.started.elapsed());
            self.best = None;
            match handle {
                Handle::Starts { job, .. } => match job.wait_blocking() {
                    Ok(result) => {
                        self.cancelled = result.cancelled;
                        self.failed = result.failed;
                        self.completed = result.all.len();
                        self.conformers = self.superposed(&result.conformers);
                    }
                    // Before there was anything to keep.
                    Err(MoError::Cancelled) => self.cancelled = true,
                    Err(e) => self.error = Some(e.to_string()),
                },
                Handle::Hops {
                    job,
                    stop,
                    walker,
                    then,
                } => match (job.wait_blocking(), then) {
                    // Cancelled when the hops were just done.
                    (Ok(_), Some(_)) if stop.load(Ordering::Relaxed) => {
                        self.completed = 0;
                        self.cancelled = true;
                    }
                    (Ok(mut result), None) => {
                        if result.cancelled {
                            let minima = std::mem::take(&mut result.minima);
                            result.minima = hopping::relaxed(&self.mol, &*walker, minima);
                        }
                        self.take_hops(result);
                    }
                    (Ok(result), Some(builder)) => self.minimise_hops(result, builder),
                    // Before there was anything to keep.
                    (Err(MoError::Cancelled), _) => self.cancelled = true,
                    (Err(e), _) => self.error = Some(e.to_string()),
                },
            }
            return true;
        }
        let version = match handle {
            Handle::Starts { job, .. } => job.snapshot().version,
            Handle::Hops { job, .. } => job.snapshot().version,
        };
        if version == self.seen {
            return false;
        }
        self.seen = version;
        match handle {
            Handle::Starts { job, .. } => {
                let snapshot = job.snapshot();
                self.completed = snapshot.data.completed;
                self.failed = snapshot.data.failed;
                self.conformers = self.superposed(&snapshot.data.found);
            }
            Handle::Hops { job, then, .. } => {
                let snapshot = job.snapshot();
                self.completed = snapshot.data.hops;
                // With a restraint its penalty would be in it.
                let own = then.is_none()
                    && self
                        .constraints
                        .iter()
                        .all(|c| matches!(c, Constraint::Fix(_)));
                self.best = Some(snapshot.data.best_energy).filter(|e| own && e.is_finite());
            }
        }
        true
    }

    /// Take in what a Monte Carlo search ended with.
    fn take_hops(&mut self, result: BasinHoppingResult) {
        self.cancelled = result.cancelled;
        self.failed = result.rejected_failed + result.rejected_structure;
        self.completed = result.hops - self.failed;
        let found = self.placed(result);
        self.conformers = self.superposed(&found);
        if self.conformers.is_empty() && !self.cancelled {
            self.error = Some(t!("conformer.window.no_minimum").to_owned());
        }
    }

    /// The minima of the hops, put on the fixed atoms.
    fn placed(&self, result: BasinHoppingResult) -> Vec<Conformer> {
        let fixed = fixed_atoms(&self.constraints);
        result
            .minima
            .into_iter()
            .map(|m| Conformer {
                id: m.chain,
                coords: if fixed.is_empty() {
                    m.coords
                } else {
                    hopping::on_fixed(&self.mol, &fixed, &m.coords)
                },
                energy: m.energy,
                status: m.status,
                iterations: 0,
            })
            .collect()
    }

    /// The hops have ended: minimise what they found under the slow force field `builder` sets
    /// up. The search goes on, unless there is nothing to minimise.
    fn minimise_hops(&mut self, result: BasinHoppingResult, builder: SharedBuilder) {
        self.completed = 0;
        let minima: Vec<Vec<Vec3>> = self.placed(result).into_iter().map(|c| c.coords).collect();
        if minima.is_empty() {
            self.error = Some(t!("conformer.window.no_minimum").to_owned());
            return;
        }
        self.total = Some(minima.len());
        // No card computes these force fields.
        self.devices = shared::Watched::default();
        self.seen = 0;
        self.elapsed = None;
        let mut options = self.settings.options();
        options.num_conformers = minima.len();
        options.generator = Arc::new(hopping::Minima(minima));
        let job = Engine::global().conformer_search(Arc::new(self.mol.clone()), builder, options);
        self.handle = Some(Handle::Starts {
            job,
            stop: Arc::default(),
        });
    }

    /// Whether [`Run::progress`] counts hops now, not starting geometries.
    pub fn counts_hops(&self) -> bool {
        match &self.handle {
            Some(Handle::Hops { .. }) => true,
            Some(Handle::Starts { .. }) => false,
            None => {
                self.settings.method == Method::MonteCarlo
                    && !hopping::is_slow(self.settings.force_field)
            }
        }
    }

    /// The lowest energy (kcal/mol) a Monte Carlo search has reached so far, before its last
    /// minimisation; `None` once it has ended (see [`Run::lowest`]), for the other methods, while
    /// restraints are held, whose penalty would be in it, and where the hops are made under
    /// another force field.
    pub fn best(&self) -> Option<f64> {
        self.best
    }

    /// What it runs on, or ran on.
    pub fn devices(&self) -> Status {
        self.devices
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Block until the search ends (tests).
    pub fn wait(&mut self) {
        while self.is_running() {
            self.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// `found` superposed on the starting model (unless atoms are fixed: then they are already
    /// in its place), with the molecule's own energies, lowest first, those past the energy
    /// window left out.
    fn superposed(&self, found: &[Conformer]) -> Vec<Found> {
        let heavy = self.mol.heavy_atoms();
        let reference: Vec<Vec3> = heavy.iter().map(|&i| self.mol.coords[i]).collect();
        let superpose = fixed_atoms(&self.constraints).is_empty();
        let mut out: Vec<Found> = found
            .iter()
            .map(|c| {
                let coords =
                    if superpose && heavy.len() >= 3 && c.coords.len() == self.mol.coords.len() {
                        let moving: Vec<Vec3> = heavy.iter().map(|&i| c.coords[i]).collect();
                        let (_, r, t) = kabsch(&reference, &moving);
                        c.coords.iter().map(|&p| transform(&r, t, p)).collect()
                    } else {
                        c.coords.clone()
                    };
                // The search minimised the energy with the restraints' penalty in it.
                let penalty = three_d::restraint_energy(&self.mol, &self.constraints, &c.coords);
                Found {
                    start: c.id,
                    coords,
                    energy: c.energy - penalty,
                    converged: c.status == MinimizeStatus::Converged,
                }
            })
            .filter(|c| c.energy.is_finite())
            .collect();
        out.sort_by(|a, b| a.energy.total_cmp(&b.energy).then(a.start.cmp(&b.start)));
        let lowest = out.first().map_or(0.0, |c| c.energy);
        let window = self.settings.options().energy_window;
        out.retain(|c| c.energy - lowest <= window);
        out
    }

    pub fn progress(&self) -> Progress {
        // Hops under another force field first: how long the rest takes is not known yet.
        let first = matches!(&self.handle, Some(Handle::Hops { then: Some(_), .. }));
        let total = if first {
            self.settings.hop_count()
        } else {
            self.total.unwrap_or_else(|| self.settings.total())
        };
        let done = (self.completed + self.failed).min(total);
        let elapsed = self.elapsed.unwrap_or_else(|| self.started.elapsed());
        let left = (self.is_running() && !first && done > 0 && done < total)
            .then(|| elapsed.mul_f64((total - done) as f64 / done as f64));
        Progress {
            done,
            failed: self.failed,
            total,
            elapsed,
            left,
        }
    }

    /// The lowest energy found (kcal/mol).
    pub fn lowest(&self) -> Option<f64> {
        self.conformers.first().map(|c| c.energy)
    }

    /// Whether `model` is still the structure this search was of (the same atoms in the same
    /// order), so a conformer can be put into it.
    pub fn fits(&self, model: &Model3d) -> bool {
        model.atoms.len() == self.elements.len()
            && model
                .atoms
                .iter()
                .zip(&self.elements)
                .all(|(a, e)| &a.element == e)
    }

    /// Every conformer as one SD file, lowest energy first, each with its energy, its energy
    /// above the lowest, the force field and the solvent (as it applied: a vacuum under UFF)
    /// as data fields.
    pub fn to_sdf(&self) -> String {
        sdf(&self.mol, &self.settings, &self.conformers)
    }
}

/// `conformers` of `mol`, found under `settings`, as one SD file (see [`Run::to_sdf`]).
fn sdf(mol: &Molecule, settings: &Settings, conformers: &[Found]) -> String {
    let lowest = conformers.first().map_or(0.0, |c| c.energy);
    let force_field = settings.force_field.id();
    let solvent = settings.solvation.under(settings.force_field).label();
    conformers
        .iter()
        .enumerate()
        .map(|(rank, c)| {
            three_d::sdf_record(
                mol,
                &c.coords,
                &[
                    ("Conformer", (rank + 1).to_string()),
                    ("Energy", format!("{:.4}", c.energy)),
                    ("RelativeEnergy", format!("{:.4}", c.energy - lowest)),
                    ("EnergyUnit", three_d::ENERGY_UNIT.to_owned()),
                    ("ForceField", force_field.to_owned()),
                    ("Solvent", solvent.clone()),
                ],
            )
        })
        .collect()
}

impl Drop for Run {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// The atoms `constraints` fix, in order.
fn fixed_atoms(constraints: &[Constraint]) -> Vec<usize> {
    let mut fixed: Vec<usize> = constraints
        .iter()
        .filter_map(|c| match *c {
            Constraint::Fix(i) => Some(i),
            _ => None,
        })
        .collect();
    fixed.sort_unstable();
    fixed.dedup();
    fixed
}

/// Starts from `inner` (an embedding, in a frame of its own) put where the model is: turned
/// onto the model's fixed atoms (onto its heavy atoms when fewer than three are fixed), moved
/// so the fixed atoms' centre is the model's, and the fixed atoms then set exactly where they
/// are in the model — the minimiser holds them wherever they start.
struct Anchored {
    inner: Arc<dyn ConformerGenerator>,
    fixed: Vec<usize>,
}

impl ConformerGenerator for Anchored {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn generate(
        &self,
        mol: &Molecule,
        conf_id: usize,
        observer: &mut dyn Observer,
    ) -> molecule_optimizer_rs::Result<Vec<Vec3>> {
        let mut coords = self.inner.generate(mol, conf_id, observer)?;
        if self.fixed.is_empty() || coords.len() != mol.coords.len() {
            return Ok(coords);
        }
        coords = onto_fixed(mol, &self.fixed, &coords);
        for &i in &self.fixed {
            coords[i] = mol.coords[i];
        }
        Ok(coords)
    }
}

/// `coords` moved as a whole to where `mol` is: turned onto its atoms `fixed` (at least one;
/// onto its heavy atoms when fewer than three), then moved so the fixed atoms' centre is the
/// model's.
fn onto_fixed(mol: &Molecule, fixed: &[usize], coords: &[Vec3]) -> Vec<Vec3> {
    let mut coords = coords.to_vec();
    let heavy = mol.heavy_atoms();
    let by = if fixed.len() >= 3 || heavy.len() < 3 {
        fixed
    } else {
        &heavy
    };
    if by.len() >= 3 {
        let reference: Vec<Vec3> = by.iter().map(|&i| mol.coords[i]).collect();
        let moving: Vec<Vec3> = by.iter().map(|&i| coords[i]).collect();
        let (_, r, t) = kabsch(&reference, &moving);
        for p in &mut coords {
            *p = transform(&r, t, *p);
        }
    }
    let centre = |c: &[Vec3]| -> Vec3 {
        std::array::from_fn(|k| fixed.iter().map(|&i| c[i][k]).sum::<f64>() / fixed.len() as f64)
    };
    let (want, have) = (centre(&mol.coords), centre(&coords));
    for p in &mut coords {
        *p = std::array::from_fn(|k| p[k] + want[k] - have[k]);
    }
    coords
}

/// Starts from `inner` made fit for a force field that cannot start from just any (see
/// [`three_d::start_for`]), holding `constraints`.
struct Untangled {
    inner: Arc<dyn ConformerGenerator>,
    force_field: ForceField,
    constraints: Vec<Constraint>,
}

impl ConformerGenerator for Untangled {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn generate(
        &self,
        mol: &Molecule,
        conf_id: usize,
        observer: &mut dyn Observer,
    ) -> molecule_optimizer_rs::Result<Vec<Vec3>> {
        let coords = self.inner.generate(mol, conf_id, observer)?;
        Ok(three_d::start_for(
            self.force_field,
            mol,
            &coords,
            &self.constraints,
            three_d::GENERATE_STEPS,
            None,
        ))
    }
}

/// [`RandomTorsionGenerator`] that keeps `constraints`: a bond is turned only if that changes
/// no restrained length, angle or dihedral (no restraint has atoms on both sides of it, the
/// bond's own atoms aside), and then on the side without fixed atoms (not at all if both
/// sides have some). The first start is the model itself.
struct HeldTorsions {
    seed: u64,
    constraints: Vec<Constraint>,
}

impl ConformerGenerator for HeldTorsions {
    fn name(&self) -> &str {
        "RandomTorsion"
    }

    fn generate(
        &self,
        mol: &Molecule,
        conf_id: usize,
        _observer: &mut dyn Observer,
    ) -> molecule_optimizer_rs::Result<Vec<Vec3>> {
        let mut coords = mol.coords.clone();
        if conf_id == 0 {
            return Ok(coords);
        }
        let fixed = fixed_atoms(&self.constraints);
        let mut state = self.seed ^ (conf_id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut m = mol.clone();
        for (a, b) in RandomTorsionGenerator::rotatable_bonds(&mut m) {
            let Some(side) = mol.fragment_side(b, a) else {
                continue;
            };
            let theta = (unit(&mut state) * 2.0 - 1.0) * std::f64::consts::PI;
            let mut on_side = vec![false; mol.num_atoms()];
            for &i in &side {
                on_side[i] = true;
            }
            // Whether `atoms` (the bond's own aside: they stay put) lie on both sides.
            let spans = |atoms: &[usize]| {
                let off_axis = || atoms.iter().filter(|&&i| i != a && i != b);
                off_axis().any(|&i| on_side[i]) && off_axis().any(|&i| !on_side[i])
            };
            if spans(&fixed)
                || self
                    .constraints
                    .iter()
                    .any(|c| !matches!(c, Constraint::Fix(_)) && spans(c.atoms()))
            {
                continue;
            }
            let fixed_on_side = fixed.iter().any(|&i| i != a && i != b && on_side[i]);
            let origin = coords[a];
            let axis: Vec3 = std::array::from_fn(|k| coords[b][k] - coords[a][k]);
            for (i, p) in coords.iter_mut().enumerate() {
                if on_side[i] != fixed_on_side {
                    *p = rotate_about_axis(*p, origin, axis, theta);
                }
            }
        }
        Ok(coords)
    }
}

/// The next number in [0, 1) of a SplitMix64 stream at `state`.
fn unit(state: &mut u64) -> f64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

/// `r · p + t`.
fn transform(r: &[[f64; 3]; 3], t: Vec3, p: Vec3) -> Vec3 {
    std::array::from_fn(|i| r[i][0] * p[0] + r[i][1] * p[1] + r[i][2] * p[2] + t[i])
}

/// The starts of [`Run::running_for_test`]: enough that it is still running when cancelled.
#[cfg(test)]
const RUNNING_STARTS: usize = 1000;

#[cfg(test)]
impl Run {
    /// A search that runs until cancelled (a long one of butane).
    pub fn running_for_test() -> Run {
        let model = tests::butane(ForceField::Uff);
        let settings = Settings {
            starts: RUNNING_STARTS,
            force_field: ForceField::Uff,
            ..Settings::default()
        };
        Run::start(&model, settings, &[], &[]).expect("search")
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn butane(force_field: ForceField) -> Model3d {
        three_d::generate_from_molfile(
            include_str!("../../tests/data/drawn/butane.mol"),
            force_field,
            Solvation::default(),
        )
        .expect("butane")
    }

    fn pentane(force_field: ForceField) -> Model3d {
        three_d::generate_from_molfile(
            include_str!("../../tests/data/drawn/pentane.mol"),
            force_field,
            Solvation::default(),
        )
        .expect("pentane")
    }

    fn search(model: &Model3d, settings: Settings) -> Run {
        let mut run = Run::start(model, settings, &[], &[]).expect("search starts");
        run.wait();
        assert!(run.error().is_none(), "{:?}", run.error());
        run
    }

    fn heavy_rmsd(a: &[Vec3], b: &[Vec3], heavy: &[usize]) -> f64 {
        let p: Vec<Vec3> = heavy.iter().map(|&i| a[i]).collect();
        let q: Vec<Vec3> = heavy.iter().map(|&i| b[i]).collect();
        molecule_optimizer_rs::core::geometry::kabsch_rmsd(&p, &q)
    }

    /// Butane has two conformers, anti and gauche (twice, mirror images): every method finds
    /// anti as the lowest, gauche above it, sorted, without duplicates.
    #[test]
    fn butane_has_anti_and_gauche() {
        let model = butane(ForceField::Mmff94);
        for method in Method::ALL {
            let run = search(
                &model,
                Settings {
                    method,
                    starts: 20,
                    force_field: ForceField::Mmff94,
                    ..Settings::default()
                },
            );
            let found = &run.conformers;
            assert!(found.len() >= 2, "{method:?}: {} conformers", found.len());
            assert!(
                found.windows(2).all(|w| w[0].energy <= w[1].energy),
                "{method:?}: sorted"
            );
            let gap = found[1].energy - found[0].energy;
            // MMFF94's anti–gauche gap is about 0.8 kcal/mol.
            assert!(
                (0.3..2.0).contains(&gap),
                "{method:?}: gauche {gap:.2} above anti"
            );
            let heavy = run.mol.heavy_atoms();
            for (i, a) in found.iter().enumerate() {
                assert_eq!(a.coords.len(), model.atoms.len());
                for b in &found[i + 1..] {
                    let same = heavy_rmsd(&a.coords, &b.coords, &heavy)
                        < run.settings.rmsd_threshold
                        && (a.energy - b.energy).abs() < ENERGY_TOLERANCE;
                    assert!(!same, "{method:?}: a duplicate");
                }
            }
            assert!(!run.was_cancelled());
            assert_eq!(run.progress().done, run.settings.total());
        }
    }

    /// The conformers are superposed on the model: the heavy atoms of the anti conformer of
    /// pentane lie close to where the model's are, not somewhere the embedder put them.
    #[test]
    fn conformers_are_superposed_on_the_model() {
        let model = pentane(ForceField::Uff);
        let run = search(
            &model,
            Settings {
                method: Method::Etkdg,
                starts: 10,
                force_field: ForceField::Uff,
                ..Settings::default()
            },
        );
        let centre = |coords: &[Vec3]| -> Vec3 {
            let heavy = run.mol.heavy_atoms();
            std::array::from_fn(|k| {
                heavy.iter().map(|&i| coords[i][k]).sum::<f64>() / heavy.len() as f64
            })
        };
        let model_coords: Vec<Vec3> = model.atoms.iter().map(|a| a.pos).collect();
        let (a, b) = (centre(&model_coords), centre(&run.conformers[0].coords));
        let shift = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        assert!(shift < 0.5, "centroid moved {shift:.2} Å");
        assert!(run.fits(&model));
    }

    /// Energies are the app's own: putting a conformer into the model and computing its
    /// energy gives what the search reported.
    #[test]
    fn energies_match_the_force_field() {
        let model = butane(ForceField::Uff);
        let run = search(
            &model,
            Settings {
                method: Method::RandomTorsion,
                starts: 8,
                force_field: ForceField::Uff,
                ..Settings::default()
            },
        );
        let mut placed = model.clone();
        crate::three_d::edit::set_coords(&mut placed, &run.conformers[0].coords);
        let energy =
            three_d::energy(&placed, ForceField::Uff, Solvation::default()).expect("energy");
        assert!(
            (energy - run.conformers[0].energy).abs() < 1e-3,
            "{energy} vs {}",
            run.conformers[0].energy
        );
    }

    /// Under GAFF2 too, whose charges are worked out once the search runs: its energies are the
    /// app's, and in a solvent they are screened.
    #[test]
    fn gaff2_energies_match_the_force_field() {
        let ff = ForceField::Gaff2;
        let model = three_d::generate_from_molfile(
            include_str!("../../tests/data/drawn/ethanol.mol"),
            ff,
            Solvation::default(),
        )
        .expect("ethanol");
        assert_eq!(model.force_field, ff);
        let water = Solvation {
            solvent: three_d::Solvent::Water,
            distance_dependent: false,
        };
        for solvation in [Solvation::default(), water] {
            let settings = Settings {
                starts: 6,
                force_field: ff,
                solvation,
                ..Settings::default()
            };
            let run = search(&model, settings);
            let best = &run.conformers[0];
            let mut placed = model.clone();
            crate::three_d::edit::set_coords(&mut placed, &best.coords);
            let energy = three_d::energy(&placed, ff, solvation).expect("energy");
            assert!(
                (energy - best.energy).abs() < 1e-2,
                "{energy} vs {}",
                best.energy
            );
            let other = if solvation.is_vacuum() {
                water
            } else {
                Solvation::default()
            };
            let screened = three_d::energy(&placed, ff, other).expect("energy");
            assert!((energy - screened).abs() > 0.1, "{energy} vs {screened}");
        }
    }

    /// Under AM1 too, from starts it can take: the embedder puts a salt's two ions on top of each
    /// other, where AM1 finds no solution or joins them.
    #[test]
    fn am1_searches_a_salt() {
        let ff = ForceField::Am1;
        let model = three_d::generate_from_molfile(
            include_str!("../../tests/data/drawn/ammonium_acetate.mol"),
            ff,
            Solvation::default(),
        )
        .expect("ammonium acetate");
        assert_eq!(model.force_field, ff);
        let settings = Settings {
            starts: 3,
            force_field: ff,
            ..Settings::default()
        };
        let run = search(&model, settings);
        assert_eq!(run.progress().failed, 0);
        for found in &run.conformers {
            assert!(found.converged);
            let mut placed = model.clone();
            crate::three_d::edit::set_coords(&mut placed, &found.coords);
            let energy = three_d::energy(&placed, ff, Solvation::default()).expect("energy");
            assert!(
                (energy - found.energy).abs() < 1e-2,
                "{energy} vs {}",
                found.energy
            );
            // C–C, C=O and C–O are still the only bonds between heavy atoms.
            let heavy: Vec<usize> = (0..placed.atoms.len())
                .filter(|&i| placed.atoms[i].element != "H")
                .collect();
            let close = heavy
                .iter()
                .flat_map(|&i| heavy.iter().map(move |&j| (i, j)))
                .filter(|&(i, j)| i < j && placed.distance(i, j) < 1.8)
                .count();
            assert_eq!(close, 3);
        }
    }

    /// A search in water minimises under MMFF with the charges screened by water's ε: its
    /// energies are the single points in water, not in a vacuum, and its SD file says so.
    #[test]
    fn energies_in_water_match_the_screened_force_field() {
        let water = Solvation {
            solvent: three_d::Solvent::Water,
            distance_dependent: false,
        };
        let model = three_d::generate_from_molfile(
            include_str!("../../tests/data/drawn/acetic_acid.mol"),
            ForceField::Mmff94,
            Solvation::default(),
        )
        .expect("acetic acid");
        let run = search(
            &model,
            Settings {
                method: Method::RandomTorsion,
                starts: 8,
                force_field: ForceField::Mmff94,
                solvation: water,
                ..Settings::default()
            },
        );
        let mut placed = model.clone();
        crate::three_d::edit::set_coords(&mut placed, &run.conformers[0].coords);
        let in_water = three_d::energy(&placed, ForceField::Mmff94, water).expect("energy");
        let in_vacuum =
            three_d::energy(&placed, ForceField::Mmff94, Solvation::default()).expect("energy");
        assert!(
            (in_water - run.conformers[0].energy).abs() < 1e-3,
            "{in_water} vs {}",
            run.conformers[0].energy
        );
        assert!(
            (in_water - in_vacuum).abs() > 0.1,
            "water {in_water}, vacuum {in_vacuum}"
        );
        assert!(run.to_sdf().contains("> <Solvent>\nwater (ε 78.4)\n"));
    }

    /// The SD file holds one record per conformer, each with its energy.
    #[test]
    fn sdf_holds_every_conformer() {
        let model = butane(ForceField::Uff);
        let run = search(
            &model,
            Settings {
                starts: 10,
                force_field: ForceField::Uff,
                ..Settings::default()
            },
        );
        let sdf = run.to_sdf();
        assert_eq!(sdf.matches("$$$$").count(), run.conformers.len());
        assert_eq!(sdf.matches("> <Energy>").count(), run.conformers.len());
    }

    /// Cancel ends a long search with most of its starts not run. Counted, not timed: the
    /// search shares its threads with those of the other tests, and can wait long for one.
    #[test]
    fn cancel_ends_a_search() {
        let mut run = Run::running_for_test();
        assert!(run.is_running());
        std::thread::sleep(Duration::from_millis(50));
        run.cancel();
        run.wait();
        assert!(!run.is_running());
        assert!(run.was_cancelled());
        let done = run.progress().done;
        assert!(done < RUNNING_STARTS, "{done}");
    }

    /// The 3D view's constraints hold in every conformer, whichever method: a fixed atom stays
    /// where it is in the model, a restrained dihedral (butane's C–C–C–C at gauche, 60°) and a
    /// restrained length keep their values, and the energies are the molecule's own.
    #[test]
    fn constraints_hold_in_every_conformer() {
        use crate::three_d::geom;
        let model = butane(ForceField::Uff);
        // Where the fixed atom must stay (within the molfile's precision: the search starts
        // from the model's molfile).
        let model_coords: Vec<Vec3> = model.atoms.iter().map(|a| a.pos).collect();
        // A hydrogen on C1 and one on C4, held 3.0 Å apart.
        let h = |carbon: usize| {
            model
                .bonds
                .iter()
                .find_map(|b| {
                    let other = if b.begin == carbon {
                        b.end
                    } else if b.end == carbon {
                        b.begin
                    } else {
                        return None;
                    };
                    (model.atoms[other].element == "H").then_some(other)
                })
                .expect("a hydrogen")
        };
        let (h1, h4) = (h(0), h(3));
        let constraints = [
            Constraint::Fix(0),
            Constraint::Torsion([0, 1, 2, 3], 60.0),
            Constraint::Distance([h1, h4], 3.0),
        ];
        for method in Method::ALL {
            let settings = Settings {
                method,
                starts: 12,
                force_field: ForceField::Uff,
                ..Settings::default()
            };
            let mut run = Run::start(&model, settings, &constraints, &[]).expect("search starts");
            run.wait();
            assert!(run.error().is_none(), "{method:?}: {:?}", run.error());
            assert!(!run.conformers.is_empty(), "{method:?}: no conformer");
            for c in &run.conformers {
                let moved = geom::distance(c.coords[0], model_coords[0]);
                assert!(
                    moved < 1e-3,
                    "{method:?}: the fixed atom moved {moved:.3} Å"
                );
                let torsion = geom::dihedral(c.coords[0], c.coords[1], c.coords[2], c.coords[3]);
                assert!(
                    geom::wrap_degrees(torsion - 60.0).abs() < 1.0,
                    "{method:?}: dihedral {torsion:.1}°"
                );
                let length = geom::distance(c.coords[h1], c.coords[h4]);
                assert!((length - 3.0).abs() < 0.05, "{method:?}: H–H {length:.3} Å");
                let mut placed = model.clone();
                crate::three_d::edit::set_coords(&mut placed, &c.coords);
                let energy = three_d::energy(&placed, ForceField::Uff, Solvation::default())
                    .expect("energy");
                assert!(
                    (energy - c.energy).abs() < 1e-3,
                    "{method:?}: {energy} vs {}",
                    c.energy
                );
            }
        }
    }
}
