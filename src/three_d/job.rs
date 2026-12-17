//! A document's 3D model and the background work that produces it.
//!
//! Generating or minimising takes from a fraction of a second to many seconds, so it runs on
//! its own thread and the UI polls for the result each frame ([`Job::poll`]). Work only starts
//! when asked for: the model is not rebuilt as the drawing changes, it is marked stale
//! ([`Job::is_stale`]) until the user regenerates it.
//!
//! The model can also be edited by hand ([`Job::edit`], see [`super::edit`]); after an edit the
//! energy of the new geometry is recomputed in the background too.
//!
//! Generating again over a model replaces it as one step of that edit history, so it can be
//! undone; a generation that fails leaves the model there as it was.

use std::sync::mpsc::{self, Receiver, TryRecvError};

use chembuider_rs::{Config, Molecule};

use super::part::{self, Scope};
use super::{Edit3d, Error, ForceField, Model3d, Saved3d, Solvation};

/// What a [`Job`] is busy with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    /// Building a model from the drawing.
    Generate,
    /// Minimising the current model further.
    Optimize,
}

impl Task {
    /// The task in progress, for the UI.
    pub fn running_label(self) -> &'static str {
        match self {
            Task::Generate => t!("three_d.job.generating"),
            Task::Optimize => t!("three_d.job.optimizing"),
        }
    }
}

#[derive(Debug, Default)]
pub enum JobState {
    /// Nothing generated yet.
    #[default]
    Idle,
    /// Work in progress on a background thread.
    Running(Task),
    Done(Model3d),
    /// The last attempt failed, with a message for the user.
    Failed(String),
}

/// A document's 3D state: the model (or the work towards one) and the force field and solvent
/// chosen.
#[derive(Debug, Default)]
pub struct Job {
    pub state: JobState,
    /// The force field the next generation or optimisation uses.
    pub force_field: ForceField,
    /// The solvent the next generation or optimisation screens MMFF's charges by.
    pub solvation: Solvation,
    /// Hand edits of the model: selection, restraints and the undo history, and where the
    /// model came from ([`Origin`]).
    pub edit: Edit3d,
    /// Where the running work's result arrives.
    result: Option<Receiver<Result<Model3d, Error>>>,
    /// The model being optimised, still shown (and restored if the optimisation fails).
    previous: Option<Model3d>,
    /// The model a running generation is to replace, held back meanwhile (a generation shows
    /// no model): the new one replaces it as a step of the history, or if the generation fails
    /// it is put back as it was.
    replaced: Option<Model3d>,
    /// Where the model being generated comes from, its [`Origin`] once it arrives.
    next_origin: Option<Origin>,
    /// A message for the status bar that the next [`Job::poll`] returns: why a regeneration
    /// failed when the model it was to replace is kept.
    notice: Option<String>,
    /// The energy being computed for an edited geometry, with the edit revision it is for.
    energy: Option<(u64, Receiver<Result<f64, Error>>)>,
}

/// Where a model came from: the part of the drawing it was generated from and which drawing
/// atom each of its atoms is. It goes with the model, so it is kept in the edit history
/// ([`Edit3d`]): undoing a regeneration brings back the old model's origin with the model.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Origin {
    /// The drawing (or the part of it, see [`Job::scope`]) the model was generated from, as
    /// chemistry and geometry ([`part::structure`]), to tell when that has since changed.
    source: Option<Molecule>,
    /// The part of the drawing the model is of: the molecules holding these atoms, or the
    /// whole drawing for `None`.
    scope: Option<Scope>,
    /// The drawing atom each of the generated model's first atoms is (see
    /// [`super::molfile::atom_sources`]); `None` for a model not generated from the drawing
    /// (read from a file, say).
    atom_sources: Option<Vec<Option<u32>>>,
    /// The generated model's atoms and bonds as it came: [`Self::atom_sources`] holds while the
    /// model still has them (an optimisation moves atoms; deleting some renumbers the rest).
    generated: Option<Topology>,
}

/// A model's elements and bonds (each atom pair, lower index first, sorted): what stays the
/// same while only its geometry changes.
type Topology = (Vec<String>, Vec<(usize, usize)>);

fn topology(model: &Model3d) -> Topology {
    let mut bonds: Vec<(usize, usize)> = model
        .bonds
        .iter()
        .map(|b| (b.begin.min(b.end), b.begin.max(b.end)))
        .collect();
    bonds.sort_unstable();
    (
        model.atoms.iter().map(|a| a.element.clone()).collect(),
        bonds,
    )
}

