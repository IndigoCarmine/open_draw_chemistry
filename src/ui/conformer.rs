//! The 配座探索 (conformational search) panel, a tab of the 3D panel: search the 3D model's
//! conformers in the background, list them lowest energy first, put one into the model with a
//! click (one undoable step), and save them all as an SD file. Its 手法 offers, beside the
//! conformer search's own methods, the ２量体 search of how two molecules sit against each other
//! ([`super::dimer::panel`]), chosen at first for a model of two molecules.

use std::collections::BTreeSet;
use std::time::Duration;

use egui::{Color32, RichText};

use super::compare::{self, CompareItem, CompareRequest};
use crate::compute::{self, Devices, Status};
use crate::conformer::{Method, Run, Settings, hopping};
use crate::document::Document;
use crate::scan::run::format_duration;
use crate::theme;
use crate::three_d::ENERGY_UNIT;
use crate::widgets::button::{Button, Press};

/// The gas constant (kcal/mol/K).
const GAS_CONSTANT: f64 = 1.987_204e-3;

/// The panel's state (not saved).
#[derive(Debug, Default)]
pub struct ConformerPanel {
    /// The settings as being edited; the force field and the solvent are the document's until
    /// changed.
    settings: Settings,
    force_field_chosen: bool,
    solvation_chosen: bool,
    /// The conformer last put into the model (its rank).
    applied: Option<usize>,
    /// The last problem or confirmation, and whether it is a problem.
    message: Option<(String, bool)>,
    /// Whether the ２量体 method is chosen; `None` until the user chooses a method: then it is
    /// for a model of two molecules ([`searches_dimers`]).
    dimers: Option<bool>,
    /// The conformers compared in the 3D view (their ranks), set by the 3D panel each frame to
    /// mark them in the list.
    pub compared: BTreeSet<usize>,
    /// What the list asked of the comparison, for the 3D panel to pass on ([`super::compare`]).
    pub compare: Option<CompareRequest>,
}

/// Whether the panel shows the dimer search: the method chosen, or until one is, whether the
/// model is two molecules (`molecules`, `None` without a model).
fn searches_dimers(win: &ConformerPanel, molecules: Option<usize>) -> bool {
    win.dimers.unwrap_or(molecules == Some(2))
}

/// Keep every document's search collecting its conformers, also while its tab is not shown;
/// keeps frames coming while any runs.
pub fn poll(ctx: &egui::Context, docs: &mut [Document]) {
    let mut running = false;
    for doc in docs {
        if let Some(run) = &mut doc.conformers {
            run.poll();
            running |= run.is_running();
        }
    }
    if running {
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

fn muted(ui: &egui::Ui, text: impl Into<String>) -> RichText {
    RichText::new(text.into())
        .size(11.0)
        .color(theme::muted(ui.visuals().dark_mode))
}

fn warn_color(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        theme::ORANGE_ON_DARK
    } else {
        theme::ORANGE_TEXT
    }
}

/// The panel's contents (a tab of the 3D panel): the method, then the conformer search, or the
/// dimer search with `dimers`' state when that is the method. Returns a message for the status
/// bar when a conformer or a dimer was put into the model.
pub fn panel(
    ui: &mut egui::Ui,
    win: &mut ConformerPanel,
    dimers: &mut super::dimer::DimerPanel,
    doc: Option<&mut Document>,
) -> Option<String> {
    ui.spacing_mut().item_spacing.y = 6.0;
    let Some(doc) = doc else {
        ui.label(muted(ui, t!("conformer.window.no_document")));
        return None;
    };
    let molecules = doc.three_d.model().map(crate::softcore::molecule_count);
    let running = doc.conformers.as_ref().is_some_and(Run::is_running)
        || doc
            .dimers
            .as_ref()
            .is_some_and(crate::dimer::Run::is_running);
    method_row(ui, win, molecules, running);
    if searches_dimers(win, molecules) {
        return super::dimer::panel(ui, dimers, Some(doc));
    }
    if !win.force_field_chosen {
        win.settings.force_field = doc.three_d.force_field;
    }
    if !win.solvation_chosen {
        win.settings.solvation = doc.three_d.solvation;
    }
    setup(ui, win, doc);
    if let Some((text, problem)) = &win.message {
        let text = RichText::new(text);
        ui.label(if *problem {
            text.color(warn_color(ui))
        } else {
            text
        });
    }
    ui.separator();
    results(ui, win, doc)
}

/// The 手法 row: the conformer search's methods and the ２量体 search, not changed while either
/// runs.
fn method_row(
    ui: &mut egui::Ui,
    win: &mut ConformerPanel,
    molecules: Option<usize>,
    running: bool,
) {
    let dimers = searches_dimers(win, molecules);
    ui.add_enabled_ui(!running, |ui| {
        egui::Grid::new("search_method")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label(t!("conformer.window.method"));
                let (label, tip) = if dimers {
                    (
                        t!("conformer.method.dimer"),
                        t!("conformer.method.dimer_tip"),
                    )
                } else {
                    (win.settings.method.label(), win.settings.method.tip())
                };
                egui::ComboBox::from_id_salt("conformer_method")
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for method in Method::ALL {
                            let chosen = !dimers && win.settings.method == method;
                            if ui
                                .selectable_label(chosen, method.label())
                                .on_hover_text(method.tip())
                                .clicked()
                            {
                                win.settings.method = method;
                                win.dimers = Some(false);
                            }
                        }
                        if ui
                            .selectable_label(dimers, t!("conformer.method.dimer"))
                            .on_hover_text(t!("conformer.method.dimer_tip"))
                            .clicked()
                        {
                            win.dimers = Some(true);
                        }
                    })
                    .response
                    .on_hover_text(tip);
                ui.end_row();
            });
    });
}

