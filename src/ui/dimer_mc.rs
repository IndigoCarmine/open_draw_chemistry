//! The ２量体探索 window's MC シミュレーション section: run a replica-exchange Monte Carlo
//! simulation of the 3D model's dimer ([`crate::dimer::mc`]) and show, at a temperature of its
//! ladder, how the energy and B's pose are spread (histograms, a 2D map of two pose quantities)
//! and how much of the time the dimer spends in each minimum the search found; export the
//! samples as CSV.

use egui::{Color32, RichText};
use egui_plot::{Bar, BarChart, Heatmap, Line, Plot, PlotPoint, PlotPoints};

use crate::dimer::Settings;
use crate::dimer::mc::{Histogram, McRun, McSettings, Quantity, mean_sd};
use crate::document::Document;
use crate::scan::run::format_duration;
use crate::theme;
use crate::three_d::ENERGY_UNIT;
use crate::ui::scan::viridis;

/// Bins of a histogram, and of each side of the 2D map.
const BINS: usize = 40;
const MAP_BINS: usize = 30;

/// The section's state (not saved).
#[derive(Debug)]
pub struct McPanel {
    pub settings: McSettings,
    /// Whether the cage is chosen (else automatic).
    cage_chosen: bool,
    /// The temperature shown: its index in the run's ladder.
    pub temperature: usize,
    energy: Quantity,
    overlay: bool,
    pose: Quantity,
    /// The second quantity of the 2D map, when shown.
    map: Option<Quantity>,
    pub message: Option<(String, bool)>,
}

impl Default for McPanel {
    fn default() -> Self {
        Self {
            settings: McSettings::default(),
            cage_chosen: false,
            temperature: 0,
            energy: Quantity::Interaction,
            overlay: false,
            pose: Quantity::Centres,
            map: None,
            message: None,
        }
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

fn percent(v: f64) -> String {
    if v.is_finite() {
        format!("{:.0}%", v * 100.0)
    } else {
        "–".to_owned()
    }
}

/// The section, collapsed at first. `search` is the search settings the window holds (force
/// field, solvent, which molecule moves) for a simulation without a finished search.
pub fn section(ui: &mut egui::Ui, panel: &mut McPanel, search: Settings, doc: &mut Document) {
    egui::CollapsingHeader::new(RichText::new(t!("dimer.mc.title")).strong())
        .id_salt("dimer_mc")
        .default_open(false)
        .show(ui, |ui| {
            setup(ui, panel, search, doc);
            if let Some((text, problem)) = &panel.message {
                let text = RichText::new(text);
                ui.label(if *problem {
                    text.color(warn_color(ui))
                } else {
                    text
                });
            }
            results(ui, panel, doc);
        });
}

fn setup(ui: &mut egui::Ui, panel: &mut McPanel, search: Settings, doc: &mut Document) {
    let running = doc.dimer_mc.as_ref().is_some_and(McRun::is_running);
    ui.label(muted(ui, t!("dimer.mc.intro")));
    let finished_search = doc
        .dimers
        .as_ref()
        .filter(|r| !r.is_running() && doc.three_d.model().is_some_and(|m| r.fits(m)));
    let minima = finished_search.map_or(0, |r| r.dimers.len());
    ui.add_enabled_ui(!running, |ui| {
        egui::Grid::new("dimer_mc_settings")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                let s = &mut panel.settings;
                ui.label(t!("dimer.mc.temperatures"));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut s.t_min)
                            .range(1.0..=5000.0)
                            .speed(1.0)
                            .max_decimals(2)
                            .suffix(" K"),
                    );
                    ui.label("–");
                    ui.add(
                        egui::DragValue::new(&mut s.t_max)
                            .range(1.0..=5000.0)
                            .speed(1.0)
                            .max_decimals(2)
                            .suffix(" K"),
                    );
                })
                .response
                .on_hover_text(t!("dimer.mc.temperatures_tip"));
                ui.end_row();

