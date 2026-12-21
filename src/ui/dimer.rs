//! The ２量体探索 (dimer search) panel, a tab of the 3D panel: search how the 3D model's molecule
//! sits against a copy of itself, or its two molecules against each other (the user choosing
//! which one moves), in the background, under the 3D view's restraints; list the dimers by
//! energy with their binding and interaction energies, grouped by structure (k-means); put one
//! into the 3D model with a click (one undoable step); and save them all as an SD file.

use std::collections::BTreeSet;
use std::time::Duration;

use egui::{Color32, RichText};

use super::compare::{self, CompareItem, CompareRequest};
use crate::dimer::cluster::Clusters;
use crate::dimer::{Kind, Mode, Run, Settings};
use crate::document::Document;
use crate::scan::run::format_duration;
use crate::theme;
use crate::three_d::{ENERGY_UNIT, ForceField};

/// The panel's state (not saved).
#[derive(Debug, Default)]
pub struct DimerPanel {
    settings: Settings,
    force_field_chosen: bool,
    solvation_chosen: bool,
    /// The dimer last put into the model (its rank).
    applied: Option<usize>,
    /// Of two molecules, whether the user chose to move the one holding the model's first
    /// atom; `None` follows the 3D view ([`crate::dimer::moving_first_by_default`]).
    moving: Option<bool>,
    message: Option<(String, bool)>,
    /// The dimers compared in the 3D view (their ranks), set by the 3D panel each frame to mark
    /// them in the list.
    pub compared: BTreeSet<usize>,
    /// What the list asked of the comparison, for the 3D panel to pass on ([`super::compare`]).
    pub compare: Option<CompareRequest>,
    /// The number of clusters the user chose; `None` chooses it ([`crate::dimer::cluster::cluster`]).
    clusters: Option<usize>,
    /// Show only each cluster's lowest dimer.
    best_of_each: bool,
    /// The clusters last worked out, and what they were worked out for.
    cached: Option<(ClusterKey, Option<Clusters>)>,
}

/// What the clusters depend on: the dimers (each one's trial and energy) and the number asked.
type ClusterKey = (Vec<(usize, u64)>, Option<usize>);

impl DimerPanel {
    /// The clusters of `run`'s dimers, worked out again only when they or the number changed.
    fn clusters_of(&mut self, run: &Run) -> Option<&Clusters> {
        let key: ClusterKey = (
            run.dimers
                .iter()
                .map(|d| (d.trial, d.energy.to_bits()))
                .collect(),
            self.clusters,
        );
        if self.cached.as_ref().is_none_or(|(k, _)| *k != key) {
            let found = run.clusters(self.clusters);
            self.cached = Some((key, found));
        }
        self.cached.as_ref().and_then(|(_, c)| c.as_ref())
    }
}

