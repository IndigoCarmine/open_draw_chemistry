//! The physical-properties section under the 解析 panel's SMILES row: GC-PC-SAFT estimates of
//! the critical point, the normal boiling point and the 25 °C saturation values
//! ([`crate::thermo`]), with a copy button and a note that they are estimates.
//!
//! As with the SMILES row, the values are computed only when the analysed structures change,
//! on a background thread (feos's solvers take a moment), and the state lives in egui's memory.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

use chembuider_rs::{Config, Molecule};

use crate::smiles;
use crate::thermo::{self, Failure, Properties};
use crate::widgets::button::Button;

#[derive(Default)]
struct State {
    /// The structures the result (or the running work) is for.
    source: Option<Molecule>,
    /// `None` while the work runs.
    result: Option<Result<Properties, String>>,
    /// Bumped on every new request, so a stale thread's answer is dropped.
    generation: u64,
    copied: bool,
}

type Shared = Arc<Mutex<State>>;

/// Draws the physical-properties section for the structures of `mol` the analysis panel shows.
pub fn show(ui: &mut egui::Ui, mol: &Molecule, selection: &HashSet<u32>, config: &Config) {
    let target = smiles::target(mol, selection);
    if target.atoms.is_empty() {
        return;
    }
    let id = egui::Id::unique("analysis_thermo_row");
    let shared: Shared = ui
        .ctx()
        .data_mut(|d| d.get_temp_mut_or_default::<Shared>(id).clone());
    let Ok(mut state) = shared.lock() else {
        return;
    };
    if state.source.as_ref() != Some(&target) {
        state.generation += 1;
        state.copied = false;
        state.source = Some(target.clone());
        state.result = None;
        let generation = state.generation;
        let shared = shared.clone();
        let config = config.clone();
        let ctx = ui.ctx().clone();
        let spawned = std::thread::Builder::new()
            .name("thermo".into())
            .spawn(move || {
                // A panic in the solvers must not leave the spinner turning for ever.
                let result = catch_unwind(AssertUnwindSafe(|| thermo::compute(&target, &config)))
                    .unwrap_or_else(|_| Err(t!("thermo.error.internal").to_owned()));
                if let Ok(mut state) = shared.lock()
                    && state.generation == generation
                {
                    state.result = Some(result);
                    ctx.request_repaint();
                }
            });
        if spawned.is_err() {
            state.result = Some(Err(t!("thermo.error.internal").to_owned()));
        }
    }

    let result = state.result.clone();
    let mut copy = false;
    ui.add_space(6.0);
    ui.label(egui::RichText::new(t!("thermo.row.heading")).strong());
    match &result {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(t!("thermo.row.computing"));
            });
        }
        Some(Err(reason)) => {
            ui.weak(t!("thermo.row.unsupported", reason = reason));
        }
        Some(Ok(properties)) => {
            egui::Grid::new("analysis_thermo")
                .num_columns(2)
                .show(ui, |ui| {
                    for (label, value) in rows(properties) {
                        ui.label(label);
                        ui.label(value);
                        ui.end_row();
                    }
                });
            ui.horizontal_wrapped(|ui| {
                copy = ui
                    .add(Button::new("📋").small())
                    .on_hover_text(t!("thermo.row.copy_tip"))
                    .clicked();
                ui.add(egui::Label::new(egui::RichText::new(t!("thermo.row.note")).weak()).wrap())
                    .on_hover_text(t!(
                        "thermo.row.groups",
                        groups = group_list(&properties.groups)
                    ));
            });
            if state.copied {
                ui.weak(t!("thermo.row.copied"));
            }
            if copy {
                ui.ctx().copy_text(copy_text(properties));
            }
        }
    }
    if copy {
        state.copied = true;
    }
}

/// The section's rows as (label, value).
fn rows(p: &Properties) -> Vec<(&'static str, String)> {
    let critical = p.critical.as_ref().map_err(|f| *f);
    let saturation = p.at_room_temperature.as_ref().map_err(|f| *f);
    vec![
        (
            t!("thermo.row.critical_temperature"),
            value(critical.map(|c| format_temperature(c.temperature))),
        ),
        (
            t!("thermo.row.critical_pressure"),
            value(critical.map(|c| format_pressure(c.pressure))),
        ),
        (
            t!("thermo.row.critical_density"),
            value(critical.map(|c| format_density(c.density))),
        ),
        (
            t!("thermo.row.boiling_point"),
            value(p.boiling_point.map(format_temperature)),
        ),
        (
            t!("thermo.row.vapor_pressure"),
            value(saturation.map(|s| format_pressure(s.vapor_pressure))),
        ),
        (
            t!("thermo.row.liquid_density"),
            value(saturation.map(|s| format_density(s.liquid_density))),
        ),
        (
            t!("thermo.row.enthalpy_of_vaporization"),
            value(saturation.map(|s| format_enthalpy(s.enthalpy_of_vaporization))),
        ),
    ]
}

