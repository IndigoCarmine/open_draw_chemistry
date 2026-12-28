//! ２量体配座探索 (dimer conformational search): how two molecules sit against each other.
//!
//! The 3D model gives the molecules: one molecule is searched as two copies of itself (a
//! homodimer), two molecules as the pair they are (a heterodimer, or two copies drawn twice).
//! Each trial of the search ([`search`]) puts B against A at random and hops from minimum to
//! minimum, moving B as a rigid body or — in the alternating mode — turning the molecules' own
//! bonds in between, so the pose and the molecules' conformations are searched together. The
//! minima found are listed lowest energy first, each with
//!
//! - its binding energy, the dimer's energy less A's and B's alone at their best (the model's
//!   geometry minimised, or a lower conformer one of the trials came on);
//! - its interaction energy, the dimer's energy less A's and B's alone in the shapes they have
//!   in it: what holds them together, their strain left out.
//!
//! They can be grouped by structure ([`cluster`], k-means), and one put into the 3D model with
//! a click.
//!
//! Of two molecules, the user chooses which is B, the one moved: by default the one selected in
//! the 3D view ([`moving_first_by_default`]). The first trial starts from the model as it is,
//! so a molecule put in place by hand (Shift+drag in the 3D view) is searched from there.
//!
//! The 3D view's restraints hold through every minimisation: distances, angles and dihedrals
//! within a molecule or between the two (a hydrogen bond, say), and fixed atoms, which A may
//! have but not B (it moves as a whole). For two copies, A's restraints are copied onto B,
//! its fixed atoms not. The energies listed are the molecules' own, the restraints' penalty
//! given beside them. The dihedral interactions are part of the energy (copied onto B for two
//! copies).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use molecule_optimizer_rs::Molecule;
use molecule_optimizer_rs::calc::assembly::combine_molecules;
use molecule_optimizer_rs::tasks::{Engine, JobHandle};

use crate::three_d::geom::Vec3;
use crate::three_d::{self, Constraint, ForceField, Model3d, PeriodicTorsion, Solvation};

pub mod cluster;
pub mod pose;
pub mod rigid;
pub mod saved;
pub mod search;

pub use pose::{Parts, Pose};
pub use saved::SavedDimers;
pub use search::Fingerprint;

/// How the molecules may move while a minimum is sought. One a later version added reads as
/// the default (see [`crate::serde_compat`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(remote = "Self")]
pub enum Mode {
    /// B moves as a rigid body; both molecules keep the model's shape.
    Rigid,
    /// B's pose hops; every atom is minimised after each hop.
    Flexible,
    /// Hops of B's pose alternate with turns of the molecules' own bonds; every atom is
    /// minimised after each.
    #[default]
    Alternating,
}
crate::serde_compat::lenient_unit_enum!(Mode);

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Alternating, Mode::Flexible, Mode::Rigid];

    pub fn label(self) -> &'static str {
        match self {
            Mode::Rigid => t!("dimer.mode.rigid"),
            Mode::Flexible => t!("dimer.mode.flexible"),
            Mode::Alternating => t!("dimer.mode.alternating"),
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            Mode::Rigid => t!("dimer.mode.rigid_tip"),
            Mode::Flexible => t!("dimer.mode.flexible_tip"),
            Mode::Alternating => t!("dimer.mode.alternating_tip"),
        }
    }
}

/// What a search is asked to do. Serialised as a package saves it; a field left out is the
/// default's.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub mode: Mode,
    /// How many random placements (at least 1).
    pub trials: usize,
    /// Hops from each placement's first minimum.
    pub hops: usize,
    /// How close (Å) B's heavy atoms are brought to A's when placed.
    pub contact: f64,
    /// kT of the Metropolis criterion (kcal/mol): how readily a hop uphill is taken.
    pub temperature: f64,
    /// Two minima whose sorted distances differ by less than this (Å, RMS) are one.
    pub threshold: f64,
    /// Keep minima at most this far (kcal/mol) above the lowest; not finite keeps all
    /// (written `null`).
    #[serde(deserialize_with = "crate::conformer::saved::infinite_for_null")]
    pub energy_window: f64,
    pub force_field: ForceField,
    pub solvation: Solvation,
    /// The random stream's seed: the same seed, the same search.
    pub seed: u64,
    /// Of two molecules, B (the one moved) is the one holding the model's first atom (else
    /// the other). Not used for two copies.
    pub move_first: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            trials: 24,
            hops: 12,
            contact: 3.5,
            temperature: 0.6,
            threshold: 0.25,
            energy_window: 10.0,
            force_field: ForceField::default(),
            solvation: Solvation::default(),
            seed: 42,
            move_first: false,
        }
    }
}

