//! A document's 3D model and the background work that produces it.
//!
//! Generating or minimising takes from a fraction of a second to many seconds, so it runs on
//! its own thread and the UI polls for the result each frame ([`Job::poll`]). Work only starts
//! when asked for: the model is not rebuilt as the drawing changes, it is marked stale
//! ([`Job::is_stale`]) until it is regenerated — by the user, or when the 3D view is shown
//! ([`Job::regenerate_if_stale`]).
//!
//! The model can also be edited by hand ([`Job::edit`], see [`super::edit`]); after an edit the
//! energy of the new geometry is recomputed in the background too.
//!
//! Generating again over a model replaces it as one step of that edit history, so it can be
//! undone; a generation that fails leaves the model there as it was. What named the old
//! model's atoms (its segments, fixed atom, restraints and dihedral interactions) is carried
//! over to the new one by the drawing atom each atom is (see [`super::carry`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use chembuider_rs::{Config, Molecule};

use super::carry::{self, Identity};
use super::part::{self, Scope};
use super::segments::{self, Action, Segments};
use super::{Edit3d, Error, ForceField, Model3d, Saved3d, Solvation, edit};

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

/// The running work, as the job holds it. Let go of (cancelled, or its document closed), it
/// tells the thread to stop, and a result that still comes goes nowhere.
#[derive(Debug)]
struct Work {
    /// Where the result arrives.
    result: Receiver<Result<Model3d, Error>>,
    /// Raised to stop the thread.
    cancel: Arc<AtomicBool>,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// A document's 3D state: the model (or the work towards one) and the force field and solvent
/// chosen.
#[derive(Debug, Default)]
pub struct Job {
    pub state: JobState,
    /// The force field the next generation or optimisation uses.
    pub force_field: ForceField,
    /// The solvent the next generation or optimisation screens the charges by.
    pub solvation: Solvation,
    /// Hand edits of the model: selection, restraints and the undo history, and where the
    /// model came from ([`Origin`]).
    pub edit: Edit3d,
    /// The running work.
    work: Option<Work>,
    /// The model being optimised, still shown (and restored if the optimisation fails or is
    /// cancelled).
    previous: Option<Model3d>,
    /// The model a running generation is to replace, held back meanwhile (a generation shows
    /// no model): the new one replaces it as a step of the history, or if the generation fails
    /// or is cancelled it is put back as it was.
    replaced: Option<Model3d>,
    /// Where the model being generated comes from, its [`Origin`] once it arrives.
    next_origin: Option<Origin>,
    /// A message for the status bar that the next [`Job::poll`] returns: why a regeneration
    /// failed when the model it was to replace is kept.
    notice: Option<String>,
    /// The energy being computed for an edited geometry, with the edit revision it is for.
    energy: Option<(u64, Receiver<Result<f64, Error>>)>,
    /// For a running regeneration over a model with something naming its atoms: what it needs
    /// to carry that over to the new model.
    carry: Option<carry::Pending>,
    /// The part of the drawing (as [`part::structure`] gives it) an automatic regeneration was
    /// last started for ([`Job::regenerate_if_stale`]), or a generation cancelled at: while the
    /// drawing is still that, it is not regenerated automatically again, so a regeneration
    /// undone (or one that failed or was cancelled) is not started over and over.
    tried_automatically: Option<Molecule>,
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

impl Origin {
    /// The model no longer stands for the drawing atom by atom (it was made into something the
    /// drawing does not show, a dimer of it, say): it is not regenerated automatically when
    /// the drawing changes, as a model read from a file is not. Where it came from is kept, so
    /// it still shows as out of date and Regenerate still works.
    pub(super) fn detach(&mut self) {
        self.atom_sources = None;
        self.generated = None;
    }
}

/// A model's elements and bonds (each atom pair, lower index first, sorted): what stays the
/// same while only its geometry changes.
type Topology = (Vec<String>, Vec<(usize, usize)>);

/// The number of segment `id` of `segments`, for a message.
fn id_number(segments: &Segments, id: u32) -> i32 {
    segments.segment(id).map_or(0, |s| s.number)
}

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
        let running = self.task();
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
            segments: self.edit.segments.clone(),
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
            segments,
            energy_stale,
        } = saved;
        let mut edit = Edit3d::default();
        edit.constraints = constraints;
        edit.anchor = anchor;
        edit.use_constraints = use_constraints;
        edit.lock_on_set = lock_on_set;
        edit.torsion_terms = torsion_terms;
        edit.use_torsion_terms = use_torsion_terms;
        edit.segments = segments.normalized(model.atoms.len());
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
    /// the model's atoms, bonds and geometry, the force field and solvent it was made in, the
    /// restraints, dihedral interactions, fixed atom and switches, and the segments. Not the energy, which
    /// follows the geometry (and is recomputed in the background after an edit, or after
    /// opening).
    pub fn differs_from(&self, saved: Option<&Saved3d>) -> bool {
        match (self.shown_model(), saved) {
            (None, None) => false,
            (Some(model), Some(saved)) => {
                let m = &saved.model;
                model.atoms != m.atoms
                    || model.bonds != m.bonds
                    || model.name != m.name
                    || model.force_field != m.force_field
                    || model.solvation != m.solvation
                    || self.edit.constraints != saved.constraints
                    || self.edit.anchor != saved.anchor
                    || self.edit.use_constraints != saved.use_constraints
                    || self.edit.lock_on_set != saved.lock_on_set
                    || self.edit.torsion_terms != saved.torsion_terms
                    || self.edit.use_torsion_terms != saved.use_torsion_terms
                    || self.edit.segments != saved.segments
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

    /// The model, or while a job runs the one it works on or is to replace, and the edit state
    /// together, for showing what is picked in it.
    pub fn picked_model_and_edit(&mut self) -> Option<(&Model3d, &mut Edit3d)> {
        let model = match &self.state {
            JobState::Done(model) => Some(model),
            _ => self.previous.as_ref().or(self.replaced.as_ref()),
        };
        model.map(|model| (model, &mut self.edit))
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

    /// The model's atoms grouped by the label of `drawing` they were written out from (Ph,
    /// OMe, OC₁₂H₂₅), each group named from its label, in the order of their first atoms: the
    /// label's atoms and the hydrogens on them. Only for a model generated from the drawing as
    /// it is now (with the atoms and bonds it was generated with); the error says why not.
    ///
    /// The drawing atom each model atom is ([`Job::drawing_atoms`]) names only a label's own
    /// atom, so the label each of the others came from is read off the expansion again
    /// ([`super::molfile::label_sources`]): the same drawing, written out the same way, gives
    /// the model's atoms in the same order.
    pub fn label_groups(
        &self,
        drawing: &Molecule,
        config: &Config,
    ) -> Result<Vec<(String, Vec<usize>)>, String> {
        let not_generated = || t!("three_d.segments.by_label_not_generated").to_owned();
        let model = self.model().ok_or_else(not_generated)?;
        let sources = self.drawing_atoms().ok_or_else(not_generated)?;
        if self.is_stale(drawing) {
            return Err(t!("three_d.segments.by_label_stale").to_owned());
        }
        let part = part::scoped(drawing, self.scope());
        let owners = super::molfile::label_sources(&part, config).map_err(|e| e.to_string())?;
        if owners.len() != sources.len() || owners.len() > model.atoms.len() {
            return Err(not_generated());
        }
        let graph = edit::graph(model);
        let owner_of = |atom: usize| -> Option<u32> {
            match owners.get(atom) {
                Some(owner) => *owner,
                // A hydrogen the model added is of its neighbour's label.
                None => graph
                    .neighbors(atom)
                    .iter()
                    .find_map(|&n| owners.get(n).copied().flatten()),
            }
        };
        let mut groups: Vec<(u32, Vec<usize>)> = Vec::new();
        for atom in 0..model.atoms.len() {
            let Some(owner) = owner_of(atom) else {
                continue;
            };
            match groups.iter_mut().find(|(o, _)| *o == owner) {
                Some((_, atoms)) => atoms.push(atom),
                None => groups.push((owner, vec![atom])),
            }
        }
        Ok(groups
            .into_iter()
            .map(|(owner, atoms)| {
                let label = drawing.atom_by_id(owner).map_or("", |a| a.element.as_str());
                (segments::name_from_label(label), atoms)
            })
            .collect())
    }

    /// Do `action` to the model's segments as one undoable step (`drawing` and `config` are
    /// for [`Action::ByLabel`]). The message for the status bar, also the panel's report;
    /// `None` without a model to act on.
    pub fn act_on_segments(
        &mut self,
        action: Action,
        drawing: &Molecule,
        config: &Config,
    ) -> Option<String> {
        let groups = match action {
            Action::ByLabel => Some(self.label_groups(drawing, config)),
            _ => None,
        };
        let (model, edit) = self.model_and_edit()?;
        let count = model.atoms.len();
        let current = &edit.segments;
        let outcome: Result<(Segments, &str, String), String> = match action {
            Action::FromSelection => {
                let atoms: Vec<usize> = edit.selected.iter().copied().collect();
                match current.with_new(&atoms, count) {
                    Some((next, id)) => {
                        let n = next.atoms_of(id).len();
                        let message =
                            tn!("three_d.segments.made", n, number = id_number(&next, id));
                        Ok((next, t!("three_d.segments.undo_new"), message))
                    }
                    None => Err(t!("three_d.segments.select_first").to_owned()),
                }
            }
            Action::Split(a, b) => match current.split_at(&edit::graph(model), a, b) {
                Ok((next, id)) => {
                    let n = next.atoms_of(id).len();
                    let message = tn!("three_d.segments.split", n, number = id_number(&next, id));
                    Ok((next, t!("three_d.segments.undo_split"), message))
                }
                Err(e) => Err(e.to_string()),
            },
            Action::ByMolecule => {
                let next = Segments::by_molecule(&edit::graph(model));
                let message = tn!("three_d.segments.by_molecule_done", next.list.len());
                Ok((next, t!("three_d.segments.undo_by_molecule"), message))
            }
            Action::ByLabel => match groups.unwrap_or_else(|| Ok(Vec::new())) {
                Ok(groups) if groups.is_empty() => {
                    Err(t!("three_d.segments.by_label_none").to_owned())
                }
                Ok(groups) => {
                    let next = Segments::by_groups(&groups, count);
                    let message = tn!("three_d.segments.by_label_done", next.list.len());
                    Ok((next, t!("three_d.segments.undo_by_label"), message))
                }
                Err(why) => Err(why),
            },
            Action::Release(id) => {
                let segment = current.segment(id)?;
                let message = t!(
                    "three_d.segments.released",
                    name = segment.name,
                    number = segment.number
                );
                Ok((
                    current.released(id),
                    t!("three_d.segments.undo_release"),
                    message,
                ))
            }
            Action::ReleaseAll => Ok((
                Segments::default(),
                t!("three_d.segments.undo_release_all"),
                t!("three_d.segments.released_all").to_owned(),
            )),
        };
        let (message, problem) = match outcome {
            Ok((next, label, message)) => {
                edit.set_segments(model, next, label);
                (message, false)
            }
            Err(why) => (why, true),
        };
        edit.report = Some((message.clone(), problem));
        Some(message)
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

    /// Regenerate the model as [`Job::generate`] does when its part of `drawing` has changed
    /// since it was made: what the 3D view does while it is shown. Only a model generated from
    /// the drawing is (not one read from a file), only while some of its part is left in the
    /// drawing, and not again for the drawing an automatic regeneration was already made of —
    /// undoing that one keeps the old model until the drawing changes further. Returns whether
    /// a regeneration was started (or failed at once, saying why).
    pub fn regenerate_if_stale(&mut self, drawing: &Molecule, config: &Config) -> bool {
        if self.is_running() || self.model().is_none() {
            return false;
        }
        let origin = &self.edit.origin;
        let (Some(source), Some(_)) = (&origin.source, &origin.atom_sources) else {
            return false;
        };
        let scope = origin.scope.as_deref();
        if scope.is_some_and(|scope| !scope.iter().any(|&id| drawing.atom_by_id(id).is_some())) {
            return false;
        }
        let now = part::structure(drawing, scope);
        if *source == now || self.tried_automatically.as_ref() == Some(&now) {
            return false;
        }
        self.tried_automatically = Some(now);
        self.generate(drawing, config);
        true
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
        // What names the current model's atoms goes over to the new one by drawing atom.
        self.carry = (self.model().is_some() && carry::has_any(&self.edit)).then(|| {
            let old = self.model().and_then(|model| {
                let sources = self.drawing_atoms()?;
                let drawn = self.edit.origin.source.as_ref()?;
                let labels = super::molfile::label_sources(drawn, config).ok();
                Some(Identity::of(model, sources, labels.as_deref(), drawn))
            });
            carry::Pending {
                old,
                labels: super::molfile::label_sources(&source, config).ok(),
            }
        });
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
        self.spawn(Task::Generate, move |cancel| {
            super::generate_unless(&molfile, force_field, solvation, Some(cancel))
        });
    }

    /// A generation failed with `error`: the state to leave. The model it was to replace, if
    /// any, is put back with its history and origin untouched, and the panel and the status
    /// bar (through [`Job::notice`]) say why. Without one the job has failed, of the part of
    /// the drawing it tried, so trying again makes that part.
    fn generation_failed(&mut self, error: String) -> JobState {
        let origin = self.next_origin.take();
        self.carry = None;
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

    /// The generated `model` arrived: the state to leave, and what was carried over from the
    /// model it replaced, for the status bar. It replaces that model as one undoable step
    /// ([`Edit3d::replace`]), keeping what named the old model's atoms that names atoms of the
    /// new one too (see [`super::carry`]; the panel's report says what was kept and what let
    /// go); with none there it starts the history afresh.
    fn generated(&mut self, model: Model3d) -> (JobState, Option<String>) {
        let mut origin = self
            .next_origin
            .take()
            .unwrap_or_else(|| self.edit.origin.clone());
        origin.generated = Some(topology(&model));
        let carry = self.carry.take();
        match self.replaced.take() {
            Some(mut current) => {
                let carried = carry.and_then(|carry::Pending { old, labels }| {
                    let new = match (&origin.atom_sources, &origin.source) {
                        (Some(sources), Some(drawn)) if sources.len() <= model.atoms.len() => {
                            Some(Identity::of(&model, sources, labels.as_deref(), drawn))
                        }
                        _ => None,
                    };
                    carry::carry(&self.edit, old.as_ref(), new.as_ref(), model.atoms.len())
                });
                self.edit
                    .replace(&mut current, model, origin, t!("three_d.job.undo_generate"));
                let note = carried.map(|carried| {
                    let edit = &mut self.edit;
                    edit.segments = carried.segments;
                    edit.anchor = carried.anchor;
                    edit.constraints = carried.constraints;
                    edit.torsion_terms = carried.torsion_terms;
                    // The generated energy has no dihedral interactions in it.
                    edit.energy_stale = edit.use_torsion_terms && !edit.torsion_terms.is_empty();
                    let note = carried.report.0.clone();
                    edit.report = Some(carried.report);
                    note
                });
                (JobState::Done(current), note)
            }
            None => {
                self.edit.reset();
                self.edit.origin = origin;
                (JobState::Done(model), None)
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
        self.spawn(Task::Optimize, move |cancel| {
            super::optimize_unless(
                &model,
                force_field,
                solvation,
                &constraints,
                &terms,
                Some(cancel),
            )
        });
    }

    /// Give up the running generation or optimisation (of a model of `drawing`): the model is
    /// at once what it was before, or there is none if there was none. The thread stops at its
    /// next look at the flag, and what it still sends is dropped. Whether there was anything to
    /// cancel.
    pub fn cancel(&mut self, drawing: &Molecule) -> bool {
        let JobState::Running(task) = self.state else {
            return false;
        };
        self.work = None;
        self.next_origin = None;
        self.carry = None;
        let before = self.previous.take().or(self.replaced.take());
        if task == Task::Generate && before.is_some() {
            // Or the 3D view would start it over at once.
            let scope = self.edit.origin.scope.as_deref();
            self.tried_automatically = Some(part::structure(drawing, scope));
        }
        self.state = before.map_or(JobState::Idle, JobState::Done);
        true
    }

    /// The task running, if any.
    pub fn task(&self) -> Option<Task> {
        match self.state {
            JobState::Running(task) => Some(task),
            _ => None,
        }
    }

    fn spawn(
        &mut self,
        task: Task,
        work: impl FnOnce(&AtomicBool) -> Result<Model3d, Error> + Send + 'static,
    ) {
        let (send, result) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let spawned = std::thread::Builder::new()
            .name("3d-model".to_owned())
            // A closed document drops the receiver; the result then has nowhere to go.
            .spawn(move || send.send(work(&flag)).ok());
        match spawned {
            Ok(_) => {
                self.state = JobState::Running(task);
                self.work = Some(Work { result, cancel });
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

    /// `task` running on the model until it is cancelled.
    #[cfg(test)]
    pub(crate) fn run_for_test(&mut self, task: Task) {
        let model = self.model().cloned();
        match task {
            Task::Generate => self.replaced = model,
            Task::Optimize => self.previous = model,
        }
        self.spawn(task, |cancel| {
            while !cancel.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(Error::Cancelled)
        });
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
        let received = self.work.as_ref()?.result.try_recv();
        let outcome = match received {
            Err(TryRecvError::Empty) => return None,
            Ok(outcome) => outcome,
            // The thread ended without sending: it panicked.
            Err(TryRecvError::Disconnected) => Err(Error::GenerationFailed),
        };
        self.work = None;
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
        let mut message = match fell_back {
            Some(note) => format!("{message} — {note}"),
            None => message,
        };
        if let Ok(model) = &outcome {
            let read = model.structure();
            for caveat in read
                .iter()
                .flat_map(|mol| super::caveats(mol, model.force_field))
            {
                message = format!("{message} — {caveat}");
            }
        }
        self.state = match (outcome, task, previous) {
            (Ok(model), Task::Optimize, Some(before)) => {
                self.edit
                    .record_replacement(&before, &model, t!("three_d.job.undo_optimize"));
                JobState::Done(model)
            }
            (Ok(model), _, _) => {
                let (state, carried) = self.generated(model);
                if let Some(carried) = carried {
                    message = format!("{message} — {carried}");
                }
                state
            }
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
    use crate::three_d::{Constraint, PeriodicTorsion};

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
            name: String::new(),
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

    /// The status says what to know about the energy of a model just made.
    #[test]
    fn a_model_of_water_under_gaff_says_its_energy_is_approximate() {
        let mut drawing = Molecule::default();
        drawing.add_atom("O".to_owned(), [0.0, 0.0], 0);
        for force_field in [ForceField::Gaff, ForceField::Mmff94] {
            let mut job = Job {
                force_field,
                ..Job::default()
            };
            job.generate(&drawing, &Config::default());
            let message = finish(&mut job);
            assert_eq!(job.model().unwrap().force_field, force_field, "{message}");
            let note = t!("three_d.caveat.gaff_water", force_field = force_field);
            assert_eq!(message.ends_with(&note), force_field == ForceField::Gaff);
        }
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

    /// "By 2D label" makes a segment of each label written out into atoms (with the
    /// hydrogens on them), named from the label, and leaves the drawing's own atoms in none;
    /// it is refused once the drawing has changed, or for a model not generated from it.
    #[test]
    fn segments_by_label_group_each_written_out_label() {
        let mut drawing = Molecule::default();
        let c1 = drawing.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let c2 = drawing.add_atom("C".to_owned(), [1.3, 0.75], 0);
        let ome = drawing.add_atom("OMe".to_owned(), [2.6, 0.0], 0);
        let ph = drawing.add_atom("Ph".to_owned(), [-1.3, 0.75], 0);
        drawing.add_bond(c1, c2, chembuider_rs::BondOrder::Single);
        drawing.add_bond(c2, ome, chembuider_rs::BondOrder::Single);
        drawing.add_bond(c1, ph, chembuider_rs::BondOrder::Single);
        let mut job = Job {
            force_field: ForceField::Uff,
            ..Job::default()
        };
        job.generate(&drawing, &Config::default());
        let message = finish(&mut job);
        let atoms = job
            .model()
            .unwrap_or_else(|| panic!("{message}"))
            .atoms
            .len();

        let config = Config::default();
        let message = job
            .act_on_segments(Action::ByLabel, &drawing, &config)
            .unwrap();
        let segments = job.edit.segments.clone();
        assert_eq!(message, tn!("three_d.segments.by_label_done", 2));
        assert_eq!(job.edit.report, Some((message, false)));
        let names: Vec<&str> = segments.list.iter().map(|s| s.name.as_str()).collect();
        let model = job.model().unwrap();
        let formula = |id: u32| {
            let mut elements: Vec<&str> = segments
                .atoms_of(id)
                .into_iter()
                .map(|a| model.atoms[a].element.as_str())
                .collect();
            elements.sort_unstable();
            elements.concat()
        };
        let by_name = |name: &str| segments.list.iter().find(|s| s.name == name).unwrap().id;
        assert!(names.contains(&"OMe") && names.contains(&"Ph"), "{names:?}");
        assert_eq!(
            formula(by_name("OMe")),
            "CHHHO",
            "O, the methyl and its hydrogens"
        );
        assert_eq!(
            formula(by_name("Ph")),
            "CCCCCCHHHHH",
            "the ring and its hydrogens"
        );
        // The two drawn carbons and their four hydrogens are in none.
        assert_eq!(segments.of_atom.iter().filter(|s| s.is_none()).count(), 6);
        assert_eq!(segments.of_atom.len(), atoms);
        assert!(segments.list.iter().all(|s| s.follows_view()));

        // Undone in one step; and refused once the drawing has changed.
        let (model, edit3d) = job.model_and_edit().unwrap();
        assert_eq!(
            edit3d.undo(model).as_deref(),
            Some(t!("three_d.segments.undo_by_label"))
        );
        assert!(job.edit.segments.is_empty());
        let mut changed = drawing.clone();
        changed.add_atom("N".to_owned(), [9.0, 0.0], 0);
        let message = job
            .act_on_segments(Action::ByLabel, &changed, &config)
            .unwrap();
        assert_eq!(message, t!("three_d.segments.by_label_stale"));
        assert_eq!(job.edit.report, Some((message, true)));
        assert!(job.edit.segments.is_empty());

        // A model read from a file was not generated from the drawing.
        let mut read = Job::with_model(job.model().unwrap().clone(), &drawing);
        let message = read
            .act_on_segments(Action::ByLabel, &drawing, &config)
            .unwrap();
        assert_eq!(message, t!("three_d.segments.by_label_not_generated"));
    }

    /// The other ways of making segments, each one undoable step with its message: from the
    /// selection (refused without one), cut at a bond (refused in a ring), by molecule, and
    /// letting one or all go. Regenerating the model carries them over by drawing atom (an
    /// atom drawn since is in none); undoing that brings back the old model's.
    #[test]
    fn segments_are_made_and_let_go_one_step_each() {
        let drawing = ethanol();
        let mut job = generated_and_edited(&drawing);
        let config = Config::default();
        let steps = |job: &Job| job.edit.undo_label().map(str::to_owned);
        let act = |job: &mut Job, action| job.act_on_segments(action, &drawing, &config).unwrap();

        assert_eq!(
            act(&mut job, Action::FromSelection),
            t!("three_d.segments.select_first")
        );
        assert!(job.edit.segments.is_empty());
        assert_eq!(steps(&job).as_deref(), Some("move"), "no step");

        // C1–C2 cut: the methyl side (C1 and its hydrogens) is the smaller one.
        let message = act(&mut job, Action::Split(0, 1));
        let id = job.edit.segments.list[0].id;
        let methyl = job.edit.segments.atoms_of(id);
        assert_eq!(methyl.len(), 4);
        assert_eq!(message, tn!("three_d.segments.split", 4, number = 1));
        assert_eq!(
            steps(&job).as_deref(),
            Some(t!("three_d.segments.undo_split"))
        );

        job.edit.selected = [2].into();
        let message = act(&mut job, Action::FromSelection);
        assert_eq!(message, tn!("three_d.segments.made", 1, number = 2));
        assert_eq!(job.edit.segments.list.len(), 2);

        let message = act(&mut job, Action::ByMolecule);
        assert_eq!(message, tn!("three_d.segments.by_molecule_done", 1));
        assert!(!job.edit.segments.has_unsegmented());
        let all = job.edit.segments.clone();

        let id = all.list[0].id;
        act(&mut job, Action::Release(id));
        assert!(job.edit.segments.is_empty());
        act(&mut job, Action::ByMolecule);
        act(&mut job, Action::ReleaseAll);
        assert!(job.edit.segments.is_empty());
        assert_eq!(
            steps(&job).as_deref(),
            Some(t!("three_d.segments.undo_release_all"))
        );
        let (model, edit3d) = job.model_and_edit().unwrap();
        edit3d.undo(model);
        assert_eq!(job.edit.segments, all);

        // Regenerated: the segment goes over to the new model's atoms of the same drawing atoms.
        let mut drawing = drawing.clone();
        let o = drawing.atoms[2].id;
        let n = drawing.add_atom("N".to_owned(), [3.9, 0.0], 0);
        drawing.add_bond(o, n, chembuider_rs::BondOrder::Single);
        job.generate(&drawing, &config);
        finish(&mut job);
        let carried = job.edit.segments.clone();
        assert_eq!(carried.list, all.list, "the same segment, settings and all");
        let model = job.model().unwrap();
        let unsegmented: Vec<&str> = (0..model.atoms.len())
            .filter(|&a| carried.of(a).is_none())
            .map(|a| model.atoms[a].element.as_str())
            .collect();
        assert_eq!(
            unsegmented,
            ["N", "H", "H"],
            "the N drawn since and its hydrogens"
        );
        let (model, edit3d) = job.model_and_edit().unwrap();
        edit3d.undo(model);
        assert_eq!(job.edit.segments, all);
    }

    /// A model with segments differs from the one saved without them, and its saved state
    /// keeps them.
    #[test]
    fn segments_are_saved_with_the_model() {
        let drawing = ethanol();
        let mut job = generated_and_edited(&drawing);
        let saved = job.to_saved().0;
        assert!(!job.differs_from(saved.as_ref()));
        job.act_on_segments(Action::ByMolecule, &drawing, &Config::default());
        assert!(job.differs_from(saved.as_ref()));
        let saved = job.to_saved().0.unwrap();
        assert_eq!(saved.segments, job.edit.segments);
        let back = Job::from_saved(saved.clone());
        assert_eq!(back.edit.segments, job.edit.segments);
        assert!(!back.differs_from(Some(&saved)));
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
        assert_eq!(
            job.edit.constraints, old_constraints,
            "the first carbon is still the first atom"
        );
        let carried = job.edit.constraints.clone();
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
        assert_eq!(job.edit.constraints, carried);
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
        job.work.as_mut().unwrap().result = mpsc::channel().1;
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

    /// Wait for the thread whose cancel flag this is to end.
    fn ended(flag: &std::sync::Weak<AtomicBool>) {
        let start = std::time::Instant::now();
        while flag.strong_count() > 0 {
            assert!(start.elapsed().as_secs() < 100, "the thread goes on");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The flag of `job`'s running work.
    fn flag(job: &Job) -> std::sync::Weak<AtomicBool> {
        Arc::downgrade(&job.work.as_ref().expect("running").cancel)
    }

    /// A drawn chain of `n` carbons, long enough to take a while.
    fn chain(n: usize) -> Molecule {
        let mut drawing = Molecule::default();
        let mut last = None;
        for i in 0..n {
            let at = [i as f32, (i % 2) as f32];
            let c = drawing.add_atom("C".to_owned(), at, 0);
            if let Some(last) = last {
                drawing.add_bond(last, c, chembuider_rs::BondOrder::Single);
            }
            last = Some(c);
        }
        drawing
    }

    /// Cancelled part-way, an optimisation leaves the model, its history and the force field
    /// chosen as they were at once, and its thread stops soon after: under a force field, under
    /// AM1, and while GAFF's charges are worked out.
    #[test]
    fn a_cancelled_optimisation_leaves_everything_as_it_was() {
        const TAXOL: &str = include_str!("../../tests/data/taxol_3d.mol");
        const BIPHENYL: &str = include_str!("../../tests/data/heptyl_propoxy_biphenyl_3d.mol");
        const IBUPROFEN: &str = include_str!("../../tests/data/optimize/ibuprofen_mmff94.mol");
        // Each cancelled after so many ms, well before it is done.
        for (force_field, molfile, after) in [
            (ForceField::Mmff94, TAXOL, 20),
            (ForceField::Am1, IBUPROFEN, 200),
            (ForceField::Gaff2, BIPHENYL, 200),
        ] {
            let model = crate::three_d::model_from_molfile(molfile, ForceField::Uff);
            let drawing = Molecule::default();
            let mut job = Job::with_model(model.clone(), &drawing);
            job.force_field = force_field;
            let saved = job.to_saved().0;

            job.optimize();
            let flag = flag(&job);
            std::thread::sleep(std::time::Duration::from_millis(after));
            assert_eq!(job.poll(), None, "{force_field}: still running");
            assert_eq!(job.task(), Some(Task::Optimize));
            assert!(job.cancel(&drawing));
            assert_eq!(job.model(), Some(&model), "{force_field}");
            assert_eq!(job.force_field, force_field);
            assert!(!job.edit.can_undo());
            assert!(!job.differs_from(saved.as_ref()));
            assert_eq!(job.edit.report, None);
            ended(&flag);
            assert_eq!(job.poll(), None, "nothing arrives");
            assert_eq!(job.model(), Some(&model), "{force_field}");
            assert!(!job.cancel(&drawing), "nothing left to cancel");
        }
    }

    /// Cancelled part-way, a generation leaves the model it was to replace with its history,
    /// and is not started over by the 3D view; without one there is none.
    #[test]
    fn a_cancelled_generation_leaves_the_old_model_or_none() {
        let long = chain(80);
        let mut job = Job::default();
        job.generate(&long, &Config::default());
        let first = flag(&job);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(job.poll(), None, "still running");
        assert!(job.cancel(&long));
        assert!(matches!(job.state, JobState::Idle));
        ended(&first);
        assert_eq!(job.poll(), None);
        assert!(matches!(job.state, JobState::Idle));

        let mut drawing = ethanol();
        let mut job = generated_and_edited(&drawing);
        let before = job.model().unwrap().clone();
        let edit = job.edit.clone();
        for i in 0..40 {
            drawing.add_atom("C".to_owned(), [2.0 * i as f32, 20.0], 0);
        }
        job.generate(&drawing, &Config::default());
        assert!(job.cancel(&drawing));
        assert_eq!(job.model(), Some(&before));
        assert_eq!(job.edit.undo_label(), edit.undo_label());
        assert_eq!(job.edit.constraints, edit.constraints);
        assert_eq!(job.edit.report, edit.report);
        assert!(job.is_stale(&drawing));
        assert!(!job.regenerate_if_stale(&drawing, &Config::default()));
        // Asked for, or drawn on, it is made again.
        drawing.add_atom("N".to_owned(), [9.0, 0.0], 0);
        assert!(job.regenerate_if_stale(&drawing, &Config::default()));
        // A document closed meanwhile stops the thread too.
        let flag = flag(&job);
        drop(job);
        ended(&flag);
    }

    /// A result that comes after its job was cancelled is dropped, also when a new job runs by
    /// then: that one goes on and gives its own.
    #[test]
    fn a_late_result_does_not_touch_the_next_job() {
        let drawing = ethanol();
        let mut job = generated_and_edited(&drawing);
        let before = job.model().unwrap().clone();
        let gated = |job: &mut Job, energy: f64| {
            let (open, gate) = mpsc::channel::<()>();
            let mut model = before.clone();
            model.energy = energy;
            job.previous = job.model().cloned();
            // As a job that was done just as it was cancelled: it takes no notice.
            job.spawn(Task::Optimize, move |_| {
                gate.recv().ok();
                Ok(model)
            });
            open
        };
        let late = gated(&mut job, 1.0);
        let old = flag(&job);
        assert!(job.cancel(&drawing));
        let next = gated(&mut job, 2.0);
        late.send(()).unwrap();
        ended(&old);
        assert_eq!(job.poll(), None);
        assert!(job.is_running(), "the new job");
        assert_eq!(job.shown_model(), Some(&before));
        next.send(()).unwrap();
        finish(&mut job);
        assert_eq!(job.model().unwrap().energy, 2.0);

        // One that has arrived but was not collected yet when it is cancelled.
        let done = gated(&mut job, 3.0);
        let old = flag(&job);
        done.send(()).unwrap();
        // Only the job's own is left once the thread has ended.
        while old.strong_count() > 1 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(job.cancel(&drawing));
        assert_eq!(job.poll(), None);
        assert_eq!(job.model().unwrap().energy, 2.0);
    }

    /// The hydrogens of `model` bonded to `atom`, in order.
    fn hydrogens_on(model: &Model3d, atom: usize) -> Vec<usize> {
        let graph = edit::graph(model);
        graph
            .neighbors(atom)
            .iter()
            .copied()
            .filter(|&n| model.atoms[n].element == "H")
            .collect()
    }

    /// Regenerating over a model with segments, a fixed atom, restraints and dihedral
    /// interactions keeps those whose atoms are all still drawn, on the same atoms of the new
    /// model (a hydrogen by its heavy atom), lets go of the rest, and says which in the panel
    /// and the status bar; undo brings back the old model with all of its own.
    #[test]
    fn regenerating_carries_over_what_names_atoms_still_drawn() {
        let mut drawing = ethanol();
        let mut job = generated_and_edited(&drawing);
        let config = Config::default();
        // The methyl (C1 and its hydrogens) a segment of its own, its settings changed.
        job.act_on_segments(Action::Split(0, 1), &drawing, &config);
        let mut methyl = job.edit.segments.list[0].clone();
        methyl.name = "MET".to_owned();
        methyl.visible = false;
        let (model, edit3d) = job.model_and_edit().unwrap();
        edit3d.edit_segment(model, methyl.clone(), "name");
        let h1 = hydrogens_on(model, 0);
        let h2 = hydrogens_on(model, 1);
        assert_eq!((h1.len(), h2.len()), (3, 2));
        // On the O (atom 2), which is about to go: the fixed atom, a distance and an
        // interaction. On the carbons and their hydrogens: an angle and an interaction.
        edit3d.anchor = Some(2);
        edit3d.constrain(&[0, 2], 2.4);
        edit3d.constrain(&[h1[1], 0, 1], 109.0);
        let gone = PeriodicTorsion::with_minimum_at([h1[0], 0, 1, 2], 1.0, 3, 60.0);
        let kept = PeriodicTorsion::with_minimum_at([h1[2], 0, 1, h2[1]], 2.0, 3, 180.0);
        edit3d.set_torsion_terms(vec![gone, kept]);
        let before = job.model().unwrap().clone();
        let old_edit = job.edit.clone();

        // The O becomes a Cl: chloroethane.
        let o = drawing.atoms[2].id;
        let c2 = drawing.atoms[1].id;
        drawing.remove_atom(o);
        let cl = drawing.add_atom("Cl".to_owned(), [2.6, 0.0], 0);
        drawing.add_bond(c2, cl, chembuider_rs::BondOrder::Single);
        job.generate(&drawing, &config);
        let message = finish(&mut job);
        let model = job.model().unwrap_or_else(|| panic!("{message}")).clone();
        assert_eq!(model.formula, "C2H5Cl");
        let (n1, n2) = (hydrogens_on(&model, 0), hydrogens_on(&model, 1));

        let segments = &job.edit.segments;
        assert_eq!(
            segments.list,
            vec![methyl],
            "the same segment, settings and all"
        );
        let mut expected = vec![0];
        expected.extend(&n1);
        expected.sort_unstable();
        assert_eq!(segments.atoms_of(segments.list[0].id), expected);
        assert_eq!(job.edit.anchor, None, "it was the O");
        assert_eq!(
            job.edit.constraints,
            vec![Constraint::Fix(0), Constraint::Angle([n1[1], 0, 1], 109.0)],
            "the first carbon fixed (by `generated_and_edited`) and the angle"
        );
        assert_eq!(
            job.edit.torsion_terms,
            vec![PeriodicTorsion {
                atoms: [n1[2], 0, 1, n2[1]],
                ..kept
            }]
        );
        assert!(
            job.energy_pending(),
            "the interaction is not in the generated energy"
        );
        let report = t!(
            "three_d.job.carried_and_dropped",
            kept = [
                tn!("three_d.job.carry_segments", 1),
                tn!("three_d.job.carry_restraints", 2),
                tn!("three_d.job.carry_interactions", 1),
            ]
            .join(t!("three_d.job.carry_list_separator")),
            dropped = [
                t!("three_d.job.carry_anchor").to_owned(),
                tn!("three_d.job.carry_restraints", 1),
                tn!("three_d.job.carry_interactions", 1),
            ]
            .join(t!("three_d.job.carry_list_separator"))
        );
        assert_eq!(job.edit.report, Some((report.clone(), true)));
        assert!(message.ends_with(&report), "{message}");
        while job.energy_pending() {
            job.poll();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        // Undone: the old model with everything of its own.
        let (current, edit3d) = job.model_and_edit().unwrap();
        edit3d.undo(current);
        assert_eq!(job.model().map(|m| &m.atoms), Some(&before.atoms));
        assert_eq!(job.edit.segments, old_edit.segments);
        assert_eq!(job.edit.anchor, Some(2));
        assert_eq!(job.edit.constraints, old_edit.constraints);
        assert_eq!(job.edit.torsion_terms, old_edit.torsion_terms);
    }

    /// Without anything naming atoms, regenerating says nothing of carrying; a model whose
    /// atoms were deleted by hand (so which drawing atom each is is no longer known) lets go
    /// of everything, and says so.
    #[test]
    fn what_cannot_be_matched_to_the_drawing_is_let_go() {
        let mut drawing = ethanol();
        let mut job = Job {
            force_field: ForceField::Uff,
            ..Job::default()
        };
        let config = Config::default();
        job.generate(&drawing, &config);
        finish(&mut job);
        drawing.add_atom("N".to_owned(), [9.0, 0.0], 0);
        job.generate(&drawing, &config);
        finish(&mut job);
        assert_eq!(job.edit.report, None);

        job.act_on_segments(Action::ByMolecule, &drawing, &config);
        let (model, edit3d) = job.model_and_edit().unwrap();
        edit3d.anchor = Some(0);
        let last = model.atoms.len() - 1;
        let mut next = model.clone();
        next.atoms.pop();
        next.bonds.retain(|b| b.begin != last && b.end != last);
        let map: Vec<Option<usize>> = (0..model.atoms.len())
            .map(|i| (i < last).then_some(i))
            .collect();
        edit3d.restructure(model, next, &map, "delete");
        assert!(job.drawing_atoms().is_none());

        drawing.add_atom("O".to_owned(), [12.0, 0.0], 0);
        job.generate(&drawing, &config);
        finish(&mut job);
        assert!(job.edit.segments.is_empty());
        assert_eq!(job.edit.anchor, None);
        let dropped = t!(
            "three_d.job.dropped",
            dropped = [
                tn!("three_d.job.carry_segments", 2),
                t!("three_d.job.carry_anchor").to_owned(),
            ]
            .join(t!("three_d.job.carry_list_separator"))
        );
        assert_eq!(job.edit.report, Some((dropped, true)));
    }

    /// A segment of a label's atoms follows the label: the new model's atoms written out from
    /// it are in it, also when the label now reads otherwise.
    #[test]
    fn a_label_s_segment_follows_the_label() {
        let mut drawing = Molecule::default();
        let c1 = drawing.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let c2 = drawing.add_atom("C".to_owned(), [1.3, 0.75], 0);
        let ome = drawing.add_atom("OMe".to_owned(), [2.6, 0.0], 0);
        drawing.add_bond(c1, c2, chembuider_rs::BondOrder::Single);
        drawing.add_bond(c2, ome, chembuider_rs::BondOrder::Single);
        let mut job = Job {
            force_field: ForceField::Uff,
            ..Job::default()
        };
        let config = Config::default();
        job.generate(&drawing, &config);
        finish(&mut job);
        job.act_on_segments(Action::ByLabel, &drawing, &config);
        let formula = |job: &Job| {
            let segments = &job.edit.segments;
            assert_eq!(segments.list.len(), 1);
            let model = job.model().unwrap();
            let mut elements: Vec<&str> = segments
                .atoms_of(segments.list[0].id)
                .into_iter()
                .map(|a| model.atoms[a].element.as_str())
                .collect();
            elements.sort_unstable();
            elements.concat()
        };
        assert_eq!(formula(&job), "CHHHO");

        let n = drawing.add_atom("N".to_owned(), [-1.3, 0.75], 0);
        drawing.add_bond(c1, n, chembuider_rs::BondOrder::Single);
        job.generate(&drawing, &config);
        finish(&mut job);
        assert_eq!(formula(&job), "CHHHO", "another atom drawn");

        drawing.atom_by_id_mut(ome).unwrap().element = "OEt".to_owned();
        job.generate(&drawing, &config);
        finish(&mut job);
        assert_eq!(formula(&job), "CCHHHHHO", "the label now an ethoxy");
        assert_eq!(
            job.edit.report,
            Some((
                t!(
                    "three_d.job.carried",
                    kept = tn!("three_d.job.carry_segments", 1)
                ),
                false
            ))
        );
    }

    /// Showing the 3D view regenerates a model of the drawing once the drawing has changed —
    /// not without a model, not one read from a file, not once its part of the drawing is gone,
    /// and not again for a drawing whose regeneration was undone or failed, until the drawing
    /// changes further.
    #[test]
    fn a_stale_model_is_regenerated_once_for_each_drawing() {
        let config = Config::default();
        let mut drawing = ethanol();
        let mut none = Job::default();
        assert!(!none.regenerate_if_stale(&drawing, &config), "no model");
        assert!(matches!(none.state, JobState::Idle));

        let mut job = generated_and_edited(&drawing);
        assert!(!job.regenerate_if_stale(&drawing, &config), "current");
        assert!(!job.is_running());

        let o = drawing.atoms[2].id;
        let n = drawing.add_atom("N".to_owned(), [3.9, 0.0], 0);
        drawing.add_bond(o, n, chembuider_rs::BondOrder::Single);
        assert!(job.regenerate_if_stale(&drawing, &config));
        assert!(job.is_running());
        assert!(
            !job.regenerate_if_stale(&drawing, &config),
            "already running"
        );
        finish(&mut job);
        assert!(!job.is_stale(&drawing));
        assert_eq!(job.edit.undo_label(), Some(t!("three_d.job.undo_generate")));

        // Undone: the old model stays, stale, until the drawing changes again.
        let (model, edit3d) = job.model_and_edit().unwrap();
        edit3d.undo(model);
        assert!(job.is_stale(&drawing));
        assert!(!job.regenerate_if_stale(&drawing, &config), "declined");
        assert!(!job.is_running());
        let cl = drawing.add_atom("Cl".to_owned(), [5.2, 0.0], 0);
        drawing.add_bond(n, cl, chembuider_rs::BondOrder::Single);
        assert!(job.regenerate_if_stale(&drawing, &config), "edited further");
        finish(&mut job);
        assert!(!job.is_stale(&drawing));

        // A failure keeps the model, says why, and is not tried again for that drawing.
        let before = job.model().unwrap().clone();
        drawing.atom_by_id_mut(cl).unwrap().element = "Qq".to_owned();
        assert!(job.regenerate_if_stale(&drawing, &config));
        assert!(!job.is_running(), "fails at once");
        assert_eq!(job.model(), Some(&before));
        let message = job.poll().expect("why");
        assert!(
            message.ends_with(&t!("three_d.job.regenerate_failed", error = "")),
            "{message}"
        );
        assert!(!job.regenerate_if_stale(&drawing, &config), "not again");
        assert_eq!(job.poll(), None);

        // The manual button regenerates on demand all the same.
        drawing.atom_by_id_mut(cl).unwrap().element = "Cl".to_owned();
        job.generate(&drawing, &config);
        finish(&mut job);
        assert!(!job.is_stale(&drawing));

        // A model read from a file.
        let mut read = Job::with_model(job.model().unwrap().clone(), &drawing);
        drawing.add_atom("Br".to_owned(), [9.0, 9.0], 0);
        assert!(read.is_stale(&drawing));
        assert!(!read.regenerate_if_stale(&drawing, &config), "from a file");
        assert!(!read.is_running());
    }

    /// A model of one molecule of the drawing is not regenerated once that molecule is gone
    /// from the drawing (the model stays, stale).
    #[test]
    fn a_model_of_a_part_no_longer_drawn_is_not_regenerated() {
        let config = Config::default();
        let mut drawing = ethanol();
        let scope: Vec<u32> = drawing.atoms.iter().map(|a| a.id).collect();
        let far = drawing.add_atom("N".to_owned(), [9.0, 0.0], 0);
        let mut job = Job {
            force_field: ForceField::Uff,
            ..Job::default()
        };
        job.generate_part(&drawing, Some(scope.clone()), &config);
        finish(&mut job);
        for id in scope {
            drawing.remove_atom(id);
        }
        assert!(drawing.atom_by_id(far).is_some());
        assert!(job.is_stale(&drawing));
        assert!(!job.regenerate_if_stale(&drawing, &config));
        assert!(!job.is_running());
        assert!(job.model().is_some());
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