/// Keep every document's search collecting its dimers, also while its tab is not shown.
pub fn poll(ctx: &egui::Context, docs: &mut [Document]) {
    let mut running = false;
    for doc in docs {
        if let Some(run) = &mut doc.dimers {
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

/// The panel's contents (a tab of the 3D panel). Returns a message for the status bar when
/// one was put into the model.
pub fn panel(
    ui: &mut egui::Ui,
    win: &mut DimerPanel,
    doc: Option<&mut Document>,
) -> Option<String> {
    ui.spacing_mut().item_spacing.y = 6.0;
    let Some(doc) = doc else {
        ui.label(muted(ui, t!("dimer.window.no_document")));
        return None;
    };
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

/// The panel's search settings, with the molecule that moves as a search started now would
/// have it.
fn search_settings(win: &DimerPanel, doc: &mut Document) -> Settings {
    let mut settings = win.settings;
    if let Some((model, edit)) = doc.three_d.model_and_edit() {
        let model: &crate::three_d::Model3d = model;
        let constraints = edit.active_constraints(model.atoms.len());
        settings.move_first = crate::dimer::kind_of(model) == Ok(Kind::Pair)
            && win.moving.unwrap_or_else(|| {
                crate::dimer::moving_first_by_default(model, edit, &constraints)
            });
    }
    settings
}

/// The settings, and starting or cancelling the search.
fn setup(ui: &mut egui::Ui, win: &mut DimerPanel, doc: &mut Document) {
    let running = doc.dimers.as_ref().is_some_and(Run::is_running);
    ui.label(muted(ui, t!("dimer.window.intro")));

    ui.add_enabled_ui(!running, |ui| {
        egui::Grid::new("dimer_settings")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                let s = &mut win.settings;
                ui.label(t!("dimer.window.mode"));
                egui::ComboBox::from_id_salt("dimer_mode")
                    .selected_text(s.mode.label())
                    .show_ui(ui, |ui| {
                        for mode in Mode::ALL {
                            ui.selectable_value(&mut s.mode, mode, mode.label())
                                .on_hover_text(mode.tip());
                        }
                    })
                    .response
                    .on_hover_text(s.mode.tip());
                ui.end_row();

                ui.label(t!("dimer.window.trials"));
                ui.add(egui::DragValue::new(&mut s.trials).range(1..=100_000))
                    .on_hover_text(t!("dimer.window.trials_tip"));
                ui.end_row();

                ui.label(t!("dimer.window.hops"));
                ui.add(egui::DragValue::new(&mut s.hops).range(0..=10_000))
                    .on_hover_text(t!("dimer.window.hops_tip"));
                ui.end_row();

                ui.label(t!("dimer.window.contact"));
                ui.add(
                    egui::DragValue::new(&mut s.contact)
                        .range(1.5..=8.0)
                        .speed(0.05)
                        .max_decimals(2)
                        .suffix(" Å"),
                )
                .on_hover_text(t!("dimer.window.contact_tip"));
                ui.end_row();

                ui.label(t!("dimer.window.temperature"));
                ui.add(
                    egui::DragValue::new(&mut s.temperature)
                        .range(0.01..=20.0)
                        .speed(0.05)
                        .max_decimals(2)
                        .suffix(format!(" {ENERGY_UNIT}")),
                )
                .on_hover_text(t!("dimer.window.temperature_tip"));
                ui.end_row();

                ui.label(t!("dimer.window.threshold"));
                ui.add(
                    egui::DragValue::new(&mut s.threshold)
                        .range(0.01..=5.0)
                        .speed(0.01)
                        .max_decimals(2)
                        .suffix(" Å"),
                )
                .on_hover_text(t!("dimer.window.threshold_tip"));
                ui.end_row();

                ui.label(t!("dimer.window.energy_window"));
                ui.add(
                    egui::DragValue::new(&mut s.energy_window)
                        .range(0.0..=1000.0)
                        .speed(0.1)
                        .max_decimals(1)
                        .suffix(format!(" {ENERGY_UNIT}")),
                )
                .on_hover_text(t!("dimer.window.energy_window_tip"));
                ui.end_row();

                ui.label(t!("dimer.window.force_field"));
                let before = s.force_field;
                egui::ComboBox::from_id_salt("dimer_force_field")
                    .selected_text(s.force_field.id())
                    .show_ui(ui, |ui| {
                        for ff in ForceField::ALL {
                            ui.selectable_value(&mut s.force_field, ff, ff.id());
                        }
                    });
                if s.force_field != before {
                    win.force_field_chosen = true;
                }
                ui.end_row();

                ui.label(t!("dimer.window.solvent"));
                let mmff = s.force_field != ForceField::Uff;
                ui.horizontal(|ui| {
                    if crate::ui::view3d::solvation_picker(
                        ui,
                        "dimer_solvent",
                        &mut s.solvation,
                        mmff,
                    ) {
                        win.solvation_chosen = true;
                    }
                });
                ui.end_row();

                ui.label(t!("dimer.window.seed"));
                ui.add(egui::DragValue::new(&mut win.settings.seed).range(0..=u32::MAX as u64))
                    .on_hover_text(t!("dimer.window.seed_tip"));
                ui.end_row();
            });
    });

    let kind = match doc.three_d.model() {
        None => Err(t!("dimer.window.no_model").to_owned()),
        Some(model) => crate::dimer::kind_of(model),
    };
    match &kind {
        Err(why) => {
            ui.label(RichText::new(why).color(warn_color(ui)));
        }
        Ok(Kind::Copies) => {
            ui.label(muted(ui, t!("dimer.window.copies")));
        }
        Ok(Kind::Pair) => {
            ui.label(muted(ui, t!("dimer.window.pair")));
            if let Some((model, edit)) = doc.three_d.model_and_edit() {
                let constraints = edit.active_constraints(model.atoms.len());
                let default = crate::dimer::moving_first_by_default(model, edit, &constraints);
                let mut first = win.moving.unwrap_or(default);
                let labels = [false, true].map(|move_first| {
                    let parts = crate::dimer::parts_of(model, move_first);
                    let formula = parts
                        .map(|p| crate::dimer::formula_of(model, &p.b))
                        .unwrap_or_default();
                    t!(
                        "dimer.window.molecule",
                        index = if move_first { 1 } else { 2 },
                        formula = formula
                    )
                });
                ui.add_enabled_ui(!running, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(t!("dimer.window.moving"));
                        egui::ComboBox::from_id_salt("dimer_moving")
                            .selected_text(&labels[usize::from(first)])
                            .show_ui(ui, |ui| {
                                for move_first in [true, false] {
                                    ui.selectable_value(
                                        &mut first,
                                        move_first,
                                        &labels[usize::from(move_first)],
                                    );
                                }
                            })
                            .response
                            .on_hover_text(t!("dimer.window.moving_tip"));
                    });
                });
                if first != win.moving.unwrap_or(default) {
                    win.moving = Some(first);
                }
            }
        }
    }
    let restraints = doc.three_d.model_and_edit().map_or(0, |(model, edit)| {
        edit.active_constraints(model.atoms.len()).len()
    });
    ui.label(muted(
        ui,
        if restraints == 0 {
            t!("dimer.window.no_restraints").to_owned()
        } else {
            t!("dimer.window.restraints", count = restraints)
        },
    ));

    ui.horizontal(|ui| {
        if running {
            if ui.button(t!("common.cancel")).clicked()
                && let Some(run) = &mut doc.dimers
            {
                run.cancel();
            }
        } else {
            let ready = kind.is_ok() && !doc.three_d.is_running();
            if ui
                .add_enabled(ready, egui::Button::new(t!("dimer.window.start")))
                .on_disabled_hover_text(t!("dimer.window.start_disabled_tip"))
                .clicked()
            {
                start(win, doc);
            }
        }
    });
}