impl Job {
    /// A job already holding `model` (read from a file rather than generated) as the model of
    /// `drawing`, so it is not stale until the drawing's structure is edited.
    pub fn with_model(model: Model3d, drawing: &Molecule) -> Self {
        let mut edit = Edit3d::default();
        edit.origin.source = Some(part::structure(drawing, None));
        Self {
            force_field: model.force_field,
            solvation: model.solvation,
            state: JobState::Done(model),
            edit,
            ..Self::default()
        }
    }

    /// What a package saves of the job ([`Saved3d`]): the finished model, or while one is
    /// being optimised the model shown meanwhile (as it was before). The running task is
    /// returned when its work is not in what is saved, for the caller to say so: a
    /// generation (nothing is saved then) or an optimisation.
    pub fn to_saved(&self) -> (Option<Saved3d>, Option<Task>) {
        let running = match self.state {
            JobState::Running(task) => Some(task),
            _ => None,
        };
        // While a generation runs, the model it is to replace is saved: the file keeps the work
        // that is there rather than losing it to one that has not arrived (its history and
        // origin are still the old model's).
        let Some(model) = self.shown_model().or(self.replaced.as_ref()) else {
            return (None, running);
        };
        let saved = Saved3d {
            model: model.clone(),
            force_field: self.force_field,
            solvation: self.solvation,
            source: self.edit.origin.source.clone(),
            scope: self.edit.origin.scope.clone(),
            atom_sources: self.sources_of(model).map(<[_]>::to_vec),
            constraints: self.edit.constraints.clone(),
            anchor: self.edit.anchor,
            use_constraints: self.edit.use_constraints,
            lock_on_set: self.edit.lock_on_set,
            torsion_terms: self.edit.torsion_terms.clone(),
            use_torsion_terms: self.edit.use_torsion_terms,
            energy_stale: self.edit.energy_stale,
        };
        (Some(saved), running)
    }

    /// A job holding the model `saved` (see [`Job::to_saved`]): of the same part of the
    /// drawing, stale or current as it was, with its restraints. A stale energy is computed
    /// again by the next [`Job::poll`].
    pub fn from_saved(saved: Saved3d) -> Self {
        let Saved3d {
            model,
            force_field,
            solvation,
            source,
            scope,
            atom_sources,
            constraints,
            anchor,
            use_constraints,
            lock_on_set,
            torsion_terms,
            use_torsion_terms,
            energy_stale,
        } = saved;
        let mut edit = Edit3d::default();
        edit.constraints = constraints;
        edit.anchor = anchor;
        edit.use_constraints = use_constraints;
        edit.lock_on_set = lock_on_set;
        edit.torsion_terms = torsion_terms;
        edit.use_torsion_terms = use_torsion_terms;
        edit.energy_stale = energy_stale;
        edit.origin = Origin {
            generated: atom_sources.as_ref().map(|_| topology(&model)),
            atom_sources,
            source,
            scope,
        };
        Self {
            state: JobState::Done(model),
            force_field,
            solvation,
            edit,
            ..Self::default()
        }
    }

    /// Whether what [`Job::to_saved`] would save differs from `saved` in what the user made:
    /// the model's atoms, bonds and geometry, the force field and solvent it was made in, and
    /// the restraints, dihedral interactions, fixed atom and switches. Not the energy, which
    /// follows the geometry (and is recomputed in the background after an edit, or after
    /// opening).
    pub fn differs_from(&self, saved: Option<&Saved3d>) -> bool {
        match (self.shown_model(), saved) {
            (None, None) => false,
            (Some(model), Some(saved)) => {
                let m = &saved.model;
                model.atoms != m.atoms
                    || model.bonds != m.bonds
                    || model.molfile != m.molfile
                    || model.force_field != m.force_field
                    || model.solvation != m.solvation
                    || self.edit.constraints != saved.constraints
                    || self.edit.anchor != saved.anchor
                    || self.edit.use_constraints != saved.use_constraints
                    || self.edit.lock_on_set != saved.lock_on_set
                    || self.edit.torsion_terms != saved.torsion_terms
                    || self.edit.use_torsion_terms != saved.use_torsion_terms
            }
            _ => true,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.state, JobState::Running(_))
    }

    pub fn model(&self) -> Option<&Model3d> {
        match &self.state {
            JobState::Done(model) => Some(model),
            _ => None,
        }
    }