impl Settings {
    pub(crate) fn window(&self) -> f64 {
        if self.energy_window.is_finite() && self.energy_window > 0.0 {
            self.energy_window
        } else {
            f64::INFINITY
        }
    }
}

/// One minimum found. Two are equal when everything but the fingerprint is (it is worked out
/// from the coordinates again when a saved search is read).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Found {
    /// The trial it came from.
    pub trial: usize,
    /// The dimer's atoms (the model's, then B's for two copies), A superposed on the model.
    pub coords: Vec<Vec3>,
    /// The dimer's energy (kcal/mol).
    pub energy: f64,
    /// The dimer's energy less A's and B's alone in their shapes here (kcal/mol).
    pub interaction: f64,
    pub converged: bool,
    /// The restraints' penalty at the minimum (kcal/mol), not part of `energy`.
    #[serde(default)]
    pub penalty: f64,
    #[serde(skip)]
    pub(crate) print: Fingerprint,
}

impl PartialEq for Found {
    fn eq(&self, other: &Self) -> bool {
        self.trial == other.trial
            && self.coords == other.coords
            && self.energy == other.energy
            && self.interaction == other.interaction
            && self.converged == other.converged
            && self.penalty == other.penalty
    }
}

/// How far a search has got.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    pub done: usize,
    pub failed: usize,
    pub total: usize,
    pub elapsed: Duration,
    pub left: Option<Duration>,
}

/// The molecules a model gives, or why it gives none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One molecule, searched as two copies.
    Copies,
    /// Two molecules.
    Pair,
}

/// What a dimer search can be made of `model`: two copies of its one molecule, or its two
/// molecules; a message why not otherwise.
pub fn kind_of(model: &Model3d) -> Result<Kind, String> {
    match crate::softcore::molecule_count(model) {
        0 => Err(t!("dimer.window.no_model").to_owned()),
        1 => Ok(Kind::Copies),
        2 => Ok(Kind::Pair),
        n => Err(t!("dimer.window.too_many", count = n)),
    }
}

/// The two molecules of `model` as a dimer's parts: B, the one moved, the one holding its first
/// atom when `move_first`, else the other. `None` unless it has exactly two.
pub fn parts_of(model: &Model3d, move_first: bool) -> Option<Parts> {
    let [first, second] = molecules_of(model)?;
    let heavy = model.atoms.iter().map(|a| a.element != "H").collect();
    Some(if move_first {
        Parts::new(second, first, heavy)
    } else {
        Parts::new(first, second, heavy)
    })
}

/// Which of `model`'s two molecules a dimer search moves unless the user says, in this
/// order: not one with fixed atoms among `constraints` (it cannot move as a whole); the one the
/// 3D view's selection (else its picked atoms) lies in, when it lies in one; not the one that
/// holds the anchor (the atom edits keep in place); else the second.
pub fn moving_first_by_default(
    model: &Model3d,
    edit: &three_d::edit::Edit3d,
    constraints: &[three_d::Constraint],
) -> bool {
    let Some([first, _]) = molecules_of(model) else {
        return false;
    };
    let in_first = |i: &usize| first.contains(i);
    let fixed = |inside: bool| {
        constraints
            .iter()
            .any(|c| matches!(c, three_d::Constraint::Fix(i) if in_first(i) == inside))
    };
    match (fixed(true), fixed(false)) {
        (true, false) => return false,
        (false, true) => return true,
        _ => {}
    }
    let chosen: Vec<usize> = if edit.selected.is_empty() {
        edit.picked.clone()
    } else {
        edit.selected.iter().copied().collect()
    };
    if !chosen.is_empty() {
        if chosen.iter().all(in_first) {
            return true;
        }
        if !chosen.iter().any(in_first) {
            return false;
        }
    }
    edit.anchor.is_some_and(|i| !in_first(&i))
}

/// The formula of `atoms` of `model`.
pub fn formula_of(model: &Model3d, atoms: &[usize]) -> String {
    let picked: Vec<three_d::Atom3d> = atoms.iter().map(|&i| model.atoms[i].clone()).collect();
    three_d::formula(&picked)
}

/// The atoms of `model`'s two molecules, the one holding its first atom first; `None` unless
/// it has exactly two.
fn molecules_of(model: &Model3d) -> Option<[Vec<usize>; 2]> {
    let graph = three_d::edit::graph(model);
    let n = model.atoms.len();
    let mut molecule = vec![usize::MAX; n];
    let mut count = 0;
    for start in 0..n {
        if molecule[start] != usize::MAX {
            continue;
        }
        let mut stack = vec![start];
        molecule[start] = count;
        while let Some(i) = stack.pop() {
            for &j in graph.neighbors(i) {
                if molecule[j] == usize::MAX {
                    molecule[j] = count;
                    stack.push(j);
                }
            }
        }
        count += 1;
    }
    if count != 2 {
        return None;
    }
    let of = |m: usize| (0..n).filter(|&i| molecule[i] == m).collect::<Vec<_>>();
    Some([of(0), of(1)])
}

