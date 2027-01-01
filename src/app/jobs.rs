//! The calculations that run beside the window: starting them, and taking what they have done.

use super::OpenDrawApp;
use crate::document::Document;
use crate::softcore;
use crate::three_d;
use crate::ui::{self, ViewMode};

/// Put a soft-core build's `model` into `doc`'s 3D model, as one undoable step, when the model
/// is still the structure built. The status message.
pub(super) fn apply_softcore_model(doc: &mut Document, model: three_d::Model3d) -> String {
    let fits = doc
        .three_d
        .model()
        .is_some_and(|m| doc.softcore.as_ref().is_some_and(|run| run.fits(m)));
    let Some(current) = doc.three_d.model_mut().filter(|_| fits) else {
        return t!("softcore.status.model_changed").to_owned();
    };
    let before = std::mem::replace(current, model);
    let message = t!(
        "softcore.status.model_built",
        energy = format!("{:.1}", current.energy),
        unit = current.energy_unit
    );
    let next = current.clone();
    doc.three_d
        .edit
        .record_replacement(&before, &next, t!("softcore.undo_label"));
    message
}

impl OpenDrawApp {
    /// While the assembly is shown: bring its monomer that follows the active document's 3D
    /// model up to date ([`OpenDrawApp::follow_3d_model_now`]). Not while a pointer button is
    /// down, so never in the middle of a drag.
    pub(super) fn follow_3d_model(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.pointer.any_down()) {
            self.follow_3d_model_now();
        }
    }

    /// Bring the active document's assembly monomer that follows its 3D model up to date, as
    /// one assembly undo step, saying so in the status bar (see [`ui::assembly::follow_model`]):
    /// before the assembly is shown, written out or saved.
    pub(super) fn follow_3d_model_now(&mut self) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        if let Some(message) = ui::assembly::follow_model(doc, &mut self.assembly_view) {
            self.status = message;
        }
    }

    /// Collect finished 3D work, and keep frames coming while any is still running (the
    /// background thread cannot wake the UI itself).
    pub(super) fn poll_3d(&mut self, ctx: &egui::Context) {
        let mut running = false;
        for (i, doc) in self.docs.iter_mut().enumerate() {
            if let Some(message) = doc.three_d.poll()
                && i == self.active
            {
                self.status = message;
            }
            running |= doc.three_d.is_running();
        }
        if running {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// 2D の変更を 3D に: while the 3D view is shown, regenerate the active document's model
    /// when its drawing has changed since it was made, as "Regenerate from 2D" does (see
    /// [`three_d::Job::regenerate_if_stale`]: not for a model read from a file, not once its
    /// part of the drawing is gone, not again for a drawing whose regeneration was undone).
    /// Nothing runs while another view is shown, nor while a push or a soft-core build works
    /// on the model.
    pub(super) fn regenerate_shown_3d(&mut self, ctx: &egui::Context) {
        if !self.view.is_3d() {
            return;
        }
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        if doc.is_pushing() || doc.softcore.as_ref().is_some_and(softcore::Run::is_running) {
            return;
        }
        if !doc
            .three_d
            .regenerate_if_stale(&doc.editor.molecule, &self.config)
        {
            return;
        }
        if doc.three_d.is_running() {
            self.status = t!("three_d.job.auto_regenerating").to_owned();
        }
        // The next frame shows the progress, or why it could not start (see `poll_3d`).
        ctx.request_repaint();
    }

    /// Start a soft-core build of the active document's 3D model or assembly.
    pub(super) fn start_softcore(&mut self, target: softcore::Target) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        if doc.softcore.as_ref().is_some_and(softcore::Run::is_running) {
            return;
        }
        let (force_field, solvation) = (doc.three_d.force_field, doc.three_d.solvation);
        let started = match target {
            softcore::Target::Model => {
                if doc.three_d.is_running() {
                    return;
                }
                let Some(model) = doc.three_d.model() else {
                    return;
                };
                let constraints = doc.three_d.edit.active_constraints(model.atoms.len());
                let terms = doc.three_d.edit.active_torsion_terms(model.atoms.len());
                softcore::Run::start_model(model, force_field, solvation, constraints, terms)
            }
            softcore::Target::Assembly => match doc.assembly.built() {
                Ok(built) => softcore::Run::start_assembly(&built, force_field, solvation),
                Err(e) => Err(e.to_string()),
            },
        };
        match started {
            Ok(run) => {
                doc.softcore = Some(run);
                self.status = t!("softcore.status.started").to_owned();
            }
            Err(e) => self.status = e,
        }
    }

    /// Start pushing the active document's 3D model as the 3D panel is set, aimed by the
    /// camera (外力最適化, see [`crate::push`]).
    pub(super) fn start_push(&mut self) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        if doc.is_pushing() || doc.three_d.is_running() {
            return;
        }
        let (force_field, solvation) = (doc.three_d.force_field, doc.three_d.solvation);
        let job = &doc.three_d;
        let Some(model) = job.model() else {
            return;
        };
        let Some(basis) = self.view3d.screen_basis(model) else {
            self.status = t!("three_d.push.no_view").to_owned();
            return;
        };
        let selected: Vec<usize> = job.edit.selected.iter().copied().collect();
        let constraints = job.edit.active_constraints(model.atoms.len());
        let terms = job.edit.active_torsion_terms(model.atoms.len());
        let started = crate::push::Run::start(
            model,
            force_field,
            solvation,
            constraints,
            terms,
            &selected,
            &job.edit.picked,
            &self.view3d.push,
            &basis,
            doc.plate,
        );
        self.status = match started {
            Ok(run) => {
                let message = t!("three_d.push.status.started", kind = run.kind.label());
                // The plate the push drops onto is the one drawn.
                if let crate::three_d::push::Pull::Floor { plate } = run.params().pull {
                    doc.plate = Some(plate);
                }
                doc.push = Some(run);
                message
            }
            Err(e) => e,
        };
    }

    /// Put what the pushes have done into their models, each run one undoable step, and keep
    /// frames coming while any runs.
    pub(super) fn poll_push(&mut self, ctx: &egui::Context) {
        let mut running = false;
        for (i, doc) in self.docs.iter_mut().enumerate() {
            let Some(run) = &mut doc.push else {
                continue;
            };
            let polled = run.poll();
            if let Some(coords) = polled.coords {
                doc.apply_push_frame(coords);
            }
            match polled.ended {
                None => running = true,
                Some(ended) => {
                    let message = match ended {
                        Ok(()) => t!("three_d.push.status.stopped").to_owned(),
                        Err(e) => t!("three_d.push.status.failed", error = e),
                    };
                    doc.push = None;
                    if i == self.active {
                        self.status = message;
                    }
                }
            }
        }
        if running {
            ctx.request_repaint();
        }
    }

    /// Collect finished soft-core builds: a model's replaces it (one undoable step), an
    /// assembly's opens as a new document. Keeps frames coming while any runs.
    pub(super) fn poll_softcore(&mut self, ctx: &egui::Context) {
        let mut running = false;
        let mut opened = Vec::new();
        for (i, doc) in self.docs.iter_mut().enumerate() {
            let Some(run) = &mut doc.softcore else {
                continue;
            };
            let Some(outcome) = run.poll() else {
                running |= run.is_running();
                continue;
            };
            let message = match outcome {
                softcore::Outcome::Cancelled => t!("softcore.status.cancelled").to_owned(),
                softcore::Outcome::Failed(e) => t!("softcore.status.failed", error = e),
                softcore::Outcome::Built(model) => match run.target {
                    softcore::Target::Model => apply_softcore_model(doc, model),
                    softcore::Target::Assembly => {
                        let energy = format!("{:.1}", model.energy);
                        let unit = model.energy_unit.clone();
                        opened.push(model);
                        t!(
                            "softcore.status.assembly_built",
                            energy = energy,
                            unit = unit
                        )
                    }
                },
            };
            if i == self.active {
                self.status = message;
            }
        }
        for model in opened {
            match three_d::read::of_model(model) {
                Ok(structure) => {
                    self.untitled += 1;
                    self.docs.push(Document::untitled_with_structure_3d(
                        &self.config,
                        self.untitled,
                        structure,
                    ));
                    self.active = self.docs.len() - 1;
                    self.view = ViewMode::ThreeD;
                }
                Err(e) => self.status = t!("softcore.status.failed", error = e),
            }
        }
        if running {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}