                ui.label(t!("dimer.mc.replicas"));
                ui.add(egui::DragValue::new(&mut s.replicas).range(1..=32))
                    .on_hover_text(t!("dimer.mc.replicas_tip"));
                ui.end_row();

                ui.label(t!("dimer.mc.steps"));
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut s.steps).range(100..=100_000_000));
                    ui.label(t!("dimer.mc.equilibration"));
                    ui.add(egui::DragValue::new(&mut s.equilibration).range(0..=100_000_000));
                })
                .response
                .on_hover_text(t!("dimer.mc.steps_tip"));
                ui.end_row();

                ui.label(t!("dimer.mc.every"));
                ui.horizontal(|ui| {
                    ui.label(muted(ui, t!("dimer.mc.swap_every")));
                    ui.add(egui::DragValue::new(&mut s.swap_every).range(1..=1_000_000));
                    ui.label(muted(ui, t!("dimer.mc.sample_every")));
                    ui.add(egui::DragValue::new(&mut s.sample_every).range(1..=1_000_000));
                    ui.label(muted(ui, t!("dimer.mc.quench_every")));
                    ui.add(egui::DragValue::new(&mut s.quench_every).range(0..=1_000_000));
                })
                .response
                .on_hover_text(t!("dimer.mc.every_tip"));
                ui.end_row();

                ui.label(t!("dimer.mc.cage"));
                ui.horizontal(|ui| {
                    let mut auto = !panel.cage_chosen;
                    if ui.checkbox(&mut auto, t!("dimer.mc.auto")).changed() {
                        panel.cage_chosen = !auto;
                    }
                    if panel.cage_chosen {
                        let value = s.cage.get_or_insert(12.0);
                        ui.add(
                            egui::DragValue::new(value)
                                .range(2.0..=100.0)
                                .speed(0.1)
                                .max_decimals(1)
                                .suffix(" Å"),
                        );
                    } else {
                        s.cage = None;
                    }
                })
                .response
                .on_hover_text(t!("dimer.mc.cage_tip"));
                ui.end_row();

                ui.label(t!("dimer.mc.start_from"));
                let label = |k: Option<usize>| match k {
                    None => t!("dimer.mc.start_model").to_owned(),
                    Some(k) => t!("dimer.mc.start_dimer", rank = k + 1),
                };
                if s.start.is_some_and(|k| k >= minima) {
                    s.start = None;
                }
                egui::ComboBox::from_id_salt("dimer_mc_start")
                    .selected_text(label(s.start))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut s.start, None, label(None));
                        for k in 0..minima {
                            ui.selectable_value(&mut s.start, Some(k), label(Some(k)));
                        }
                    })
                    .response
                    .on_hover_text(t!("dimer.mc.start_tip"));
                ui.end_row();

                ui.label(t!("dimer.window.seed"));
                ui.add(egui::DragValue::new(&mut s.seed).range(0..=u32::MAX as u64));
                ui.end_row();
            });
    });
    ui.label(muted(
        ui,
        if minima > 0 {
            t!("dimer.mc.with_search", count = minima)
        } else {
            t!("dimer.mc.without_search").to_owned()
        },
    ));

    ui.horizontal(|ui| {
        if running {
            if ui.button(t!("common.cancel")).clicked()
                && let Some(run) = &mut doc.dimer_mc
            {
                run.cancel();
            }
        } else {
            let kind = doc.three_d.model().map(crate::dimer::kind_of);
            let ready = matches!(kind, Some(Ok(_)))
                && !doc.three_d.is_running()
                && !doc
                    .dimers
                    .as_ref()
                    .is_some_and(crate::dimer::Run::is_running);
            if ui
                .add_enabled(ready, egui::Button::new(t!("dimer.mc.start")))
                .on_disabled_hover_text(t!("dimer.mc.start_disabled_tip"))
                .clicked()
            {
                start(panel, search, doc);
            }
        }
    });
}