/// The settings, and starting or cancelling the search.
fn setup(ui: &mut egui::Ui, win: &mut ConformerPanel, doc: &mut Document) {
    let running = doc.conformers.as_ref().is_some_and(Run::is_running);
    let atoms = doc.three_d.model().map(|m| m.atoms.len());
    let hops = win.settings.method == Method::MonteCarlo;
    ui.label(muted(
        ui,
        if hops {
            t!("conformer.window.intro_hops")
        } else {
            t!("conformer.window.intro")
        },
    ));
    // The conformers of a complex keep its molecules where they are, but for Monte Carlo's.
    let molecules = doc.three_d.model().map(crate::softcore::molecule_count);
    if let Some(n) = molecules.filter(|&n| n > 1) {
        ui.label(
            RichText::new(if hops {
                t!("conformer.window.molecules_move", count = n)
            } else {
                t!("conformer.window.several_molecules", count = n)
            })
            .color(warn_color(ui)),
        );
    }

    // Above the settings: their widest row may be wider than the panel, and text below wraps
    // where it ends.
    if hops && hopping::is_slow(win.settings.force_field) {
        ui.label(
            RichText::new(t!(
                "conformer.window.slow_hops",
                force_field = win.settings.force_field
            ))
            .color(warn_color(ui)),
        );
    }

    ui.add_enabled_ui(!running, |ui| {
        egui::Grid::new("conformer_settings")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                let s = &mut win.settings;
                if hops {
                    hop_rows(ui, s);
                } else {
                    ui.label(t!("conformer.window.starts"));
                    ui.add(egui::DragValue::new(&mut s.starts).range(1..=usize::MAX))
                        .on_hover_text(t!("conformer.window.starts_tip"));
                    ui.end_row();
                }

                ui.label(t!("conformer.window.rmsd"));
                ui.add(
                    egui::DragValue::new(&mut s.rmsd_threshold)
                        .range(0.01..=5.0)
                        .speed(0.01)
                        .max_decimals(2)
                        .suffix(" Å"),
                )
                .on_hover_text(t!("conformer.window.rmsd_tip"));
                ui.end_row();

                ui.label(t!("conformer.window.energy_window"));
                ui.add(
                    egui::DragValue::new(&mut s.energy_window)
                        .range(0.0..=1000.0)
                        .speed(0.1)
                        .max_decimals(1)
                        .suffix(format!(" {ENERGY_UNIT}")),
                )
                .on_hover_text(t!("conformer.window.energy_window_tip"));
                ui.end_row();

                ui.label(t!("conformer.window.force_field"));
                ui.horizontal(|ui| {
                    if crate::ui::view3d::force_field_picker(
                        ui,
                        "conformer_force_field",
                        &mut s.force_field,
                    ) {
                        win.force_field_chosen = true;
                    }
                });
                ui.end_row();

                ui.label(t!("conformer.window.solvent"));
                ui.horizontal(|ui| {
                    if crate::ui::view3d::solvation_picker(
                        ui,
                        "conformer_solvent",
                        &mut s.solvation,
                        s.force_field,
                    ) {
                        win.solvation_chosen = true;
                    }
                });
                ui.end_row();

                ui.label(t!("conformer.window.seed"));
                ui.add(egui::DragValue::new(&mut win.settings.seed).range(0..=u32::MAX as u64))
                    .on_hover_text(t!("conformer.window.seed_tip"));
                ui.end_row();

                devices_row(ui);
            });
    });

    if let Some(m) = doc.three_d.model() {
        crate::ui::view3d::caveats_of_model(ui, m, win.settings.force_field);
    }

    let refused = match atoms {
        None => Some(t!("conformer.window.no_model").to_owned()),
        Some(_) => None,
    };
    if let Some(why) = &refused {
        ui.label(RichText::new(why).color(warn_color(ui)));
    } else if let Some(n) = atoms {
        ui.label(muted(ui, t!("conformer.window.summary", atoms = n)));
    }

    let ready = refused.is_none() && !doc.three_d.is_running();
    let (button, run) = Button::new(t!("conformer.window.start"))
        .enabled(ready)
        .stops(t!("common.cancel"), running)
        .show(ui);
    button.on_disabled_hover_text(t!("conformer.window.start_disabled_tip"));
    match (run, &mut doc.conformers) {
        (Some(Press::Start), _) => start(win, doc),
        (Some(Press::Stop), Some(run)) => run.cancel(),
        _ => {}
    }
}