/// The dimer of `model` set up for a search: the molecule, its parts, A and B alone.
pub(crate) struct Setup {
    pub kind: Kind,
    pub ab: Molecule,
    pub parts: Parts,
    pub a: Molecule,
    pub b: Molecule,
    pub identical: bool,
    /// The dihedral interactions of the dimer, of A and of B.
    pub terms: [Vec<PeriodicTorsion>; 3],
    /// The restraints the dimer is minimised under.
    pub constraints: Vec<Constraint>,
}

/// The sub-molecule of `mol` made of `atoms` (in that order), read back as a molfile so its
/// chemistry is perceived afresh.
fn extract(mol: &Molecule, atoms: &[usize]) -> Result<Molecule, String> {
    let mut map = vec![usize::MAX; mol.num_atoms()];
    let mut m = Molecule::new();
    for (k, &a) in atoms.iter().enumerate() {
        map[a] = k;
        m.add_atom(mol.atom(a).clone(), mol.coords[a]);
    }
    for b in mol.bonds() {
        if map[b.begin] != usize::MAX && map[b.end] != usize::MAX {
            let nb = m.add_bond(map[b.begin], map[b.end], b.order);
            m.bond_mut(nb).is_aromatic = b.is_aromatic;
        }
    }
    reread(&m)
}

fn reread(mol: &Molecule) -> Result<Molecule, String> {
    three_d::read_molfile(&three_d::molblock(mol, &mol.coords)).map_err(|e| e.to_string())
}

/// Whether A and B are one molecule with their atoms in one order.
fn same_molecule(mol: &Molecule, a: &[usize], b: &[usize]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut at = vec![usize::MAX; mol.num_atoms()];
    for (k, &i) in a.iter().enumerate() {
        at[i] = k;
    }
    for (k, &i) in b.iter().enumerate() {
        at[i] = k;
    }
    let elements = a
        .iter()
        .zip(b)
        .all(|(&i, &j)| mol.atom(i).atomic_num == mol.atom(j).atomic_num);
    let in_a: std::collections::BTreeSet<usize> = a.iter().copied().collect();
    let bonds = |inside: bool| -> Vec<(usize, usize)> {
        let mut v: Vec<(usize, usize)> = mol
            .bonds()
            .iter()
            .filter(|bd| in_a.contains(&bd.begin) == inside)
            .map(|bd| {
                let (x, y) = (at[bd.begin], at[bd.end]);
                (x.min(y), x.max(y))
            })
            .collect();
        v.sort_unstable();
        v
    };
    elements && bonds(true) == bonds(false)
}

impl Setup {
    /// The dimer of the structure `molfile` (a model's) holds, with the dihedral interactions
    /// `terms` and the restraints `constraints` of it; of two molecules, B the one holding its
    /// first atom when `move_first`. Refused when B would have a fixed atom.
    pub(crate) fn of(
        molfile: &str,
        terms: &[PeriodicTorsion],
        constraints: &[Constraint],
        move_first: bool,
    ) -> Result<Setup, String> {
        let full = three_d::read_molfile(molfile).map_err(|e| e.to_string())?;
        let kind = match three_d::fragment_count(&full) {
            0 => return Err(t!("dimer.window.no_model").to_owned()),
            1 => Kind::Copies,
            2 => Kind::Pair,
            n => return Err(t!("dimer.window.too_many", count = n)),
        };
        let n = full.num_atoms();
        let heavy_of = |mol: &Molecule| -> Vec<bool> {
            (0..mol.num_atoms())
                .map(|i| mol.atom(i).atomic_num != 1)
                .collect()
        };
        match kind {
            Kind::Copies => {
                let ab = reread(&combine_molecules(&[(full.clone(), 2)]))?;
                let parts = Parts {
                    a: (0..n).collect(),
                    b: (n..2 * n).collect(),
                    heavy: heavy_of(&ab),
                };
                let mut doubled: Vec<PeriodicTorsion> = terms.to_vec();
                doubled.extend(terms.iter().map(|t| PeriodicTorsion {
                    atoms: t.atoms.map(|i| i + n),
                    ..*t
                }));
                // A's restraints, and B's copies of them but for the fixed atoms: B moves.
                let shifted: Vec<Option<usize>> = (0..n).map(|i| Some(i + n)).collect();
                let mut held: Vec<Constraint> = constraints
                    .iter()
                    .filter(|c| c.is_valid_for(n))
                    .copied()
                    .collect();
                held.extend(
                    held.clone()
                        .iter()
                        .filter(|c| !matches!(c, Constraint::Fix(_)))
                        .filter_map(|c| c.remapped(&shifted)),
                );
                Ok(Setup {
                    kind,
                    ab,
                    parts,
                    a: full.clone(),
                    b: full,
                    identical: true,
                    terms: [doubled, terms.to_vec(), terms.to_vec()],
                    constraints: held,
                })
            }
            Kind::Pair => {
                let mut fragments = full.fragments();
                fragments.sort_by_key(|f| f.iter().copied().min());
                if move_first {
                    fragments.swap(0, 1);
                }
                let (mut a, mut b) = (fragments[0].clone(), fragments[1].clone());
                a.sort_unstable();
                b.sort_unstable();
                let held: Vec<Constraint> = constraints
                    .iter()
                    .filter(|c| c.is_valid_for(n))
                    .copied()
                    .collect();
                if held
                    .iter()
                    .any(|c| matches!(c, Constraint::Fix(i) if b.contains(i)))
                {
                    return Err(t!("dimer.window.fixed_moving").to_owned());
                }
                let local = |atoms: &[usize]| -> Vec<Option<usize>> {
                    let mut map = vec![None; n];
                    for (k, &i) in atoms.iter().enumerate() {
                        map[i] = Some(k);
                    }
                    map
                };
                let (map_a, map_b) = (local(&a), local(&b));
                let identical = same_molecule(&full, &a, &b);
                Ok(Setup {
                    kind,
                    parts: Parts {
                        heavy: heavy_of(&full),
                        a: a.clone(),
                        b: b.clone(),
                    },
                    a: extract(&full, &a)?,
                    b: extract(&full, &b)?,
                    ab: full,
                    identical,
                    terms: [
                        terms.to_vec(),
                        terms.iter().filter_map(|t| t.remapped(&map_a)).collect(),
                        terms.iter().filter_map(|t| t.remapped(&map_b)).collect(),
                    ],
                    constraints: held,
                })
            }
        }
    }
}