    pub fn model_mut(&mut self) -> Option<&mut Model3d> {
        match &mut self.state {
            JobState::Done(model) => Some(model),
            _ => None,
        }
    }

    /// The model to show: the finished one, or the one being optimised.
    pub fn shown_model(&self) -> Option<&Model3d> {
        self.model().or(self.previous.as_ref())
    }

    /// The model and its edit state together, for applying an edit.
    pub fn model_and_edit(&mut self) -> Option<(&mut Model3d, &mut Edit3d)> {
        match &mut self.state {
            JobState::Done(model) => Some((model, &mut self.edit)),
            _ => None,
        }
    }

    /// Whether there is a model and its part of the drawing has changed since it was
    /// generated. A model of some molecules of the drawing is compared with those molecules
    /// as they are now, so edits to the drawing's other molecules leave it current. Only what
    /// the model is built from counts ([`part::structure`]): restyling the drawing (colours,
    /// line widths, shadows, ring shading, text formatting) leaves it current.
    pub fn is_stale(&self, drawing: &Molecule) -> bool {
        if self.model().is_none() {
            return false;
        }
        let origin = &self.edit.origin;
        let Some(source) = &origin.source else {
            return true;
        };
        *source != part::structure(drawing, origin.scope.as_deref())
    }

    /// The drawing atom each atom of the model is, by index (`None` for a hydrogen the model
    /// added, or an atom of an abbreviation written out): while there is a model generated
    /// from the drawing whose atoms and bonds are still the ones it was generated with.
    /// Whether the drawing has changed since is [`Job::is_stale`]'s to say.
    pub fn drawing_atoms(&self) -> Option<&[Option<u32>]> {
        self.sources_of(self.model()?)
    }

    /// [`Job::drawing_atoms`] for `model`, the job's finished model or the one shown while it
    /// is optimised.
    fn sources_of(&self, model: &Model3d) -> Option<&[Option<u32>]> {
        let origin = &self.edit.origin;
        let sources = origin.atom_sources.as_deref()?;
        (origin.generated.as_ref() == Some(&topology(model)) && sources.len() <= model.atoms.len())
            .then_some(sources)
    }

    /// Keep the model to the molecules it was generated from as `drawing` grows beside them
    /// (配座を保ったまま2Dへ adds its structure next to the original): a model of the whole
    /// drawing becomes one of the molecules the drawing had (their atoms are its
    /// [`Job::scope`]), so molecules added since are not its own and leave it current. Call it
    /// while the model is current, with nothing added to its own molecules.
    pub fn keep_scope(&mut self, drawing: &Molecule) {
        let origin = &mut self.edit.origin;
        let Some(source) = &origin.source else {
            return;
        };
        if origin.scope.is_none() {
            let mut atoms: Scope = source.atoms.iter().map(|a| a.id).collect();
            atoms.sort_unstable();
            origin.scope = Some(atoms);
        }
        origin.source = Some(part::structure(drawing, origin.scope.as_deref()));
    }

    /// The part of the drawing the model is of (`None`: all of it).
    pub fn scope(&self) -> Option<&[u32]> {
        self.edit.origin.scope.as_deref()
    }

    /// Start generating a model of `drawing` in the background, replacing the current one:
    /// of the same part of the drawing as the current model while any of that part is left,
    /// else of the whole drawing. Conversion problems (unknown labels, an empty drawing) fail
    /// at once, without a thread. The new model replaces the current one as a step of the
    /// edit history; a failure leaves the current one as it was (see [`Job::generate_part`]).
    pub fn generate(&mut self, drawing: &Molecule, config: &Config) {
        let scope = self
            .edit
            .origin
            .scope
            .clone()
            .filter(|scope| scope.iter().any(|&id| drawing.atom_by_id(id).is_some()));
        self.generate_part(drawing, scope, config);
    }