fn start(win: &mut DimerPanel, doc: &mut Document) {
    win.settings = search_settings(win, doc);
    let Some((model, edit)) = doc.three_d.model_and_edit() else {
        return;
    };
    let model: &crate::three_d::Model3d = model;
    let terms = edit.active_torsion_terms(model.atoms.len());
    let constraints = edit.active_constraints(model.atoms.len());
    match Run::start(model, win.settings, &terms, &constraints) {
        Ok(run) => {
            doc.dimers = Some(run);
            win.applied = None;
            win.message = None;
        }
        Err(e) => win.message = Some((e, true)),
    }
}

/// The progress, the dimers found, and saving them.
fn results(ui: &mut egui::Ui, win: &mut DimerPanel, doc: &mut Document) -> Option<String> {
    let Some(run) = &doc.dimers else {
        ui.label(muted(ui, t!("dimer.window.not_run")));
        return None;
    };
    let progress = run.progress();
    let found = run.dimers.len();
    if run.is_running() {
        ui.horizontal_wrapped(|ui| {
            ui.spinner();
            let mut text = t!(
                "dimer.window.progress",
                done = progress.done,
                total = progress.total,
                found = found,
                elapsed = format_duration(progress.elapsed)
            );
            if let Some(left) = progress.left {
                text.push_str(&t!("dimer.window.time_left", left = format_duration(left)));
            }
            ui.label(text);
        });
        ui.add(egui::ProgressBar::new(
            progress.done as f32 / progress.total.max(1) as f32,
        ));
    } else if let Some(e) = run.error() {
        ui.label(RichText::new(t!("dimer.window.failed", error = e)).color(warn_color(ui)));
    } else {
        let elapsed = format_duration(progress.elapsed);
        ui.label(if run.was_cancelled() {
            t!(
                "dimer.window.cancelled",
                found = found,
                done = progress.done,
                total = progress.total,
                elapsed = elapsed
            )
        } else {
            t!(
                "dimer.window.done",
                found = found,
                total = progress.total,
                elapsed = elapsed
            )
        });
    }
    if progress.failed > 0 {
        ui.label(muted(
            ui,
            t!("dimer.window.failed_trials", failed = progress.failed),
        ));
    }
    let [a, b] = run.formulas();
    ui.label(muted(
        ui,
        if run.identical() {
            t!("dimer.window.molecules_same", formula = a)
        } else {
            t!("dimer.window.molecules", a = a, b = b)
        },
    ));
    let fits = doc.three_d.model().is_some_and(|m| run.fits(m));
    if found > 0 && !fits {
        ui.label(RichText::new(t!("dimer.apply.model_changed")).color(warn_color(ui)));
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
                    egui::Button::new(t!("dimer.window.save_sdf")),
                )
                .on_hover_text(t!("dimer.window.save_sdf_tip"))
                .clicked()
            {
                win.message = Some(save_sdf(run));
            }
        });
    });

    let mut clicked = None;
    let restrained = run.has_restraints();
    let Some(run) = &doc.dimers else {
        return None;
    };
    let clusters = cluster_row(ui, win, run);
    // Each cluster's lowest dimer is its first: the dimers are listed lowest first.
    let shown = |rank: usize| match (&clusters, win.best_of_each) {
        (Some(c), true) => c.members(c.of[rank]).next() == Some(rank),
        _ => true,
    };
    egui::Grid::new("dimer_list")
        .num_columns(3 + usize::from(clusters.is_some()) + usize::from(restrained))
        .striped(true)
        .spacing([14.0, 4.0])
        .show(ui, |ui| {
            ui.label(RichText::new("#").strong());
            if clusters.is_some() {
                ui.label(RichText::new(t!("dimer.cluster.column")).strong())
                    .on_hover_text(t!("dimer.cluster.column_tip"));
            }
            ui.label(RichText::new(t!("dimer.window.binding", unit = ENERGY_UNIT)).strong())
                .on_hover_text(t!("dimer.window.binding_tip"));
            ui.label(RichText::new(t!("dimer.window.interaction", unit = ENERGY_UNIT)).strong())
                .on_hover_text(t!("dimer.window.interaction_tip"));
            if restrained {
                ui.label(RichText::new(t!("dimer.window.penalty", unit = ENERGY_UNIT)).strong())
                    .on_hover_text(t!("dimer.window.penalty_tip"));
            }
            ui.end_row();
            for (rank, d) in run.dimers.iter().enumerate() {
                if !shown(rank) {
                    continue;
                }
                let selected = win.applied == Some(rank);
                // Only once the search has ended: until then the ranks move as minima come in.
                let shift = compare::shift_held(ui) && !run.is_running();
                ui.horizontal(|ui| {
                    // With Shift held a dimer can be compared even when it cannot be applied.
                    if ui
                        .add_enabled(
                            fits || shift,
                            egui::Button::selectable(selected, format!("{}", rank + 1)),
                        )
                        .on_hover_text(format!(
                            "{}\n{}",
                            t!("dimer.window.apply_tip"),
                            t!("compare.list.shift_tip")
                        ))
                        .clicked()
                    {
                        if shift {
                            win.compare = CompareItem::dimer(run, rank).map(CompareRequest::Toggle);
                        } else if fits {
                            clicked = Some(rank);
                        }
                    }
                    if win.compared.contains(&rank) {
                        ui.label(RichText::new("●").color(theme::accent(ui.visuals().dark_mode)))
                            .on_hover_text(t!("compare.list.compared_tip"));
                    }
                });
                // The row's text in its cluster's colour.
                let color = clusters
                    .as_ref()
                    .map(|c| cluster_color(c.of[rank], ui.visuals().dark_mode));
                let cell = |text: String| match color {
                    Some(color) => RichText::new(text).color(color),
                    None => RichText::new(text),
                };
                if let Some(c) = &clusters {
                    let cluster = c.of[rank];
                    let size = c.members(cluster).count();
                    ui.label(cell(format!("■ {}", cluster + 1)).strong())
                        .on_hover_text(t!("dimer.cluster.size", count = size));
                }
                let binding = run.binding(d);
                ui.label(cell(if binding.is_finite() {
                    format!("{binding:.2}")
                } else {
                    "…".to_owned()
                }));
                ui.label(cell(format!("{:.2}", d.interaction)));
                if restrained {
                    ui.label(cell(format!("{:.2}", d.penalty)));
                }
                ui.end_row();
            }
        });

    let rank = clicked?;
    let message = apply(doc, rank);
    win.applied = Some(rank);
    Some(message)
}