/// A value, or a dash with why it is missing.
fn value(v: Result<String, Failure>) -> String {
    match v {
        Ok(v) => v,
        Err(Failure::Supercritical) => format!("— ({})", t!("thermo.row.supercritical")),
        Err(Failure::NotConverged) => format!("— ({})", t!("thermo.row.not_converged")),
    }
}

/// What the copy button puts on the clipboard: one "label: value" line per row, then the note.
fn copy_text(p: &Properties) -> String {
    let mut out: String = rows(p)
        .into_iter()
        .map(|(label, value)| format!("{label}: {value}\n"))
        .collect();
    out.push_str(t!("thermo.row.note"));
    out.push_str(" (");
    out.push_str(&group_list(&p.groups));
    out.push_str(")\n");
    out
}

/// "2 × CH3, 4 × CH2".
fn group_list(groups: &[(String, usize)]) -> String {
    groups
        .iter()
        .map(|(g, n)| format!("{n} × {g}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// In degrees Celsius, the kelvin beside it: "68.8 °C (341.9 K)".
fn format_temperature(kelvin: f64) -> String {
    format!("{:.1} °C ({kelvin:.1} K)", kelvin - 273.15)
}

/// In MPa, kPa or Pa, whichever reads best, with about three significant digits.
fn format_pressure(pascal: f64) -> String {
    if pascal >= 1e6 {
        format!("{:.2} MPa", pascal / 1e6)
    } else if pascal >= 1e3 {
        format!("{} kPa", three_digits(pascal / 1e3))
    } else if pascal >= 0.01 {
        format!("{} Pa", three_digits(pascal))
    } else {
        format!("{pascal:.2e} Pa")
    }
}

/// `x` (from 0.01 up) with about three significant digits.
fn three_digits(x: f64) -> String {
    if x >= 100.0 {
        format!("{x:.0}")
    } else if x >= 10.0 {
        format!("{x:.1}")
    } else if x >= 1.0 {
        format!("{x:.2}")
    } else {
        format!("{x:.3}")
    }
}

/// In g/cm³: "0.655 g/cm³".
fn format_density(kg_per_m3: f64) -> String {
    format!("{:.3} g/cm³", kg_per_m3 / 1000.0)
}

fn format_enthalpy(joule_per_mol: f64) -> String {
    format!("{:.1} kJ/mol", joule_per_mol / 1e3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_formatted_with_units() {
        assert_eq!(format_temperature(341.9), "68.8 °C (341.9 K)");
        assert_eq!(format_pressure(3.03e6), "3.03 MPa");
        assert_eq!(format_pressure(20_180.0), "20.2 kPa");
        assert_eq!(format_pressure(101_325.0), "101 kPa");
        assert_eq!(format_pressure(5.0), "5.00 Pa");
        assert_eq!(format_pressure(1.234e-4), "1.23e-4 Pa");
        assert_eq!(format_density(654.6), "0.655 g/cm³");
        assert_eq!(format_enthalpy(31_560.0), "31.6 kJ/mol");
        assert_eq!(
            group_list(&[("CH3".into(), 2), ("CH2".into(), 4)]),
            "2 × CH3, 4 × CH2"
        );
    }

    #[test]
    fn missing_values_say_why() {
        let p = Properties {
            groups: vec![("CH3".into(), 2), ("CH2".into(), 1)],
            critical: Err(Failure::NotConverged),
            boiling_point: Ok(231.0),
            at_room_temperature: Err(Failure::Supercritical),
        };
        let text = copy_text(&p);
        assert!(
            text.contains("Critical temperature: — (did not converge)"),
            "{text}"
        );
        assert!(
            text.contains("Normal boiling point: -42.1 °C (231.0 K)"),
            "{text}"
        );
        assert!(text.contains("— (supercritical)"), "{text}");
        assert!(text.ends_with("(2 × CH3, 1 × CH2)\n"), "{text}");
    }
}