type Handle = JobHandle<search::Outcome, search::Snapshot>;

static RUNS: AtomicU64 = AtomicU64::new(0);

/// A dimer search of one model, running or done.
pub struct Run {
    id: u64,
    handle: Option<Handle>,
    system: Arc<search::System>,
    kind: Kind,
    /// The model's molfile and elements, to save the search and to tell whether the model is
    /// still the structure searched.
    molfile: String,
    elements: Vec<String>,
    /// The dihedral interactions the search was run with (the model's).
    terms: Vec<PeriodicTorsion>,
    /// The restraints the search was run with (the model's).
    constraints: Vec<Constraint>,
    pub settings: Settings,
    /// The unique minima, lowest energy first, A superposed on the model.
    pub dimers: Vec<Found>,
    /// A's and B's reference energies (NaN until known).
    reference: [f64; 2],
    completed: usize,
    failed: usize,
    cancelled: bool,
    error: Option<String>,
    started: Instant,
    elapsed: Option<Duration>,
    seen: u64,
}

impl Run {
    /// Start searching the dimers of `model` in the background, with the dihedral interactions
    /// `terms` in the energy and the restraints `constraints` held.
    pub fn start(
        model: &Model3d,
        settings: Settings,
        terms: &[PeriodicTorsion],
        constraints: &[Constraint],
    ) -> Result<Run, String> {
        kind_of(model)?;
        let (mut system, kind) = Self::system(&model.molfile, &settings, terms, constraints)?;
        if system.ab.num_atoms() != model.atoms.len() * if kind == Kind::Copies { 2 } else { 1 } {
            return Err(three_d::Error::Unreadable.to_string());
        }
        // From the model's coordinates as they are, not as the molfile rounds them: fixed
        // atoms stay exactly where they are, and so does A in a rigid search.
        let exact = three_d::edit::coords(model);
        system.start = match kind {
            Kind::Copies => exact.iter().chain(&exact).copied().collect(),
            Kind::Pair => exact,
        };
        let system = Arc::new(system);
        let job = system.clone();
        let handle = Engine::global().spawn(
            search::Snapshot {
                reference: [f64::NAN; 2],
                ..Default::default()
            },
            settings.trials.max(1),
            move |ctx| search::run(job, settings, ctx),
        );
        Ok(Run {
            id: RUNS.fetch_add(1, Ordering::Relaxed),
            handle: Some(handle),
            system,
            kind,
            molfile: model.molfile.clone(),
            elements: model.atoms.iter().map(|a| a.element.clone()).collect(),
            terms: terms.to_vec(),
            constraints: constraints.to_vec(),
            settings,
            dimers: Vec::new(),
            reference: [f64::NAN; 2],
            completed: 0,
            failed: 0,
            cancelled: false,
            error: None,
            started: Instant::now(),
            elapsed: None,
            seen: 0,
        })
    }