fn start(panel: &mut McPanel, search: Settings, doc: &mut Document) {
    let Some((model, edit)) = doc.three_d.model_and_edit() else {
        return;
    };
    let model: &crate::three_d::Model3d = model;
    let terms = edit.active_torsion_terms(model.atoms.len());
    let constraints = edit.active_constraints(model.atoms.len());
    let finished = doc.dimers.as_ref().filter(|r| !r.is_running());
    match McRun::start(
        model,
        &search,
        panel.settings.clone(),
        &terms,
        &constraints,
        finished,
    ) {
        Ok(run) => {
            panel.temperature = 0;
            panel.message = None;
            doc.dimer_mc = Some(run);
        }
        Err(e) => panel.message = Some((e, true)),
    }
}

fn results(ui: &mut egui::Ui, panel: &mut McPanel, doc: &mut Document) {
    let Some(run) = &doc.dimer_mc else {
        ui.label(muted(ui, t!("dimer.mc.not_run")));
        return;
    };
    let progress = run.progress();
    if run.is_running() {
        ui.horizontal_wrapped(|ui| {
            ui.spinner();
            let mut text = t!(
                "dimer.mc.progress",
                percent = progress.done * 100 / progress.total.max(1),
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
        ui.label(RichText::new(t!("dimer.mc.failed", error = e)).color(warn_color(ui)));
        return;
    } else {
        let elapsed = format_duration(progress.elapsed);
        ui.label(if run.was_cancelled() {
            t!("dimer.mc.cancelled", elapsed = elapsed)
        } else {
            t!("dimer.mc.done", elapsed = elapsed)
        });
    }
    let temperatures = run.temperatures().to_vec();
    if panel.temperature >= temperatures.len() {
        panel.temperature = 0;
    }
    let [a, b] = run.formulas();
    ui.label(muted(
        ui,
        t!(
            "dimer.mc.summary",
            a = a,
            b = b,
            cage = format!("{:.1}", run.cage())
        ),
    ));
    if run.has_restraints() {
        ui.label(muted(ui, t!("dimer.mc.restrained")));
    }
    if doc.three_d.model().is_some_and(|m| !run.fits(m)) {
        ui.label(RichText::new(t!("dimer.mc.model_changed")).color(warn_color(ui)));
    }

    // The temperature shown, and how the walkers moved there.
    ui.horizontal_wrapped(|ui| {
        ui.label(t!("dimer.mc.temperature"));
        let k = &mut panel.temperature;
        egui::ComboBox::from_id_salt("dimer_mc_temperature")
            .selected_text(format!("{:.1} K", temperatures[*k]))
            .show_ui(ui, |ui| {
                for (i, t) in temperatures.iter().enumerate() {
                    ui.selectable_value(k, i, format!("{t:.1} K"));
                }
            });
        let [rigid, bond] = run.acceptance(*k);
        let swap = if *k + 1 < temperatures.len() {
            run.swap_rate(*k)
        } else if *k > 0 {
            run.swap_rate(*k - 1)
        } else {
            f64::NAN
        };
        ui.label(muted(
            ui,
            t!(
                "dimer.mc.rates",
                rigid = percent(rigid),
                bond = percent(bond),
                swap = percent(swap),
                samples = run.samples(*k).len()
            ),
        ))
        .on_hover_text(t!("dimer.mc.rates_tip"));
    });
    let k = panel.temperature;
    if run.samples(k).is_empty() {
        return;
    }

    energy_plot(ui, panel, run, k);
    pose_plots(ui, panel, run, k);
    populations(ui, run, k, &temperatures);

    if !run.is_running() && ui.button(t!("dimer.mc.export_csv")).clicked() {
        panel.message = Some(save_csv(run));
    }
}

fn energy_plot(ui: &mut egui::Ui, panel: &mut McPanel, run: &McRun, k: usize) {
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(t!("dimer.mc.energy_distribution")).strong());
        egui::ComboBox::from_id_salt("dimer_mc_energy")
            .selected_text(panel.energy.label())
            .show_ui(ui, |ui| {
                for q in Quantity::ENERGIES {
                    ui.selectable_value(&mut panel.energy, q, q.label());
                }
            });
        ui.checkbox(&mut panel.overlay, t!("dimer.mc.overlay"));
    });
    let q = panel.energy;
    let values = |k: usize| run.samples(k).iter().map(move |s| q.of(s));
    let (mean, sd) = mean_sd(values(k));
    ui.label(muted(
        ui,
        t!(
            "dimer.mc.mean",
            mean = format!("{mean:.2}"),
            sd = format!("{sd:.2}"),
            unit = ENERGY_UNIT
        ),
    ));
    let temperatures = run.temperatures();
    let shown: Vec<usize> = if panel.overlay {
        (0..temperatures.len()).collect()
    } else {
        vec![k]
    };
    // One range for every curve, so they compare.
    let all = shown.iter().flat_map(|&i| values(i));
    let range = Histogram::of(all, 1, None);
    let range = Some((range.lo, range.lo + range.width));
    let n = temperatures.len();
    let mut plot = Plot::new(("dimer_mc_energy_plot", q))
        .height(200.0)
        .x_axis_label(format!("{} ({})", q.label(), q.unit()))
        .y_axis_label(t!("dimer.mc.share"))
        .allow_scroll(false);
    if panel.overlay {
        plot = plot.legend(egui_plot::Legend::default().position(egui_plot::Corner::RightTop));
    }
    plot.show(ui, |plot_ui| {
        if panel.overlay {
            for &i in &shown {
                let h = Histogram::of(values(i), BINS, range);
                let points: Vec<[f64; 2]> =
                    h.densities().into_iter().map(|(x, y)| [x, y]).collect();
                let color = viridis(if n > 1 {
                    i as f64 / (n - 1) as f64
                } else {
                    0.0
                });
                plot_ui.line(
                    Line::new(format!("{:.0} K", temperatures[i]), PlotPoints::new(points))
                        .color(color)
                        .width(if i == k { 2.5 } else { 1.2 }),
                );
            }
        } else {
            plot_ui.bar_chart(bars(&Histogram::of(values(k), BINS, range), "E"));
        }
    });
}