/// The lowest dimer of each cluster (the first [`compare::MAX_PANES`]), to compare side by
/// side, each labelled with its cluster.
fn representatives(run: &Run, clusters: &Clusters) -> Vec<CompareItem> {
    (0..clusters.count)
        .filter_map(|c| clusters.members(c).next())
        .take(compare::MAX_PANES)
        .filter_map(|rank| {
            let mut item = CompareItem::dimer(run, rank)?;
            item.label = t!(
                "dimer.cluster.pane",
                label = item.label.as_str(),
                cluster = clusters.of[rank] + 1
            );
            Some(item)
        })
        .collect()
}

/// Cluster `c`'s colour, for text on the light or the dark theme: ten hues, repeated past
/// ten clusters.
fn cluster_color(c: usize, dark: bool) -> Color32 {
    const LIGHT: [[u8; 3]; 10] = [
        [0x1F, 0x5F, 0xA8],
        [0xAA, 0x4E, 0x18],
        [0x2C, 0x78, 0x30],
        [0xC6, 0x28, 0x28],
        [0x6A, 0x3F, 0xA0],
        [0x7B, 0x4E, 0x2E],
        [0xB0, 0x3A, 0x7A],
        [0x00, 0x79, 0x6B],
        [0x66, 0x66, 0x14],
        [0x5F, 0x63, 0x68],
    ];
    const DARK: [[u8; 3]; 10] = [
        [0x6E, 0xA8, 0xFE],
        [0xFF, 0xA4, 0x5B],
        [0x6C, 0xCB, 0x71],
        [0xFF, 0x7A, 0x7A],
        [0xB1, 0x8C, 0xF0],
        [0xC8, 0x9B, 0x7B],
        [0xF2, 0x8B, 0xC4],
        [0x4D, 0xD0, 0xC4],
        [0xCA, 0xCA, 0x5A],
        [0xB0, 0xB4, 0xBA],
    ];
    let [r, g, b] = if dark { DARK } else { LIGHT }[c % 10];
    Color32::from_rgb(r, g, b)
}