    fn system(
        molfile: &str,
        settings: &Settings,
        terms: &[PeriodicTorsion],
        constraints: &[Constraint],
    ) -> Result<(search::System, Kind), String> {
        let setup = Setup::of(molfile, terms, constraints, settings.move_first)?;
        let kind = setup.kind;
        let field = |mol: &Molecule, terms: &[PeriodicTorsion], constraints: &[Constraint]| {
            three_d::field_for_job(
                mol,
                settings.force_field,
                settings.solvation,
                constraints,
                terms,
            )
            .map_err(|e| e.to_string())
        };
        let held = if setup.constraints.is_empty() {
            None
        } else {
            Some(field(&setup.ab, &setup.terms[0], &setup.constraints)?)
        };
        let fields = [
            field(&setup.ab, &setup.terms[0], &[])?,
            field(&setup.a, &setup.terms[1], &[])?,
            field(&setup.b, &setup.terms[2], &[])?,
        ];
        let fixed: Vec<usize> = setup
            .constraints
            .iter()
            .filter_map(|c| match *c {
                Constraint::Fix(i) => Some(i),
                _ => None,
            })
            .collect();
        Ok((
            search::System::new(
                setup.ab,
                setup.parts,
                setup.a,
                setup.b,
                setup.identical,
                (settings.force_field, fields),
                search::Held {
                    field: held,
                    fixed,
                    from_model: kind == Kind::Pair,
                },
            ),
            kind,
        ))
    }