fn bars(h: &Histogram, name: &str) -> BarChart {
    let bars = h
        .densities()
        .into_iter()
        .map(|(x, y)| Bar::new(x, y).width(h.width))
        .collect();
    BarChart::new(name, bars).color(viridis(0.35))
}

fn pose_plots(ui: &mut egui::Ui, panel: &mut McPanel, run: &McRun, k: usize) {
    ui.separator();
    let defined: Vec<Quantity> = Quantity::POSE
        .into_iter()
        .filter(|&q| run.is_defined(q))
        .collect();
    if !defined.contains(&panel.pose) {
        panel.pose = Quantity::Centres;
    }
    if panel
        .map
        .is_some_and(|q| !defined.contains(&q) || q == panel.pose)
    {
        panel.map = None;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(t!("dimer.mc.pose_distribution")).strong());
        egui::ComboBox::from_id_salt("dimer_mc_pose")
            .selected_text(panel.pose.label())
            .show_ui(ui, |ui| {
                for &q in &defined {
                    ui.selectable_value(&mut panel.pose, q, q.label());
                }
            });
        ui.label(muted(ui, t!("dimer.mc.against")));
        let none = t!("dimer.mc.no_map");
        egui::ComboBox::from_id_salt("dimer_mc_map")
            .selected_text(panel.map.map_or(none, Quantity::label))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut panel.map, None, none);
                for &q in defined.iter().filter(|&&q| q != panel.pose) {
                    ui.selectable_value(&mut panel.map, Some(q), q.label());
                }
            })
            .response
            .on_hover_text(t!("dimer.mc.map_tip"));
    });
    if defined.len() < Quantity::POSE.len() {
        ui.label(muted(ui, t!("dimer.mc.undefined")));
    }
    let samples = run.samples(k);
    let x = panel.pose;
    let (mean, sd) = mean_sd(samples.iter().map(|s| x.of(s)));
    ui.label(muted(
        ui,
        t!(
            "dimer.mc.mean",
            mean = format!("{mean:.2}"),
            sd = format!("{sd:.2}"),
            unit = x.unit()
        ),
    ));
    match panel.map {
        None => {
            let h = Histogram::of(samples.iter().map(|s| x.of(s)), BINS, None);
            Plot::new(("dimer_mc_pose_plot", x))
                .height(200.0)
                .x_axis_label(format!("{} ({})", x.label(), x.unit()))
                .y_axis_label(t!("dimer.mc.share"))
                .allow_scroll(false)
                .show(ui, |plot_ui| plot_ui.bar_chart(bars(&h, "pose")));
        }
        Some(y) => {
            let (map, x_range, y_range) = histogram2d(samples.iter().map(|s| (x.of(s), y.of(s))));
            let (dx, dy) = (
                (x_range.1 - x_range.0) / MAP_BINS as f64,
                (y_range.1 - y_range.0) / MAP_BINS as f64,
            );
            let top = map.iter().copied().fold(0.0, f64::max).max(1e-12);
            let heatmap = Heatmap::new(map, MAP_BINS)
                .at(PlotPoint::new(x_range.0, y_range.0))
                .tile_size(dx as f32, dy as f32)
                .show_labels(false)
                .range(0.0, top)
                .custom_mapping(Box::new(move |v| {
                    if v <= 0.0 {
                        Color32::TRANSPARENT
                    } else {
                        viridis((v / top).clamp(0.0, 1.0))
                    }
                }));
            Plot::new(("dimer_mc_map", x, y))
                .height(280.0)
                .x_axis_label(format!("{} ({})", x.label(), x.unit()))
                .y_axis_label(format!("{} ({})", y.label(), y.unit()))
                .allow_scroll(false)
                .show(ui, |plot_ui| plot_ui.add(heatmap));
        }
    }
}