    /// Start generating a model of the molecules of `drawing` holding the atoms of `scope`
    /// (all of `drawing` for `None`), as [`Job::generate`] does.
    ///
    /// A model already there is held back while the new one is made. Once it arrives it
    /// replaces the old one as one step of the edit history, so undo brings the old one back
    /// with everything tied to it. If the drawing cannot be converted or the generation fails,
    /// the old model stays as it was, history and all, and the error goes to the status bar
    /// and the panel; without one the job has failed ([`JobState::Failed`]).
    pub fn generate_part(&mut self, drawing: &Molecule, scope: Option<Scope>, config: &Config) {
        if self.is_running() {
            return;
        }
        let source = part::scoped(drawing, scope.as_deref());
        self.next_origin = Some(Origin {
            source: Some(part::structure(&source, None)),
            scope,
            atom_sources: super::molfile::atom_sources(&source, config).ok(),
            generated: None,
        });
        self.previous = None;
        self.replaced = match std::mem::take(&mut self.state) {
            JobState::Done(model) => Some(model),
            _ => None,
        };
        let molfile = match super::molfile::to_molfile(&source, config) {
            Ok(molfile) => molfile,
            Err(e) => {
                self.state = self.generation_failed(e.to_string());
                return;
            }
        };
        let force_field = self.force_field;
        let solvation = self.solvation;
        self.spawn(Task::Generate, move || {
            super::generate_from_molfile(&molfile, force_field, solvation)
        });
    }

    /// A generation failed with `error`: the state to leave. The model it was to replace, if
    /// any, is put back with its history and origin untouched, and the panel and the status
    /// bar (through [`Job::notice`]) say why. Without one the job has failed, of the part of
    /// the drawing it tried, so trying again makes that part.
    fn generation_failed(&mut self, error: String) -> JobState {
        let origin = self.next_origin.take();
        match self.replaced.take() {
            Some(model) => {
                let message = t!("three_d.job.regenerate_failed", error = error);
                self.edit.report = Some((message.clone(), true));
                self.notice = Some(message);
                JobState::Done(model)
            }
            None => {
                if let Some(origin) = origin {
                    self.edit.origin = origin;
                }
                JobState::Failed(error)
            }
        }
    }

    /// The generated `model` arrived: the state to leave. It replaces the model the generation
    /// was to replace as one undoable step ([`Edit3d::replace`]), or with none there it starts
    /// the history afresh.
    fn generated(&mut self, model: Model3d) -> JobState {
        let mut origin = self
            .next_origin
            .take()
            .unwrap_or_else(|| self.edit.origin.clone());
        origin.generated = Some(topology(&model));
        match self.replaced.take() {
            Some(mut current) => {
                self.edit
                    .replace(&mut current, model, origin, t!("three_d.job.undo_generate"));
                JobState::Done(current)
            }
            None => {
                self.edit.reset();
                self.edit.origin = origin;
                JobState::Done(model)
            }
        }
    }

    /// Start minimising the current model further with the chosen force field, holding the
    /// edit's restraints when they are switched on, its dihedral interactions in the energy
    /// when they are. Does nothing without a model.
    pub fn optimize(&mut self) {
        if self.is_running() {
            return;
        }
        let Some(model) = self.model().cloned() else {
            return;
        };
        let force_field = self.force_field;
        let solvation = self.solvation;
        let constraints = self.edit.active_constraints(model.atoms.len());
        let terms = self.edit.active_torsion_terms(model.atoms.len());
        self.previous = Some(model.clone());
        self.spawn(Task::Optimize, move || {
            super::optimize_with(&model, force_field, solvation, &constraints, &terms)
        });
    }

    fn spawn(
        &mut self,
        task: Task,
        work: impl FnOnce() -> Result<Model3d, Error> + Send + 'static,
    ) {
        let (send, receive) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("3d-model".to_owned())
            // A closed document drops the receiver; the result then has nowhere to go.
            .spawn(move || send.send(work()).ok());
        match spawned {
            Ok(_) => {
                self.state = JobState::Running(task);
                self.result = Some(receive);
            }
            Err(e) => {
                self.state = match self.previous.take() {
                    Some(model) => JobState::Done(model),
                    None => {
                        let error = t!("three_d.job.start_failed", error = e);
                        self.generation_failed(error)
                    }
                };
            }
        }
    }

    /// Whether the energy of an edited geometry is still being worked out.
    pub fn energy_pending(&self) -> bool {
        self.edit.energy_stale && self.model().is_some()
    }