/// What the searches may run on: a setting of the app, not of this search.
fn devices_row(ui: &mut egui::Ui) {
    ui.label(t!("compute.devices.label"));
    let mut devices = compute::devices();
    egui::ComboBox::from_id_salt("conformer_devices")
        .selected_text(devices.label())
        .show_ui(ui, |ui| {
            for choice in Devices::ALL {
                if ui
                    .selectable_value(&mut devices, choice, choice.label())
                    .clicked()
                {
                    compute::set_devices(choice);
                    if choice == Devices::Automatic {
                        compute::gpu::allow_again();
                    }
                }
            }
        })
        .response
        .on_hover_text(t!("compute.devices.tip"));
    ui.end_row();
}

/// The settings only the Monte Carlo method has.
fn hop_rows(ui: &mut egui::Ui, s: &mut Settings) {
    ui.label(t!("conformer.window.chains"));
    ui.add(egui::DragValue::new(&mut s.chains).range(1..=10_000))
        .on_hover_text(t!("conformer.window.chains_tip"));
    ui.end_row();

    ui.label(t!("conformer.window.hops"));
    ui.add(egui::DragValue::new(&mut s.hops).range(1..=100_000))
        .on_hover_text(t!("conformer.window.hops_tip"));
    ui.end_row();

    ui.label(t!("conformer.window.temperature"));
    let kt = GAS_CONSTANT * s.temperature;
    ui.add(
        egui::DragValue::new(&mut s.temperature)
            .range(1.0..=10_000.0)
            .speed(5.0)
            .max_decimals(0)
            .suffix(" K"),
    )
    .on_hover_text(t!(
        "conformer.window.temperature_tip",
        kt = format!("{kt:.2}"),
        unit = ENERGY_UNIT
    ));
    ui.end_row();

    if hopping::is_slow(s.force_field) {
        ui.label(t!(
            "conformer.window.finalists",
            force_field = s.force_field
        ));
        ui.add(egui::DragValue::new(&mut s.starts).range(1..=usize::MAX))
            .on_hover_text(t!(
                "conformer.window.finalists_tip",
                force_field = s.force_field
            ));
        ui.end_row();
    }
}