/// The share of `points` in each of [`MAP_BINS`]² cells over their ranges: row by row from
/// the lowest y, and the x and y ranges.
fn histogram2d(
    points: impl Iterator<Item = (f64, f64)> + Clone,
) -> (Vec<f64>, (f64, f64), (f64, f64)) {
    let range = |v: &mut dyn Iterator<Item = f64>| {
        let h = Histogram::of(v.collect::<Vec<_>>().into_iter(), 1, None);
        (h.lo, h.lo + h.width)
    };
    let xr = range(&mut points.clone().map(|p| p.0));
    let yr = range(&mut points.clone().map(|p| p.1));
    let mut cells = vec![0.0; MAP_BINS * MAP_BINS];
    let mut total = 0.0;
    let bin = |v: f64, (lo, hi): (f64, f64)| {
        (((v - lo) / (hi - lo) * MAP_BINS as f64) as usize).min(MAP_BINS - 1)
    };
    for (x, y) in points.filter(|(x, y)| x.is_finite() && y.is_finite()) {
        cells[bin(y, yr) * MAP_BINS + bin(x, xr)] += 1.0;
        total += 1.0;
    }
    if total > 0.0 {
        for c in &mut cells {
            *c /= total;
        }
    }
    (cells, xr, yr)
}

fn populations(ui: &mut egui::Ui, run: &McRun, k: usize, temperatures: &[f64]) {
    ui.separator();
    ui.label(
        RichText::new(t!(
            "dimer.mc.populations",
            temperature = format!("{:.1}", temperatures[k])
        ))
        .strong(),
    );
    let pops = run.populations(k);
    if run.minima() == 0 {
        ui.label(muted(ui, t!("dimer.mc.no_populations")));
        return;
    }
    if pops.is_empty() {
        ui.label(muted(ui, t!("dimer.mc.no_quench")));
        return;
    }
    let quenched = run
        .samples(k)
        .iter()
        .filter(|s| s.basin != crate::dimer::mc::Basin::Unknown)
        .count();
    ui.label(muted(ui, t!("dimer.mc.quenched", count = quenched)));
    egui::Grid::new("dimer_mc_populations")
        .num_columns(3)
        .striped(true)
        .spacing([14.0, 2.0])
        .show(ui, |ui| {
            let (other, minima) = pops.split_last().expect("minima and other");
            for (rank, &p) in minima.iter().enumerate() {
                if p <= 0.0 {
                    continue;
                }
                ui.label(t!("dimer.mc.minimum", rank = rank + 1));
                ui.label(percent(p));
                ui.add(egui::ProgressBar::new(p as f32).desired_width(140.0));
                ui.end_row();
            }
            if *other > 0.0 {
                ui.label(t!("dimer.mc.other"))
                    .on_hover_text(t!("dimer.mc.other_tip"));
                ui.label(percent(*other));
                ui.add(egui::ProgressBar::new(*other as f32).desired_width(140.0));
                ui.end_row();
            }
        });
}