/// The row choosing how the dimers are grouped (k-means: the number of clusters, or chosen
/// automatically; whether only each cluster's lowest is listed): the clusters, when there are
/// at least two dimers to group.
fn cluster_row(ui: &mut egui::Ui, win: &mut DimerPanel, run: &Run) -> Option<Clusters> {
    let n = run.dimers.len();
    if n < 2 {
        return None;
    }
    // Not while the search runs: every new minimum would mean clustering them all again.
    if run.is_running() {
        ui.label(muted(ui, t!("dimer.cluster.waiting")));
        return None;
    }
    let clusters = win.clusters_of(run).cloned();
    ui.horizontal_wrapped(|ui| {
        ui.label(t!("dimer.cluster.label"))
            .on_hover_text(t!("dimer.cluster.tip"));
        let auto = t!("dimer.cluster.auto");
        let current = win
            .clusters
            .map_or_else(|| auto.to_owned(), |k| k.to_string());
        egui::ComboBox::from_id_salt("dimer_clusters")
            .selected_text(current)
            .width(64.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut win.clusters, None, auto);
                for k in 1..=n.min(20) {
                    ui.selectable_value(&mut win.clusters, Some(k), k.to_string());
                }
            });
        ui.checkbox(&mut win.best_of_each, t!("dimer.cluster.best_of_each"))
            .on_hover_text(t!("dimer.cluster.best_of_each_tip"));
        if let Some(c) = &clusters {
            let shown = c.count.min(compare::MAX_PANES);
            if ui
                .add_enabled(
                    c.count >= 2 && !run.is_running(),
                    egui::Button::new(t!("dimer.cluster.compare", count = shown)),
                )
                .on_hover_text(t!("dimer.cluster.compare_tip", max = compare::MAX_PANES))
                .clicked()
            {
                win.compare = Some(CompareRequest::Show(representatives(run, c)));
            }
        }
    });
    if let Some(c) = &clusters {
        let summary = match c.silhouette {
            Some(s) => t!(
                "dimer.cluster.summary_silhouette",
                count = c.count,
                silhouette = format!("{s:.2}")
            ),
            None => t!("dimer.cluster.summary", count = c.count),
        };
        ui.label(muted(ui, summary))
            .on_hover_text(t!("dimer.cluster.silhouette_tip"));
    }
    clusters
}

/// Put dimer `rank` into the model, as one undo step: its coordinates when the model is the
/// dimer's structure already, the two copies of the molecule otherwise (the model then no
/// longer follows the drawing).
pub(crate) fn apply(doc: &mut Document, rank: usize) -> String {
    let Some(run) = &doc.dimers else {
        return String::new();
    };
    let Some(found) = run.dimers.get(rank) else {
        return String::new();
    };
    if !doc.three_d.model().is_some_and(|m| run.fits(m)) {
        return t!("dimer.apply.model_changed").into();
    }
    let binding = run.binding(found);
    let next = (doc.three_d.model().map(|m| m.atoms.len()) != Some(found.coords.len()))
        .then(|| run.model_of(found));
    let Some((model, edit3d)) = doc.three_d.model_and_edit() else {
        return t!("dimer.apply.no_model").into();
    };
    match next {
        None => edit3d.apply(model, found.coords.clone(), t!("dimer.apply.undo_label")),
        Some(next) => {
            let n = model.atoms.len();
            let map: Vec<Option<usize>> = (0..n).map(Some).collect();
            edit3d.restructure_apart(model, next, &map, t!("dimer.apply.undo_label"));
            // The copy B gets A's restraints but for the fixed atoms, and A's dihedral terms,
            // as the search held them (part of the same undoable step).
            let shifted: Vec<Option<usize>> = (0..n).map(|i| Some(i + n)).collect();
            let copies: Vec<_> = edit3d
                .constraints
                .iter()
                .filter(|c| !matches!(c, crate::three_d::Constraint::Fix(_)))
                .filter_map(|c| c.remapped(&shifted))
                .collect();
            edit3d.constraints.extend(copies);
            let terms: Vec<_> = edit3d
                .torsion_terms
                .iter()
                .filter_map(|t| t.remapped(&shifted))
                .collect();
            edit3d.torsion_terms.extend(terms);
        }
    }
    t!(
        "dimer.apply.done",
        rank = rank + 1,
        energy = format!("{binding:.2}"),
        unit = ENERGY_UNIT
    )
}