fn start(win: &mut ConformerPanel, doc: &mut Document) {
    let Some(model) = doc.three_d.model() else {
        return;
    };
    let constraints = doc.three_d.edit.active_constraints(model.atoms.len());
    let terms = doc.three_d.edit.active_torsion_terms(model.atoms.len());
    match Run::start(model, win.settings, &constraints, &terms) {
        Ok(run) => {
            doc.conformers = Some(run);
            win.applied = None;
            win.message = None;
        }
        Err(e) => win.message = Some((e, true)),
    }
}

/// The progress, the conformers found, and saving them.
fn results(ui: &mut egui::Ui, win: &mut ConformerPanel, doc: &mut Document) -> Option<String> {
    let Some(run) = &doc.conformers else {
        ui.label(muted(ui, t!("conformer.window.not_run")));
        return None;
    };
    let progress = run.progress();
    let found = run.conformers.len();
    let hops = run.counts_hops();
    if run.is_running() {
        ui.horizontal_wrapped(|ui| {
            ui.spinner();
            let elapsed = format_duration(progress.elapsed);
            let mut text = if hops {
                t!(
                    "conformer.window.progress_hops",
                    done = progress.done,
                    total = progress.total,
                    elapsed = elapsed
                )
            } else {
                t!(
                    "conformer.window.progress",
                    done = progress.done,
                    total = progress.total,
                    found = found,
                    elapsed = elapsed
                )
            };
            if let Some(best) = run.best() {
                text.push_str(&t!(
                    "conformer.window.progress_best",
                    energy = format!("{best:.2}"),
                    unit = ENERGY_UNIT
                ));
            }
            if let Some(left) = progress.left {
                text.push_str(&t!(
                    "conformer.window.time_left",
                    left = format_duration(left)
                ));
            }
            ui.label(text);
        });
        ui.add(egui::ProgressBar::new(
            progress.done as f32 / progress.total.max(1) as f32,
        ));
    } else if let Some(e) = run.error() {
        ui.label(RichText::new(t!("conformer.window.failed", error = e)).color(warn_color(ui)));
    } else {
        let elapsed = format_duration(progress.elapsed);
        ui.label(if hops && run.was_cancelled() {
            t!(
                "conformer.window.cancelled_hops",
                found = found,
                done = progress.done,
                total = progress.total,
                elapsed = elapsed
            )
        } else if hops {
            t!(
                "conformer.window.done_hops",
                found = found,
                total = progress.total,
                elapsed = elapsed
            )
        } else if run.was_cancelled() {
            t!(
                "conformer.window.cancelled",
                found = found,
                done = progress.done,
                total = progress.total,
                elapsed = elapsed
            )
        } else {
            t!(
                "conformer.window.done",
                found = found,
                total = progress.total,
                elapsed = elapsed
            )
        });
    }
    let devices = run.devices();
    if run.is_running() || devices != Status::default() {
        // A wide row above may have made the panel's contents wider than what is seen of them.
        let seen = ui.clip_rect().right() - ui.cursor().left();
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width().min(seen));
            ui.label(muted(ui, devices.text(run.is_running())));
        });
    }
    if progress.failed > 0 {
        ui.label(muted(
            ui,
            if hops {
                t!("conformer.window.refused_hops", failed = progress.failed)
            } else {
                t!("conformer.window.failed_starts", failed = progress.failed)
            },
        ));
    }
    if hops && found == hopping::MAX_LISTED {
        ui.label(muted(ui, t!("conformer.window.most_listed", count = found)));
    }
    let fits = doc.three_d.model().is_some_and(|m| run.fits(m));
    if found > 0 && !fits {
        ui.label(RichText::new(t!("conformer.apply.model_changed")).color(warn_color(ui)));
    }
    if found == 0 {
        return None;
    }

    ui.horizontal(|ui| {
        ui.label(muted(ui, t!("compare.list.hint", max = compare::MAX_PANES)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(
                    !run.is_running(),
                    Button::new(t!("conformer.window.save_sdf")),
                )
                .on_hover_text(t!("conformer.window.save_sdf_tip"))
                .clicked()
            {
                win.message = Some(save_sdf(run));
            }
        });
    });

    let lowest = run.lowest().unwrap_or(0.0);
    let mut clicked = None;
    egui::Grid::new("conformer_list")
        .num_columns(4)
        .striped(true)
        .spacing([16.0, 4.0])
        .show(ui, |ui| {
            ui.label(RichText::new("#").strong());
            ui.label(
                RichText::new(t!("conformer.window.relative_energy", unit = ENERGY_UNIT)).strong(),
            );
            ui.label(RichText::new(t!("conformer.window.energy", unit = ENERGY_UNIT)).strong());
            ui.label(RichText::new(t!("conformer.window.converged")).strong());
            ui.end_row();
            for (rank, c) in run.conformers.iter().enumerate() {
                let selected = win.applied == Some(rank);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            fits,
                            egui::Button::selectable(selected, format!("{}", rank + 1)),
                        )
                        .on_hover_text(format!(
                            "{}\n{}",
                            t!("conformer.window.apply_tip"),
                            t!("compare.list.shift_tip")
                        ))
                        .clicked()
                    {
                        // Only once the search has ended: until then the ranks move.
                        if compare::shift_held(ui) {
                            if !run.is_running() {
                                win.compare = doc
                                    .three_d
                                    .model()
                                    .and_then(|model| CompareItem::conformer(run, model, rank))
                                    .map(CompareRequest::Toggle);
                            }
                        } else {
                            clicked = Some(rank);
                        }
                    }
                    if win.compared.contains(&rank) {
                        ui.label(RichText::new("●").color(theme::accent(ui.visuals().dark_mode)))
                            .on_hover_text(t!("compare.list.compared_tip"));
                    }
                });
                ui.label(format!("{:.2}", c.energy - lowest));
                ui.label(format!("{:.3}", c.energy));
                if c.converged {
                    ui.label("✔");
                } else {
                    ui.label(RichText::new("—").color(warn_color(ui)))
                        .on_hover_text(t!("conformer.window.not_converged_tip"));
                }
                ui.end_row();
            }
        });

    let rank = clicked?;
    let message = apply(doc, rank);
    win.applied = Some(rank);
    Some(message)
}