/// The share of time in minimum `rank` at the panel's temperature, when the document's
/// simulation was matched against the search shown (as many minima): for the search's list.
pub fn population_of(doc: &Document, panel: &McPanel, rank: usize) -> Option<f64> {
    let run = doc.dimer_mc.as_ref()?;
    let search = doc.dimers.as_ref()?;
    if run.minima() == 0 || run.minima() != search.dimers.len() {
        return None;
    }
    run.populations(panel.temperature).get(rank).copied()
}

/// The temperature of [`population_of`], for the column's title.
pub fn population_temperature(doc: &Document, panel: &McPanel) -> Option<f64> {
    let run = doc.dimer_mc.as_ref()?;
    let search = doc.dimers.as_ref()?;
    (run.minima() > 0
        && run.minima() == search.dimers.len()
        && !run.populations(panel.temperature).is_empty())
    .then(|| run.temperatures().get(panel.temperature).copied())
    .flatten()
}

fn save_csv(run: &McRun) -> (String, bool) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("CSV", &["csv"])
        .set_file_name("dimer_mc.csv")
        .save_file()
    else {
        return (t!("dimer.export.cancelled").into(), false);
    };
    match crate::io::write_atomically(&path, run.to_csv().as_bytes()) {
        Ok(()) => (t!("dimer.export.done", path = path.display()), false),
        Err(e) => (t!("dimer.export.failed", error = e), true),
    }
}

/// [`start`], for the window's tests.
#[cfg(test)]
pub(crate) fn start_for_test(panel: &mut McPanel, search: Settings, doc: &mut Document) {
    start(panel, search, doc);
}

/// Show the 2D map of the centre distance against the height, for the window's tests.
#[cfg(test)]
pub(crate) fn show_map_for_test(panel: &mut McPanel) {
    panel.pose = Quantity::Centres;
    panel.map = Some(Quantity::Distance);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 2D histogram's shares sum to one and fall in the right cells.
    #[test]
    fn the_map_counts_every_point() {
        let points = vec![(0.0, 0.0), (1.0, 1.0), (1.0, 1.0), (0.5, 0.0)];
        let (cells, xr, yr) = histogram2d(points.into_iter());
        let total: f64 = cells.iter().sum();
        assert!((total - 1.0).abs() < 1e-12);
        assert!(xr.0 <= 0.0 && xr.1 >= 1.0 && yr.0 <= 0.0 && yr.1 >= 1.0);
        assert!((cells[0] - 0.25).abs() < 1e-12, "the lowest corner");
        assert!(
            (cells[MAP_BINS * MAP_BINS - 1] - 0.5).abs() < 1e-12,
            "the highest corner"
        );
    }
}