fn save_sdf(run: &Run) -> (String, bool) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("SD File", &["sdf"])
        .set_file_name("dimers.sdf")
        .save_file()
    else {
        return (t!("dimer.export.cancelled").into(), false);
    };
    match crate::io::write_atomically(&path, run.to_sdf().as_bytes()) {
        Ok(()) => (t!("dimer.export.done", path = path.display()), false),
        Err(e) => (t!("dimer.export.failed", error = e), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three_d::Job;
    use chembuider_rs::Config;

    fn draw(ctx: &egui::Context, doc: &mut Document, win: &mut DimerPanel) {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            panel(ui, win, Some(doc));
        });
        output.textures_delta.clear();
    }

    /// A homodimer put into a model of one molecule keeps the restraints and dihedral terms the
    /// search held: A's as they were, B's copies of them (not of a fixed atom); undoing the step
    /// brings back the one molecule's alone.
    #[test]
    fn a_homodimer_keeps_the_restraints_and_terms_on_both_copies() {
        use crate::three_d::Constraint;
        use crate::three_d::edit::PeriodicTorsion;
        let mut doc = Document::new(&Config::default(), 1);
        let model = crate::dimer::tests::molecule("acetic_acid", ForceField::Uff);
        let n = model.atoms.len();
        doc.three_d = Job::with_model(model, &doc.editor.molecule.clone());
        let term = PeriodicTorsion {
            atoms: [0, 1, 2, 3],
            barrier: 1.0,
            periodicity: 3,
            phase: 0.0,
        };
        let before = {
            let (_, edit) = doc.three_d.model_and_edit().unwrap();
            edit.constraints = vec![Constraint::Distance([0, 1], 1.5), Constraint::Fix(2)];
            edit.torsion_terms = vec![term];
            (edit.constraints.clone(), edit.torsion_terms.clone())
        };
        let mut win = DimerPanel::default();
        win.settings.trials = 2;
        win.settings.hops = 1;
        start(&mut win, &mut doc);
        doc.dimers.as_mut().unwrap().wait();
        assert!(!apply(&mut doc, 0).is_empty());

        let (model, edit) = doc.three_d.model_and_edit().unwrap();
        assert_eq!(model.atoms.len(), 2 * n);
        assert_eq!(
            edit.constraints,
            vec![
                Constraint::Distance([0, 1], 1.5),
                Constraint::Fix(2),
                Constraint::Distance([n, n + 1], 1.5),
            ]
        );
        let shifted = PeriodicTorsion {
            atoms: [n, n + 1, n + 2, n + 3],
            ..term
        };
        assert_eq!(edit.torsion_terms, vec![term, shifted]);
        edit.undo(model);
        assert_eq!(
            (edit.constraints.clone(), edit.torsion_terms.clone()),
            before
        );
    }

    /// While the search runs the dimers are not clustered (every new minimum would mean doing
    /// it all again); once it has ended they are.
    #[test]
    fn the_dimers_are_clustered_once_the_search_has_ended() {
        let mut doc = Document::new(&Config::default(), 1);
        let model = crate::dimer::tests::molecule("acetic_acid", ForceField::Uff);
        doc.three_d = Job::with_model(model, &doc.editor.molecule.clone());
        let mut win = DimerPanel::default();
        win.settings.trials = 6;
        win.settings.hops = 3;
        start(&mut win, &mut doc);
        let ctx = egui::Context::default();
        // Drawn while it runs (once there are minima to list), nothing is clustered.
        while doc.dimers.as_ref().is_some_and(Run::is_running) {
            draw(&ctx, &mut doc, &mut win);
            let run = doc.dimers.as_ref().unwrap();
            if run.is_running() && run.dimers.len() >= 2 {
                assert!(win.cached.is_none(), "clustered while running");
            }
            std::thread::sleep(Duration::from_millis(5));
            doc.dimers.as_mut().unwrap().poll();
        }
        draw(&ctx, &mut doc, &mut win);
        if doc.dimers.as_ref().unwrap().dimers.len() >= 2 {
            assert!(win.cached.is_some(), "clustered once ended");
        }
    }

    /// The panel draws before, during and after a search of one molecule; clicking a dimer
    /// makes the model the two copies as one undoable step, after which the model no longer
    /// follows the drawing, and undoing it brings the molecule back.
    #[test]
    fn a_homodimer_is_put_into_the_model() {
        let mut doc = Document::new(&Config::default(), 1);
        let model = crate::dimer::tests::molecule("acetic_acid", ForceField::Uff);
        doc.three_d = Job::with_model(model.clone(), &doc.editor.molecule.clone());
        let mut win = DimerPanel::default();
        let ctx = egui::Context::default();
        draw(&ctx, &mut doc, &mut win);
        win.settings.trials = 4;
        win.settings.hops = 3;
        start(&mut win, &mut doc);
        assert!(doc.dimers.as_ref().is_some_and(Run::is_running));
        draw(&ctx, &mut doc, &mut win);
        doc.dimers.as_mut().unwrap().wait();
        draw(&ctx, &mut doc, &mut win);

        let wanted = doc.dimers.as_ref().unwrap().dimers[0].coords.clone();
        assert!(!apply(&mut doc, 0).is_empty());
        let now = doc.three_d.model().unwrap();
        assert_eq!(now.atoms.len(), 2 * model.atoms.len());
        let coords: Vec<_> = now.atoms.iter().map(|a| a.pos).collect();
        assert_eq!(coords, wanted);
        assert!(doc.dimers.as_ref().unwrap().fits(now));
        // Applying another dimer to the dimer model moves its atoms only.
        let last = doc.dimers.as_ref().unwrap().dimers.len() - 1;
        apply(&mut doc, last);
        assert_eq!(
            doc.three_d.model().unwrap().atoms.len(),
            2 * model.atoms.len()
        );
        draw(&ctx, &mut doc, &mut win);

        let (model_now, edit) = doc.three_d.model_and_edit().unwrap();
        assert!(edit.can_undo());
        edit.undo(model_now);
        edit.undo(model_now);
        assert_eq!(doc.three_d.model().unwrap().atoms.len(), model.atoms.len());
    }

    /// The dimers found are grouped into clusters that cover them all, numbered from the
    /// lowest; the list draws with them, a number chosen, and only each cluster's lowest.
    #[test]
    fn the_dimers_are_grouped_into_clusters() {
        let mut doc = Document::new(&Config::default(), 1);
        let model = crate::dimer::tests::molecule("acetic_acid", ForceField::Uff);
        doc.three_d = Job::with_model(model, &doc.editor.molecule.clone());
        let mut win = DimerPanel::default();
        win.settings.trials = 6;
        win.settings.hops = 3;
        start(&mut win, &mut doc);
        doc.dimers.as_mut().unwrap().wait();
        let ctx = egui::Context::default();
        draw(&ctx, &mut doc, &mut win);
        let run = doc.dimers.as_ref().unwrap();
        let n = run.dimers.len();
        assert!(n >= 2, "{n} dimers");
        let auto = win.clusters_of(run).cloned().unwrap();
        assert_eq!(auto.of.len(), n);
        assert_eq!(auto.of[0], 0);
        assert!((1..=n).contains(&auto.count));
        assert!((0..auto.count).all(|c| auto.members(c).next().is_some()));

        win.clusters = Some(2);
        win.best_of_each = true;
        draw(&ctx, &mut doc, &mut win);
        let run = doc.dimers.as_ref().unwrap();
        let two = win.clusters_of(run).cloned().unwrap();
        assert_eq!(two.count, 2);
        assert_eq!(
            run.clusters(Some(2)),
            Some(two.clone()),
            "the same each time"
        );

        // Comparing the clusters' lowest dimers: one pane each, labelled with its cluster.
        let items = representatives(run, &two);
        let ranks: Vec<_> = items
            .iter()
            .map(|i| match i.source {
                compare::Source::Dimer { rank, .. } => rank,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(ranks, [0, two.members(1).next().unwrap()]);
    }

    /// Ten clusters get ten colours on either theme, readable against its panel and the
    /// list's stripes (WCAG contrast 4.5 or more).
    #[test]
    fn clusters_get_distinct_readable_colours() {
        fn luminance(c: Color32) -> f64 {
            let lin = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.040_45 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
        }
        let contrast = |a: Color32, b: Color32| {
            let (x, y) = (luminance(a), luminance(b));
            (x.max(y) + 0.05) / (x.min(y) + 0.05)
        };
        for (dark, backs) in [
            (false, [theme::light::PANEL, theme::light::HOVER]),
            (true, [theme::DARK_SURFACE, theme::dark::HOVER]),
        ] {
            let colours: Vec<Color32> = (0..10).map(|c| cluster_color(c, dark)).collect();
            for (i, &c) in colours.iter().enumerate() {
                assert!(!colours[..i].contains(&c), "{c:?} twice");
                for back in backs {
                    let ratio = contrast(c, back);
                    assert!(ratio >= 4.5, "{c:?} on {back:?}: {ratio}");
                }
            }
            assert_eq!(cluster_color(10, dark), colours[0]);
        }
    }

    /// A model generated from the drawing, made the two copies, is left as it is when the
    /// drawing changes (showing the 3D view would otherwise regenerate the one molecule);
    /// undoing the dimer brings back a model that follows the drawing again.
    #[test]
    fn a_homodimer_does_not_follow_the_drawing() {
        let config = Config::default();
        let mut doc = Document::new(&config, 1);
        let c1 = doc.editor.molecule.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let c2 = doc.editor.molecule.add_atom("C".to_owned(), [1.3, 0.0], 0);
        let o = doc.editor.molecule.add_atom("O".to_owned(), [2.0, 1.1], 0);
        doc.editor
            .molecule
            .add_bond(c1, c2, chembuider_rs::BondOrder::Single);
        doc.editor
            .molecule
            .add_bond(c2, o, chembuider_rs::BondOrder::Single);
        doc.three_d.generate(&doc.editor.molecule, &config);
        let message = loop {
            if let Some(message) = doc.three_d.poll() {
                break message;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        let atoms = doc
            .three_d
            .model()
            .unwrap_or_else(|| panic!("{message}"))
            .atoms
            .len();
        let mut win = DimerPanel::default();
        win.settings.trials = 2;
        win.settings.hops = 1;
        start(&mut win, &mut doc);
        doc.dimers.as_mut().unwrap().wait();
        apply(&mut doc, 0);
        assert_eq!(doc.three_d.model().unwrap().atoms.len(), 2 * atoms);

        let n = doc.editor.molecule.add_atom("N".to_owned(), [3.3, 1.1], 0);
        doc.editor
            .molecule
            .add_bond(o, n, chembuider_rs::BondOrder::Single);
        assert!(doc.three_d.drawing_atoms().is_none());
        assert!(
            !doc.three_d
                .regenerate_if_stale(&doc.editor.molecule, &config)
        );
        assert_eq!(doc.three_d.model().unwrap().atoms.len(), 2 * atoms);

        let (model, edit) = doc.three_d.model_and_edit().unwrap();
        edit.undo(model);
        assert_eq!(doc.three_d.model().unwrap().atoms.len(), atoms);
        assert!(doc.three_d.drawing_atoms().is_some(), "follows again");
        assert!(doc.three_d.is_stale(&doc.editor.molecule));
    }

    /// Two molecules in the model: a dimer moves its atoms, nothing more.
    #[test]
    fn a_pair_moves_the_models_atoms() {
        let mut doc = Document::new(&Config::default(), 1);
        let model = crate::dimer::tests::molecule("ammonium_acetate", ForceField::Uff);
        doc.three_d = Job::with_model(model.clone(), &doc.editor.molecule.clone());
        let mut win = DimerPanel::default();
        win.settings.trials = 3;
        win.settings.hops = 2;
        win.settings.force_field = ForceField::Uff;
        win.force_field_chosen = true;
        // The ammonium (atom 0) selected moves; acetate's fixed atom stays.
        doc.three_d.edit.selected.insert(0);
        doc.three_d.edit.constrain(&[1], 0.0);
        let ctx = egui::Context::default();
        draw(&ctx, &mut doc, &mut win);
        start(&mut win, &mut doc);
        let run = doc.dimers.as_mut().unwrap();
        run.wait();
        assert!(run.settings.move_first && run.has_restraints());
        assert!(run.parts().b.contains(&0));
        draw(&ctx, &mut doc, &mut win);
        let wanted = doc.dimers.as_ref().unwrap().dimers[0].coords.clone();
        assert_eq!(wanted[1], model.atoms[1].pos);
        // Chosen in the panel, the other way round, it is refused: acetate has the fixed atom.
        win.moving = Some(false);
        start(&mut win, &mut doc);
        assert!(win.message.as_ref().is_some_and(|(_, problem)| *problem));
        apply(&mut doc, 0);
        let coords: Vec<_> = doc
            .three_d
            .model()
            .unwrap()
            .atoms
            .iter()
            .map(|a| a.pos)
            .collect();
        assert_eq!(coords, wanted);
    }
}