    /// Take the background work's result if it has arrived, returning a message for the status
    /// bar when it has. Also keeps the energy of an edited model up to date.
    pub fn poll(&mut self) -> Option<String> {
        self.poll_energy();
        if let Some(notice) = self.notice.take() {
            return Some(notice);
        }
        let JobState::Running(task) = self.state else {
            return None;
        };
        let received = self.result.as_ref()?.try_recv();
        let outcome = match received {
            Err(TryRecvError::Empty) => return None,
            Ok(outcome) => outcome,
            // The thread ended without sending: it panicked.
            Err(TryRecvError::Disconnected) => Err(Error::GenerationFailed),
        };
        self.result = None;
        let previous = self.previous.take();
        // A force field with no type for an atom (MMFF94 and a metal) gave way to UFF: say
        // so, and choose UFF for what follows — in a vacuum, as UFF has no electrostatics for
        // a solvent to screen.
        let fell_back = match &outcome {
            Ok(model) if model.force_field != self.force_field => {
                let note = t!(
                    "three_d.job.fell_back",
                    requested = self.force_field,
                    used = model.force_field
                );
                self.force_field = model.force_field;
                self.solvation = model.solvation;
                Some(note)
            }
            _ => None,
        };
        let message = match (&outcome, task) {
            (Ok(model), Task::Generate) => tn!(
                "three_d.job.generated",
                model.atoms.len(),
                formula = model.formula
            ),
            (Ok(model), Task::Optimize) => t!(
                "three_d.job.optimized",
                energy = format!("{:.1}", model.energy),
                unit = model.energy_unit
            ),
            (Err(e), _) => e.to_string(),
        };
        let message = match fell_back {
            Some(note) => format!("{message} — {note}"),
            None => message,
        };
        self.state = match (outcome, task, previous) {
            (Ok(model), Task::Optimize, Some(before)) => {
                self.edit
                    .record_replacement(&before, &model, t!("three_d.job.undo_optimize"));
                JobState::Done(model)
            }
            (Ok(model), _, _) => self.generated(model),
            // A failed optimisation leaves the model as it was.
            (Err(_), Task::Optimize, Some(before)) => JobState::Done(before),
            (Err(e), _, _) => self.generation_failed(e.to_string()),
        };
        // A failed regeneration says the model was kept.
        Some(self.notice.take().unwrap_or(message))
    }