/// Put conformer `rank` into the model, as one undo step.
pub(crate) fn apply(doc: &mut Document, rank: usize) -> String {
    let Some(run) = &doc.conformers else {
        return String::new();
    };
    let Some(conformer) = run.conformers.get(rank) else {
        return String::new();
    };
    let lowest = run.lowest().unwrap_or(0.0);
    if !doc.three_d.model().is_some_and(|m| run.fits(m)) {
        return t!("conformer.apply.model_changed").into();
    }
    let Some((model, edit3d)) = doc.three_d.model_and_edit() else {
        return t!("conformer.apply.no_model").into();
    };
    edit3d.apply(
        model,
        conformer.coords.clone(),
        t!("conformer.apply.undo_label"),
    );
    t!(
        "conformer.apply.done",
        rank = rank + 1,
        energy = format!("{:.2}", conformer.energy - lowest),
        unit = ENERGY_UNIT
    )
}

fn save_sdf(run: &Run) -> (String, bool) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("SD File", &["sdf"])
        .set_file_name("conformers.sdf")
        .save_file()
    else {
        return (t!("conformer.export.cancelled").into(), false);
    };
    match crate::fs_util::write_atomically(&path, run.to_sdf().as_bytes()) {
        Ok(()) => (t!("conformer.export.done", path = path.display()), false),
        Err(e) => (t!("conformer.export.failed", error = e), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three_d::ForceField;
    use crate::three_d::Job;
    use chembuider_rs::Config;

    /// The texts one frame of the panel draws for `doc`.
    fn texts(
        win: &mut ConformerPanel,
        dimers: &mut super::super::dimer::DimerPanel,
        doc: &mut Document,
    ) -> String {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            panel(ui, win, dimers, Some(doc));
        });
        output.textures_delta.clear();
        let mut texts = String::new();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut texts);
        }
        texts
    }

    fn collect(shape: &egui::Shape, out: &mut String) {
        match shape {
            egui::Shape::Text(text) => {
                out.push_str(text.galley.text());
                out.push('\n');
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
            _ => {}
        }
    }

    /// The dimer search is one of the methods: chosen at first for a model of two molecules,
    /// not for one of one; a method the user chooses stays. A conformer method on a model of
    /// two molecules says it leaves their pose alone.
    #[test]
    fn the_dimer_search_is_a_method_chosen_for_two_molecules() {
        let mode = t!("dimer.window.mode");
        let starts = t!("conformer.window.starts");
        let several = t!("conformer.window.several_molecules", count = 2);
        let mut doc = Document::new(&Config::default(), 1);
        let mut win = ConformerPanel::default();
        let mut dimers = Default::default();

        let one = crate::conformer::tests::butane(ForceField::Uff);
        doc.three_d = Job::with_model(one, &doc.editor.molecule.clone());
        let text = texts(&mut win, &mut dimers, &mut doc);
        assert!(text.contains(starts) && !text.contains(mode), "{text}");
        assert!(!searches_dimers(&win, Some(1)));

        let pair = crate::dimer::tests::molecule("ammonium_acetate", ForceField::Uff);
        doc.three_d = Job::with_model(pair, &doc.editor.molecule.clone());
        let text = texts(&mut win, &mut dimers, &mut doc);
        assert!(text.contains(mode) && !text.contains(starts), "{text}");
        assert!(text.contains(t!("conformer.method.dimer")), "{text}");

        win.dimers = Some(false);
        let text = texts(&mut win, &mut dimers, &mut doc);
        assert!(text.contains(starts) && text.contains(&several), "{text}");
        assert!(searches_dimers(
            &ConformerPanel {
                dimers: Some(true),
                ..Default::default()
            },
            Some(1)
        ));
    }

    /// Each method shows the settings it has: Monte Carlo its chains, hops and temperature in
    /// place of the starts (under a slow force field, how many minima it minimises too), and
    /// that it moves the molecules of a model of several. Its progress counts hops.
    #[test]
    fn each_method_shows_its_own_settings() {
        let starts = t!("conformer.window.starts");
        let own = [
            t!("conformer.window.chains"),
            t!("conformer.window.hops"),
            t!("conformer.window.temperature"),
        ];
        let shared = [
            t!("conformer.window.rmsd"),
            t!("conformer.window.energy_window"),
            t!("conformer.window.force_field"),
            t!("conformer.window.solvent"),
            t!("conformer.window.seed"),
            t!("compute.devices.label"),
        ];
        let mut doc = Document::new(&Config::default(), 1);
        let mut win = ConformerPanel {
            dimers: Some(false),
            ..Default::default()
        };
        let mut dimers = Default::default();
        let pair = crate::dimer::tests::molecule("ammonium_acetate", ForceField::Uff);
        doc.three_d = Job::with_model(pair, &doc.editor.molecule.clone());
        let line = |text: &str, label: &str| text.lines().any(|l| l == label);
        for method in Method::ALL {
            win.settings.method = method;
            let text = texts(&mut win, &mut dimers, &mut doc);
            let hops = method == Method::MonteCarlo;
            assert!(line(&text, method.label()), "{text}");
            assert_eq!(line(&text, starts), !hops, "{text}");
            for label in own {
                assert_eq!(line(&text, label), hops, "{method:?} {label}: {text}");
            }
            for label in shared {
                assert!(line(&text, label), "{method:?} {label}: {text}");
            }
            let moves = t!("conformer.window.molecules_move", count = 2);
            assert_eq!(text.contains(&moves), hops, "{text}");
        }
        let am1 = ForceField::Am1;
        let finalists = t!("conformer.window.finalists", force_field = am1);
        assert!(!line(&texts(&mut win, &mut dimers, &mut doc), &finalists));
        win.settings.force_field = am1;
        win.force_field_chosen = true;
        assert!(line(&texts(&mut win, &mut dimers, &mut doc), &finalists));

        win.settings.force_field = ForceField::Uff;
        (win.settings.chains, win.settings.hops) = (2, 1_000_000);
        start(&mut win, &mut doc);
        assert_eq!(win.message, None);
        doc.conformers.as_mut().unwrap().poll();
        let text = texts(&mut win, &mut dimers, &mut doc);
        assert!(text.contains(" / 2000000 "), "{text}");
        doc.conformers.as_mut().unwrap().cancel();
        doc.conformers.as_mut().unwrap().wait();
        let run = doc.conformers.as_ref().unwrap();
        let expected = t!(
            "conformer.window.cancelled_hops",
            found = run.conformers.len(),
            done = run.progress().done,
            total = 2_000_000,
            elapsed = format_duration(run.progress().elapsed)
        );
        let text = texts(&mut win, &mut dimers, &mut doc);
        assert!(text.contains(&expected), "{text}");

        // Nothing to move: said, the last search kept.
        let rigid = crate::dimer::tests::molecule("benzene", ForceField::Uff);
        doc.three_d = Job::with_model(rigid, &doc.editor.molecule.clone());
        start(&mut win, &mut doc);
        let text = texts(&mut win, &mut dimers, &mut doc);
        assert!(
            text.contains(t!("conformer.window.nothing_to_move")),
            "{text}"
        );
    }

    /// The panel draws before, during and after a search, and clicking a conformer puts it
    /// into the model as an undoable step.
    #[test]
    fn the_window_draws_and_a_conformer_is_applied() {
        let mut doc = Document::new(&Config::default(), 1);
        let model = crate::conformer::tests::butane(ForceField::Uff);
        doc.three_d = Job::with_model(model.clone(), &doc.editor.molecule.clone());
        let mut win = ConformerPanel::default();
        let ctx = egui::Context::default();
        let draw = |doc: &mut Document, win: &mut ConformerPanel| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                panel(ui, win, &mut Default::default(), Some(doc));
            });
            output.textures_delta.clear();
        };
        draw(&mut doc, &mut win);

        win.settings.starts = 10;
        start(&mut win, &mut doc);
        assert!(doc.conformers.as_ref().is_some_and(Run::is_running));
        draw(&mut doc, &mut win);
        doc.conformers.as_mut().unwrap().wait();
        draw(&mut doc, &mut win);

        let run = doc.conformers.as_ref().unwrap();
        let last = run.conformers.len() - 1;
        let wanted = run.conformers[last].coords.clone();
        let message = apply(&mut doc, last);
        assert!(!message.is_empty());
        let applied: Vec<_> = doc
            .three_d
            .model()
            .unwrap()
            .atoms
            .iter()
            .map(|a| a.pos)
            .collect();
        assert_eq!(applied, wanted);
        assert!(doc.three_d.edit.can_undo());
        draw(&mut doc, &mut win);
    }

    /// A search saved in a package shows again once it is opened, and a conformer clicked
    /// there gives the model the same conformer gave before saving.
    #[test]
    fn a_saved_search_shows_and_applies_after_opening() {
        let dir = std::env::temp_dir().join(format!("odc-conformer-saved-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("butane.odchem");
        let mut doc = crate::document::tests::with_results();
        doc.save_as(&path, crate::io::Format::Package).unwrap();
        let mut opened = Document::from_package(
            &Config::default(),
            &path,
            crate::io::package::load(&path).unwrap(),
        );
        let mut win = ConformerPanel::default();
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            panel(ui, &mut win, &mut Default::default(), Some(&mut opened));
        });
        output.textures_delta.clear();
        let rank = doc.conformers.as_ref().unwrap().conformers.len() - 1;
        assert_eq!(apply(&mut doc, rank), apply(&mut opened, rank));
        assert_eq!(opened.three_d.model(), doc.three_d.model());
        assert!(opened.three_d.edit.can_undo());
        std::fs::remove_dir_all(&dir).ok();
    }
}