    /// Whether the search held restraints.
    pub fn has_restraints(&self) -> bool {
        !self.constraints.is_empty()
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Whether A and B are one molecule.
    pub fn identical(&self) -> bool {
        self.system.identical
    }

    /// The formulas of A and B.
    pub fn formulas(&self) -> [String; 2] {
        [self.system.a.formula(), self.system.b.formula()]
    }

    pub fn parts(&self) -> &Parts {
        &self.system.parts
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

    /// Take in what the search has done since last asked. Whether anything changed.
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

    fn take(&mut self, snapshot: &search::Snapshot) {
        self.completed = snapshot.completed;
        self.failed = snapshot.failed;
        self.reference = snapshot.reference;
        self.dimers = snapshot
            .found
            .iter()
            .map(|f| Found {
                coords: self.system.superposed(&f.coords),
                ..f.clone()
            })
            .collect();
    }

    /// Block until the search ends (tests).
    pub fn wait(&mut self) {
        while self.is_running() {
            self.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn progress(&self) -> Progress {
        let total = self.settings.trials.max(1);
        let done = (self.completed + self.failed).min(total);
        let elapsed = self.elapsed.unwrap_or_else(|| self.started.elapsed());
        let left = (self.is_running() && done > 0 && done < total)
            .then(|| elapsed.mul_f64((total - done) as f64 / done as f64));
        Progress {
            done,
            failed: self.failed,
            total,
            elapsed,
            left,
        }
    }

    /// The binding energy of `found` (kcal/mol): its energy less A's and B's reference
    /// energies; NaN until those are known.
    pub fn binding(&self, found: &Found) -> f64 {
        found.energy - self.reference[0] - self.reference[1]
    }

    /// The dimers' clusters by structure ([`cluster::cluster`]): into `k`, or as many as fit
    /// best when `None`.
    pub fn clusters(&self, k: Option<usize>) -> Option<cluster::Clusters> {
        let prints: Vec<&search::Fingerprint> = self.dimers.iter().map(|d| &d.print).collect();
        cluster::cluster(&prints, k)
    }

    /// B's pose in A's frame in `found`.
    pub fn pose(&self, found: &Found) -> Pose {
        self.system.parts.pose(&found.coords)
    }

    /// Whether `model` is the structure searched, or the dimer made of it (two copies put into
    /// it already): a dimer can be put into it.
    pub fn fits(&self, model: &Model3d) -> bool {
        let elements: Vec<&str> = model.atoms.iter().map(|a| a.element.as_str()).collect();
        let searched: Vec<&str> = self.elements.iter().map(String::as_str).collect();
        if elements == searched {
            return true;
        }
        self.kind == Kind::Copies
            && elements.len() == 2 * searched.len()
            && elements[..searched.len()] == searched[..]
            && elements[searched.len()..] == searched[..]
    }

    /// The model `found` makes: the dimer's atoms and bonds at its coordinates, with its
    /// energy, under the search's force field and solvent.
    pub fn model_of(&self, found: &Found) -> Model3d {
        three_d::assemble(
            &self.system.ab,
            &found.coords,
            self.settings.force_field,
            self.settings.solvation.under(self.settings.force_field),
            found.energy,
        )
    }

    /// Every minimum as one SD file, lowest energy first, with its energies as data fields.
    pub fn to_sdf(&self) -> String {
        let lowest = self.dimers.first().map_or(0.0, |d| d.energy);
        let force_field = self.settings.force_field.id();
        let solvent = self
            .settings
            .solvation
            .under(self.settings.force_field)
            .label();
        self.dimers
            .iter()
            .enumerate()
            .map(|(rank, d)| {
                let pose = self.pose(d);
                three_d::sdf_record(
                    &self.system.ab,
                    &d.coords,
                    &[
                        ("Dimer", (rank + 1).to_string()),
                        ("Energy", format!("{:.4}", d.energy)),
                        ("RelativeEnergy", format!("{:.4}", d.energy - lowest)),
                        ("BindingEnergy", format!("{:.4}", self.binding(d))),
                        ("InteractionEnergy", format!("{:.4}", d.interaction)),
                        ("RestraintEnergy", format!("{:.4}", d.penalty)),
                        ("CentreDistance", format!("{:.3}", pose.centres)),
                        ("EnergyUnit", three_d::ENERGY_UNIT.to_owned()),
                        ("ForceField", force_field.to_owned()),
                        ("Solvent", solvent.clone()),
                    ],
                )
            })
            .collect()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
const RUNNING_TRIALS: usize = 1000;

#[cfg(test)]
impl Run {
    /// A search that runs until cancelled.
    pub fn running_for_test() -> Run {
        let model = tests::molecule("ethanol", ForceField::Uff);
        let settings = Settings {
            trials: RUNNING_TRIALS,
            force_field: ForceField::Uff,
            ..Settings::default()
        };
        Run::start(&model, settings, &[], &[]).expect("search")
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn molecule(name: &str, force_field: ForceField) -> Model3d {
        let molfile = match name {
            "ethanol" => include_str!("../../tests/data/drawn/ethanol.mol"),
            "butane" => include_str!("../../tests/data/drawn/butane.mol"),
            "benzene" => include_str!("../../tests/data/drawn/benzene.mol"),
            "acetic_acid" => include_str!("../../tests/data/drawn/acetic_acid.mol"),
            "ammonium_acetate" => include_str!("../../tests/data/drawn/ammonium_acetate.mol"),
            other => panic!("no {other}"),
        };
        three_d::generate_from_molfile(molfile, force_field, Solvation::default()).expect(name)
    }

    pub(crate) fn search(model: &Model3d, settings: Settings) -> Run {
        let mut run = Run::start(model, settings, &[], &[]).expect("search starts");
        run.wait();
        assert!(run.error().is_none(), "{:?}", run.error());
        run
    }

    fn quick(mode: Mode, force_field: ForceField) -> Settings {
        Settings {
            mode,
            trials: 6,
            hops: 4,
            force_field,
            ..Settings::default()
        }
    }

    /// Two benzenes hold together: every mode finds minima below the two apart, sorted, A
    /// where the model's is, and no two the same.
    #[test]
    fn benzene_dimer_binds() {
        let model = molecule("benzene", ForceField::Mmff94);
        for mode in Mode::ALL {
            let run = search(&model, quick(mode, ForceField::Mmff94));
            assert_eq!(run.kind(), Kind::Copies);
            assert!(run.identical());
            let found = &run.dimers;
            assert!(!found.is_empty(), "{mode:?}: nothing found");
            assert!(found.windows(2).all(|w| w[0].energy <= w[1].energy));
            let best = &found[0];
            assert_eq!(best.coords.len(), 2 * model.atoms.len());
            let binding = run.binding(best);
            assert!(binding < -1.0, "{mode:?}: binding {binding:.2}");
            assert!(best.interaction < -1.0, "{mode:?}: {}", best.interaction);
            // A is superposed on the model.
            for (k, atom) in model.atoms.iter().enumerate() {
                if atom.element != "H" {
                    let d = three_d::geom::distance(best.coords[k], atom.pos);
                    assert!(d < 0.3, "{mode:?}: atom {k} {d:.2} Å away");
                }
            }
            for (i, a) in found.iter().enumerate() {
                for b in &found[i + 1..] {
                    let same = (a.energy - b.energy).abs() < search::ENERGY_TOLERANCE
                        && a.print.matches(&b.print, run.settings.threshold);
                    assert!(!same, "{mode:?}: a duplicate");
                }
            }
            assert!(!run.was_cancelled());
            assert_eq!(run.progress().done, 6);
        }
    }

    /// The energies are the force field's: the dimer put into a model has the energy listed,
    /// and in the rigid mode the binding energy is the interaction energy (the molecules keep
    /// the model's shape).
    #[test]
    fn energies_match_the_force_field() {
        for (ff, mode) in [
            (ForceField::Uff, Mode::Rigid),
            (ForceField::Uff, Mode::Alternating),
            (ForceField::Gaff2, Mode::Rigid),
            (ForceField::Am1, Mode::Rigid),
        ] {
            let model = molecule("acetic_acid", ff);
            let run = search(&model, quick(mode, ff));
            let best = &run.dimers[0];
            let dimer = run.model_of(best);
            let energy = three_d::energy(&dimer, ff, Solvation::default()).expect("energy");
            assert!(
                (energy - best.energy).abs() < 1e-2,
                "{mode:?}: {energy} vs {}",
                best.energy
            );
            if mode == Mode::Rigid {
                assert!((run.binding(best) - best.interaction).abs() < 1e-6);
            } else {
                assert!(run.binding(best) >= best.interaction - 1e-6);
            }
        }
    }

    /// The same seed gives the same search.
    #[test]
    fn a_seed_repeats_the_search() {
        let model = molecule("acetic_acid", ForceField::Uff);
        let one = search(&model, quick(Mode::Flexible, ForceField::Uff));
        let two = search(&model, quick(Mode::Flexible, ForceField::Uff));
        let energies = |r: &Run| r.dimers.iter().map(|d| d.energy).collect::<Vec<_>>();
        assert_eq!(energies(&one), energies(&two));
    }

    /// Two molecules in the model are searched as they are: the dimer's atoms are the
    /// model's, in its order.
    #[test]
    fn a_pair_is_searched_as_it_is() {
        let model = molecule("ammonium_acetate", ForceField::Mmff94);
        let run = search(&model, quick(Mode::Alternating, ForceField::Mmff94));
        assert_eq!(run.kind(), Kind::Pair);
        assert!(!run.identical());
        let best = &run.dimers[0];
        assert_eq!(best.coords.len(), model.atoms.len());
        assert!(run.fits(&model));
        // An ion pair holds together strongly.
        assert!(best.interaction < -20.0, "{}", best.interaction);
    }

    /// The alternating mode turns the molecules' own bonds: among butane dimers some have a
    /// monomer out of the model's anti conformation.
    #[test]
    fn alternating_turns_bonds() {
        use crate::three_d::geom;
        let model = molecule("butane", ForceField::Uff);
        let run = search(
            &model,
            Settings {
                trials: 4,
                hops: 10,
                ..quick(Mode::Alternating, ForceField::Uff)
            },
        );
        let n = model.atoms.len();
        let carbons: Vec<usize> = (0..n).filter(|&i| model.atoms[i].element == "C").collect();
        let dihedral = |c: &[Vec3], off: usize| {
            let [a, b, cc, d] = [0, 1, 2, 3].map(|k| c[carbons[k] + off]);
            geom::dihedral(a, b, cc, d).abs()
        };
        let gauche = run
            .dimers
            .iter()
            .any(|d| dihedral(&d.coords, 0) < 120.0 || dihedral(&d.coords, n) < 120.0);
        assert!(gauche, "no monomer left anti");
    }

    /// Of two molecules, the one chosen moves and the other's fixed atom stays where the
    /// model has it; a distance restraint between them holds at every dimer, its penalty
    /// beside energies that are the molecules' own. The restraints are saved with the search.
    #[test]
    fn a_pair_holds_its_restraints_and_moves_the_chosen_molecule() {
        use three_d::geom;
        let model = molecule("ammonium_acetate", ForceField::Mmff94);
        // Atom 0 is the ammonium N (the first molecule), 1–4 acetate's C, C, O, O.
        let constraints = [Constraint::Fix(1), Constraint::Distance([0, 4], 4.0)];
        let settings = Settings {
            move_first: true,
            ..quick(Mode::Flexible, ForceField::Mmff94)
        };
        let mut run = Run::start(&model, settings, &[], &constraints).expect("starts");
        run.wait();
        assert!(run.error().is_none(), "{:?}", run.error());
        assert!(run.has_restraints());
        assert!(run.parts().b.contains(&0) && run.parts().a.contains(&1));
        assert!(!run.dimers.is_empty());
        for d in &run.dimers {
            let held = geom::distance(d.coords[0], d.coords[4]);
            assert!((held - 4.0).abs() < 0.1, "N…O {held:.3}");
            assert_eq!(d.coords[1], model.atoms[1].pos, "the fixed atom stays");
            assert!(d.penalty >= -1e-9, "{}", d.penalty);
        }
        let best = &run.dimers[0];
        let energy = three_d::energy(
            &run.model_of(best),
            ForceField::Mmff94,
            Solvation::default(),
        )
        .expect("energy");
        assert!(
            (energy - best.energy).abs() < 1e-2,
            "{energy} vs {}",
            best.energy
        );

        let saved = run.to_saved().unwrap();
        let back = SavedDimers::from_meta(&saved.meta_json()).unwrap();
        assert_eq!(back.constraints, constraints);
        assert!(Run::from_saved(back).unwrap().has_restraints());

        // The fixed atom is in the molecule that would move the other way round.
        let refused = Run::start(
            &model,
            Settings {
                move_first: false,
                ..settings
            },
            &[],
            &constraints,
        );
        assert_eq!(
            refused.err().as_deref(),
            Some(t!("dimer.window.fixed_moving"))
        );
    }

    /// Two copies: a restraint of the molecule holds in both copies.
    #[test]
    fn two_copies_hold_the_molecules_restraint() {
        use three_d::geom;
        let model = molecule("butane", ForceField::Uff);
        let n = model.atoms.len();
        let constraints = [Constraint::Torsion([0, 1, 2, 3], 70.0)];
        let mut run = Run::start(
            &model,
            Settings {
                trials: 2,
                hops: 4,
                ..quick(Mode::Alternating, ForceField::Uff)
            },
            &[],
            &constraints,
        )
        .expect("starts");
        run.wait();
        assert!(!run.dimers.is_empty());
        for d in &run.dimers {
            for shift in [0, n] {
                let [a, b, c, e] = [0, 1, 2, 3].map(|i| d.coords[i + shift]);
                let phi = geom::dihedral(a, b, c, e);
                assert!((phi - 70.0).abs() < 3.0, "copy at {shift}: {phi:.1}°");
            }
        }
    }

    /// The molecule moved by default: the one the selection (else the picked atoms) lies in,
    /// else the one without fixed atoms, else the second.
    #[test]
    fn the_molecule_moved_by_default() {
        let model = molecule("ammonium_acetate", ForceField::Uff);
        let mut edit = three_d::edit::Edit3d::default();
        assert!(!moving_first_by_default(&model, &edit, &[]));
        assert!(moving_first_by_default(
            &model,
            &edit,
            &[Constraint::Fix(2)]
        ));
        assert!(!moving_first_by_default(
            &model,
            &edit,
            &[Constraint::Fix(0), Constraint::Fix(2)]
        ));
        edit.picked = vec![0];
        assert!(moving_first_by_default(&model, &edit, &[]));
        edit.selected.insert(2);
        assert!(
            !moving_first_by_default(&model, &edit, &[]),
            "the selection first"
        );
        assert!(
            moving_first_by_default(&model, &edit, &[Constraint::Fix(2)]),
            "a fixed atom before the selection"
        );
        edit.selected.insert(0);
        assert!(
            moving_first_by_default(&model, &edit, &[Constraint::Fix(2)]),
            "both: fixed"
        );
        edit.selected.clear();
        edit.picked.clear();
        edit.anchor = Some(0);
        assert!(
            !moving_first_by_default(&model, &edit, &[]),
            "not the anchor's"
        );
        edit.anchor = Some(2);
        assert!(moving_first_by_default(&model, &edit, &[]));
        let a = parts_of(&model, false).unwrap();
        let b = parts_of(&model, true).unwrap();
        assert_eq!((a.a.clone(), a.b.clone()), (b.b, b.a));
        assert!(a.a.contains(&0));
        assert_eq!(formula_of(&model, &a.a), "H4N");
    }

    #[test]
    fn three_molecules_are_refused() {
        let model = molecule("ethanol", ForceField::Uff);
        let mut three = model.clone();
        for shift in [5.0, 10.0] {
            let n = three.atoms.len();
            three
                .atoms
                .extend(model.atoms.iter().map(|a| three_d::Atom3d {
                    element: a.element.clone(),
                    pos: [a.pos[0] + shift, a.pos[1], a.pos[2]],
                }));
            three
                .bonds
                .extend(model.bonds.iter().map(|b| three_d::Bond3d {
                    begin: b.begin + n,
                    end: b.end + n,
                    order: b.order,
                }));
        }
        assert!(kind_of(&three).is_err());
    }

    /// Counted, not timed: the search shares its threads with those of the other tests, and can
    /// wait long for one.
    #[test]
    fn cancel_ends_a_search() {
        let mut run = Run::running_for_test();
        std::thread::sleep(Duration::from_millis(50));
        run.cancel();
        run.wait();
        assert!(!run.is_running());
        assert!(run.was_cancelled());
        let done = run.progress().done;
        assert!(done < RUNNING_TRIALS, "{done}");
    }

    #[test]
    fn sdf_holds_every_dimer() {
        let model = molecule("ethanol", ForceField::Uff);
        let run = search(&model, quick(Mode::Rigid, ForceField::Uff));
        let sdf = run.to_sdf();
        assert_eq!(sdf.matches("$$$$").count(), run.dimers.len());
        assert_eq!(sdf.matches("> <BindingEnergy>").count(), run.dimers.len());
    }
}