    /// Collect a finished energy evaluation, and start one for an edited geometry that has
    /// none yet. One runs at a time; a result for a geometry since edited again is dropped and
    /// the next poll asks again.
    fn poll_energy(&mut self) {
        if let Some((revision, receiver)) = &self.energy {
            match receiver.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(result) => {
                    let revision = *revision;
                    if let (Ok(energy), JobState::Done(model)) = (result, &mut self.state) {
                        self.edit.energy_updated(model, revision, energy);
                    }
                    self.energy = None;
                }
                Err(TryRecvError::Disconnected) => self.energy = None,
            }
        }
        if !self.energy_pending() || self.energy.is_some() {
            return;
        }
        let Some(model) = self.model().cloned() else {
            return;
        };
        let revision = self.edit.revision();
        let (force_field, solvation) = (model.force_field, model.solvation);
        let terms = self.edit.active_torsion_terms(model.atoms.len());
        let (send, receive) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("3d-energy".to_owned())
            .spawn(move || {
                send.send(super::energy_with(&model, force_field, solvation, &terms))
                    .ok()
            });
        if spawned.is_ok() {
            self.energy = Some((revision, receive));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unconvertible_drawing_fails_without_a_thread() {
        let mut job = Job::default();
        job.generate(&Molecule::default(), &Config::default());
        let JobState::Failed(message) = &job.state else {
            panic!("expected a failure, got {:?}", job.state);
        };
        assert_eq!(message, &Error::Empty.to_string());
        assert!(job.poll().is_none());
    }

    /// A model of one molecule of a drawing goes stale when that molecule changes, not when
    /// another one does.
    #[test]
    fn a_partial_model_is_compared_with_its_own_molecule() {
        let mut drawing = Molecule::default();
        let c = drawing.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let o = drawing.add_atom("O".to_owned(), [1.5, 0.0], 0);
        drawing.add_bond(c, o, chembuider_rs::BondOrder::Single);
        let n = drawing.add_atom("N".to_owned(), [9.0, 0.0], 0);
        let scope = vec![c, o];
        // As a generation leaves it (the model's coordinates do not matter here).
        let model = Model3d {
            atoms: Vec::new(),
            bonds: Vec::new(),
            force_field: ForceField::default(),
            solvation: Solvation::default(),
            energy: 0.0,
            energy_unit: "kcal/mol".to_owned(),
            formula: "CH4O".to_owned(),
            molfile: String::new(),
        };
        let mut job = Job::with_model(model, &part::scoped(&drawing, Some(&scope)));
        job.edit.origin.scope = Some(scope.clone());
        assert!(!job.is_stale(&drawing), "the part is as generated");

        let far = drawing.add_atom("Cl".to_owned(), [10.0, 0.0], 0);
        drawing.add_bond(n, far, chembuider_rs::BondOrder::Single);
        assert!(!job.is_stale(&drawing), "another molecule was edited");

        drawing.add_bond(o, n, chembuider_rs::BondOrder::Single);
        assert!(
            job.is_stale(&drawing),
            "its own molecule was joined to another"
        );

        // Regenerating keeps to the same part.
        job.generate(&drawing, &Config::default());
        assert_eq!(job.scope(), Some(&scope[..]));
    }

    #[test]
    fn nothing_is_stale_without_a_model() {
        let job = Job::default();
        assert!(!job.is_stale(&Molecule::default()));
    }

    fn finish(job: &mut Job) -> String {
        loop {
            if let Some(message) = job.poll() {
                return message;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    fn water() -> Solvation {
        Solvation {
            solvent: super::super::Solvent::Water,
            distance_dependent: false,
        }
    }

    /// The energy of an edited model is recomputed in the solvent the model was made in, not
    /// in whatever solvent is chosen for the next run.
    #[test]
    fn an_edited_model_is_re_evaluated_in_its_own_solvent() {
        let start = crate::three_d::model_from_molfile(
            include_str!("../../tests/data/optimize/sodium_acetate_mmff94.mol"),
            ForceField::Mmff94,
        );
        let model = super::super::optimize(&start, ForceField::Mmff94, water()).unwrap();
        assert_eq!(model.solvation, water());
        let mut job = Job::with_model(model, &Molecule::default());
        assert_eq!(job.solvation, water(), "taken from the model");
        job.solvation = Solvation::default();

        let (model, edit3d) = job.model_and_edit().unwrap();
        let mut coords = crate::three_d::edit::coords(model);
        // Pull the sodium (the last atom drawn, the one not bonded) a little away.
        let na = model
            .atoms
            .iter()
            .position(|a| a.element == "Na")
            .expect("sodium");
        coords[na][0] += 0.3;
        edit3d.apply(model, coords, "move");
        while job.energy_pending() {
            job.poll();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let model = job.model().unwrap();
        let in_water = super::super::energy(model, ForceField::Mmff94, water()).unwrap();
        let in_vacuum =
            super::super::energy(model, ForceField::Mmff94, Solvation::default()).unwrap();
        assert!(
            (model.energy - in_water).abs() < 1e-9,
            "{} vs {in_water} in water",
            model.energy
        );
        assert!((in_water - in_vacuum).abs() > 1.0);
    }

    /// A metal complex under MMFF94, which has no metal: it is built with UFF, the status
    /// says so, and UFF is chosen for what follows (optimising goes on with it) — in a vacuum,
    /// as UFF has no electrostatics for the solvent chosen to screen.
    #[test]
    fn a_force_field_without_the_metal_gives_way_to_uff() {
        let mut drawing = Molecule::default();
        let fe = drawing.add_atom("Fe".to_owned(), [0.0, 0.0], 2);
        let n = drawing.add_atom("N".to_owned(), [1.5, 0.0], 0);
        let bond = drawing.add_bond(n, fe, chembuider_rs::BondOrder::Single);
        drawing
            .bonds
            .iter_mut()
            .find(|b| b.id == bond)
            .unwrap()
            .stereo = chembuider_rs::BondStereo::Dative;

        let mut job = Job {
            solvation: water(),
            ..Job::default()
        };
        assert_eq!(job.force_field, ForceField::Mmff94);
        job.generate(&drawing, &Config::default());
        let message = finish(&mut job);
        let note = t!(
            "three_d.job.fell_back",
            requested = ForceField::Mmff94,
            used = ForceField::Uff
        );
        assert!(message.ends_with(&note), "{message}");
        assert_eq!(job.model().unwrap().force_field, ForceField::Uff);
        assert_eq!(job.force_field, ForceField::Uff);
        assert!(job.model().unwrap().solvation.is_vacuum());
        assert!(job.solvation.is_vacuum());

        job.optimize();
        let message = finish(&mut job);
        assert!(!message.contains(&note), "no second note: {message}");
        assert_eq!(job.model().unwrap().formula, "FeH3N");
    }

    #[test]
    fn a_generated_model_goes_stale_when_the_drawing_changes() {
        let mut drawing = Molecule::default();
        let c = drawing.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let o = drawing.add_atom("O".to_owned(), [1.5, 0.0], 0);
        drawing.add_bond(c, o, chembuider_rs::BondOrder::Single);

        let mut job = Job::default();
        job.generate(&drawing, &Config::default());
        assert!(job.is_running());
        let message = finish(&mut job);
        let model = job.model().unwrap_or_else(|| panic!("{message}"));
        assert_eq!(model.atoms.len(), 6, "CH3OH");
        assert!(!job.is_stale(&drawing));

        drawing.add_atom("N".to_owned(), [3.0, 0.0], 0);
        assert!(job.is_stale(&drawing));
    }

    /// Ethanol drawn as its heavy atoms, C–C–O.
    fn ethanol() -> Molecule {
        let mut drawing = Molecule::default();
        let c1 = drawing.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let c2 = drawing.add_atom("C".to_owned(), [1.3, 0.0], 0);
        let o = drawing.add_atom("O".to_owned(), [2.6, 0.0], 0);
        drawing.add_bond(c1, c2, chembuider_rs::BondOrder::Single);
        drawing.add_bond(c2, o, chembuider_rs::BondOrder::Single);
        drawing
    }

    /// A job holding the UFF model of `drawing`, generated and edited by hand: its first atom
    /// moved and fixed, so there is history and restraints to lose.
    fn generated_and_edited(drawing: &Molecule) -> Job {
        let mut job = Job {
            force_field: ForceField::Uff,
            ..Job::default()
        };
        job.generate(drawing, &Config::default());
        let message = finish(&mut job);
        let (model, edit3d) = job.model_and_edit().unwrap_or_else(|| panic!("{message}"));
        let mut coords = crate::three_d::edit::coords(model);
        coords[0][2] += 0.5;
        edit3d.apply(model, coords, "move");
        edit3d.constrain(&[0], 0.0);
        job
    }

    /// Regenerating over an edited model is one step of its history: undo brings back the old
    /// model with its restraints and where it came from (so it is stale against the drawing
    /// edited since), the hand edit before it still undoable; redo brings the new one back.
    #[test]
    fn regenerating_can_be_undone_and_redone() {
        let mut drawing = ethanol();
        let mut job = generated_and_edited(&drawing);
        let old = job.model().unwrap().clone();
        let old_atoms = job.drawing_atoms().map(<[_]>::to_vec);
        assert!(old_atoms.is_some());
        let old_constraints = job.edit.constraints.clone();

        // An N on the O: a model with other atoms.
        let o = drawing.atoms[2].id;
        let n = drawing.add_atom("N".to_owned(), [3.9, 0.0], 0);
        drawing.add_bond(o, n, chembuider_rs::BondOrder::Single);
        assert!(job.is_stale(&drawing));
        job.generate(&drawing, &Config::default());
        let message = finish(&mut job);
        let new = job.model().unwrap_or_else(|| panic!("{message}")).clone();
        assert_ne!(new.atoms.len(), old.atoms.len());
        assert!(!job.is_stale(&drawing));
        assert!(job.edit.constraints.is_empty(), "they named the old atoms");
        let new_atoms = job.drawing_atoms().map(<[_]>::to_vec);
        assert_eq!(job.edit.undo_label(), Some(t!("three_d.job.undo_generate")));

        let (model, edit3d) = job.model_and_edit().unwrap();
        assert_eq!(
            edit3d.undo(model).as_deref(),
            Some(t!("three_d.job.undo_generate"))
        );
        assert_eq!(job.model(), Some(&old));
        assert_eq!(job.edit.constraints, old_constraints);
        assert_eq!(job.drawing_atoms().map(<[_]>::to_vec), old_atoms);
        assert!(
            job.is_stale(&drawing),
            "the old model is of the old drawing"
        );
        assert_eq!(job.edit.undo_label(), Some("move"), "the edit before it");

        let (model, edit3d) = job.model_and_edit().unwrap();
        assert!(edit3d.redo(model).is_some());
        assert_eq!(job.model(), Some(&new));
        assert!(job.edit.constraints.is_empty());
        assert_eq!(job.drawing_atoms().map(<[_]>::to_vec), new_atoms);
        assert!(!job.is_stale(&drawing));
    }

    /// A drawing that cannot be converted leaves the model there as it was, with its history,
    /// and says why in the panel and the status bar.
    #[test]
    fn a_regeneration_that_cannot_start_keeps_the_model() {
        let drawing = ethanol();
        let mut job = generated_and_edited(&drawing);
        let before = job.model().unwrap().clone();
        let edit = job.edit.clone();

        job.generate(&Molecule::default(), &Config::default());
        assert_eq!(job.model(), Some(&before));
        assert!(!job.is_stale(&drawing), "still the model of the drawing");
        assert!(job.edit.can_undo());
        assert_eq!(job.edit.constraints, edit.constraints);
        let expected = t!(
            "three_d.job.regenerate_failed",
            error = Error::Empty.to_string()
        );
        assert_eq!(job.edit.report, Some((expected.clone(), true)));
        assert_eq!(job.poll(), Some(expected));
        assert_eq!(job.poll(), None, "said once");
    }

    /// A generation that fails on its thread (here: ends without a result, as when it panics)
    /// leaves the model there as it was, with its history.
    #[test]
    fn a_failed_regeneration_keeps_the_model() {
        let mut drawing = ethanol();
        let mut job = generated_and_edited(&drawing);
        let before = job.model().unwrap().clone();
        let atoms = job.drawing_atoms().map(<[_]>::to_vec);

        drawing.add_atom("N".to_owned(), [9.0, 0.0], 0);
        job.generate(&drawing, &Config::default());
        assert!(job.is_running());
        let (_, never) = mpsc::channel();
        job.result = Some(never);
        let message = finish(&mut job);
        assert_eq!(
            message,
            t!(
                "three_d.job.regenerate_failed",
                error = Error::GenerationFailed.to_string()
            )
        );
        assert_eq!(job.model(), Some(&before));
        assert_eq!(job.edit.undo_label(), Some("move"));
        assert_eq!(job.drawing_atoms().map(<[_]>::to_vec), atoms);
        assert_eq!(job.scope(), None);
        assert!(
            job.is_stale(&drawing),
            "of the drawing before the N was added"
        );
        assert_eq!(job.poll(), None);
    }

    /// Edit → the energy follows; optimise under a restraint → it holds, the model stays on
    /// screen meanwhile, and the optimisation can be undone.
    #[test]
    fn an_edited_model_is_re_evaluated_and_optimised_under_its_restraints() {
        use crate::three_d::{edit, geom};

        let mut drawing = Molecule::default();
        let mut prev = drawing.add_atom("C".to_owned(), [0.0, 0.0], 0);
        for i in 1..4 {
            let next = drawing.add_atom("C".to_owned(), [1.3 * i as f32, 0.0], 0);
            drawing.add_bond(prev, next, chembuider_rs::BondOrder::Single);
            prev = next;
        }
        let mut job = Job {
            force_field: ForceField::Uff,
            ..Default::default()
        };
        job.generate(&drawing, &Config::default());
        let message = finish(&mut job);
        assert!(job.model().is_some(), "{message}");

        // The butane carbons are the first four atoms, as drawn.
        let chain = [0, 1, 2, 3];
        let (model, edit3d) = job.model_and_edit().unwrap();
        let energy_before = model.energy;
        let g = edit::graph(model);
        let c = edit::coords(model);
        let bend = geom::angle(c[0], c[1], c[2]);
        assert!(
            (100.0..125.0).contains(&bend),
            "generated C-C-C angle {bend}"
        );
        let coords = geom::set_dihedral(&edit::coords(model), &g, chain, 60.0, None).unwrap();
        edit3d.apply(model, coords, "二面角");
        edit3d.constrain(&chain, 60.0);
        assert!(job.energy_pending());
        while job.energy_pending() {
            job.poll();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let energy_edited = job.model().unwrap().energy;
        assert_ne!(energy_edited, energy_before, "the energy follows the edit");

        job.optimize();
        assert!(job.shown_model().is_some(), "still shown while optimising");
        let message = finish(&mut job);
        let model = job.model().unwrap_or_else(|| panic!("{message}"));
        let c = edit::coords(model);
        let torsion = geom::dihedral(c[0], c[1], c[2], c[3]);
        // Within a degree: on a properly built chain the restraint holds to ~0.02°.
        assert!(
            (torsion - 60.0).abs() < 1.0,
            "restrained torsion: {torsion}"
        );

        assert!(job.edit.can_undo());
        let (model, edit3d) = job.model_and_edit().unwrap();
        assert_eq!(
            edit3d.undo(model).as_deref(),
            Some(t!("three_d.job.undo_optimize"))
        );
        assert_eq!(model.energy, energy_edited);
    }
}
