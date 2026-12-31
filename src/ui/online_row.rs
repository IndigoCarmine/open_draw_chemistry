//! The online section under the 解析 panel's SMILES row: the IUPAC name the NCI resolver gives for the
//! structures ([`crate::online`]).
//!
//! The structures drawn leave the computer, so the section first asks, once: until the user says
//! yes nothing is sent, and after no it is gone (構造 menu > オンラインで調べる turns it on or off).
//! After yes, a structure is looked up once it has been left alone for [`PAUSE`], and each
//! structure once: the answers are remembered until the app ends.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chembuider_rs::{Config, Molecule};

use crate::online;
use crate::smiles;
use crate::update::http::Transport;
use crate::widgets::button::Button;

/// How long a structure stays as it is before it is sent: not every step of a drawing is.
const PAUSE: Duration = Duration::from_millis(1500);

#[derive(Default)]
struct State {
    /// The structures shown, and since when.
    source: Option<(Molecule, Instant)>,
    /// A thread has been started for [`Self::source`].
    asked: bool,
    /// `None` until there is an answer.
    result: Option<Result<Answer, String>>,
    /// Bumped on every new structure, so a stale thread's answer is not shown.
    generation: u64,
    /// The answers so far, by SMILES.
    known: HashMap<String, Answer>,
}

/// The name of a structure, if NCI knows it.
type Answer = Option<String>;

type Shared = Arc<Mutex<State>>;

/// The network. Tests that play the whole window must never reach it.
fn transport() -> Arc<dyn Transport> {
    #[cfg(test)]
    return Arc::new(crate::update::http::testing::FakeTransport::default());
    #[cfg(not(test))]
    crate::update::http::system()
}

/// Draws the section for the structures of `mol` the analysis panel shows. `allowed` is whether
/// they may be sent: `None` until the user has said so here.
pub fn show(
    ui: &mut egui::Ui,
    mol: &Molecule,
    selection: &HashSet<u32>,
    config: &Config,
    allowed: &mut Option<bool>,
) {
    show_with(ui, mol, selection, config, allowed, transport);
}

fn show_with(
    ui: &mut egui::Ui,
    mol: &Molecule,
    selection: &HashSet<u32>,
    config: &Config,
    allowed: &mut Option<bool>,
    transport: impl Fn() -> Arc<dyn Transport>,
) {
    if *allowed == Some(false) {
        return;
    }
    let target = smiles::target(mol, selection);
    if target.atoms.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.label(egui::RichText::new(t!("online.row.heading")).strong());
    if allowed.is_none() {
        ui.add(egui::Label::new(t!("online.row.ask")).wrap());
        ui.horizontal_wrapped(|ui| {
            if ui.add(Button::new(t!("online.row.yes"))).clicked() {
                *allowed = Some(true);
            }
            if ui.add(Button::new(t!("online.row.no"))).clicked() {
                *allowed = Some(false);
            }
        });
        return;
    }

    let id = egui::Id::unique("analysis_online_row");
    let shared: Shared = ui
        .ctx()
        .data_mut(|d| d.get_temp_mut_or_default::<Shared>(id).clone());
    let Ok(mut state) = shared.lock() else {
        return;
    };
    if state.source.as_ref().is_none_or(|(s, _)| *s != target) {
        state.generation += 1;
        state.source = Some((target.clone(), Instant::now()));
        state.asked = false;
        state.result = None;
    }
    if !state.asked
        && let Some((_, since)) = &state.source
    {
        let left = PAUSE.saturating_sub(since.elapsed());
        if left.is_zero() {
            state.asked = true;
            let generation = state.generation;
            let (shared, config, ctx) = (shared.clone(), config.clone(), ui.ctx().clone());
            let transport = transport();
            std::thread::spawn(move || {
                let result = look_up(&shared, generation, transport.as_ref(), &target, &config);
                if let Ok(mut state) = shared.lock()
                    && state.generation == generation
                {
                    state.result = Some(result);
                    ctx.request_repaint();
                }
            });
        } else {
            ui.ctx().request_repaint_after(left);
        }
    }

    match &state.result {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(t!("online.row.waiting"));
            });
        }
        Some(Err(error)) => {
            ui.weak(t!("online.row.failed", error = error));
            if ui
                .add(Button::new(t!("online.row.retry")).small())
                .clicked()
            {
                state.source = None;
            }
        }
        Some(Ok(None)) => {
            ui.weak(t!("online.row.none"));
        }
        Some(Ok(Some(name))) => {
            answer(ui, name);
            ui.add(egui::Label::new(egui::RichText::new(t!("online.row.note")).weak()).wrap());
        }
    }
}

/// The answer for `target`, asked for only if it is not known and still the structure shown.
fn look_up(
    shared: &Shared,
    generation: u64,
    transport: &dyn Transport,
    target: &Molecule,
    config: &Config,
) -> Result<Answer, String> {
    let smiles = smiles::compute(target, config)?;
    if !online::fits(&smiles) {
        return Err(t!("online.row.too_large").to_owned());
    }
    match shared.lock() {
        Ok(state) => {
            if let Some(found) = state.known.get(&smiles) {
                return Ok(found.clone());
            }
            if state.generation != generation {
                return Ok(None);
            }
        }
        Err(e) => return Err(e.to_string()),
    }
    let found = online::look_up(transport, &smiles).map_err(|e| e.to_string())?;
    if let Ok(mut state) = shared.lock() {
        state.known.insert(smiles, found.clone());
    }
    Ok(found)
}

fn answer(ui: &mut egui::Ui, name: &str) {
    egui::Grid::new("analysis_online")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label(t!("online.row.name"));
            // In a layout of its own, or a button wrapped to a second line is not counted in the
            // height of the row.
            ui.vertical(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::Label::new(name).wrap());
                    let copy = ui
                        .add(Button::new("📋").small())
                        .on_hover_text(t!("online.row.copy_tip"));
                    if copy.clicked() {
                        ui.ctx().copy_text(name.to_owned());
                    }
                });
            });
            ui.end_row();
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::http::testing::{Canned, FakeTransport};

    struct Panel {
        ctx: egui::Context,
        mol: Molecule,
        allowed: Option<bool>,
        network: Arc<FakeTransport>,
    }

    impl Panel {
        /// Propane, and the service's answer for it.
        fn new(allowed: Option<bool>) -> Self {
            let mut mol = Molecule::default();
            let ids = [0.0, 1.3, 2.6].map(|x| mol.add_atom("C".into(), [x, 0.0], 0));
            for pair in ids.windows(2) {
                mol.add_bond(pair[0], pair[1], chembuider_rs::BondOrder::Single);
            }
            let network = FakeTransport::default().with(
                "https://cactus.nci.nih.gov/chemical/structure/CCC/iupac_name?resolver=smiles",
                Canned::Body(b"PROPANE".to_vec()),
            );
            Self {
                ctx: egui::Context::default(),
                mol,
                allowed,
                network: Arc::new(network),
            }
        }

        fn frame(&mut self) -> Vec<String> {
            fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                    egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
                    _ => {}
                }
            }
            let Self {
                ctx,
                mol,
                allowed,
                network,
            } = self;
            let selection = mol.atoms.iter().map(|a| a.id).collect();
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                show_with(ui, mol, &selection, &Config::default(), allowed, || {
                    network.clone()
                });
            });
            output.textures_delta.clear();
            let mut texts = Vec::new();
            output
                .shapes
                .iter()
                .for_each(|s| collect(&s.shape, &mut texts));
            texts
        }

        fn frames_until(&mut self, text: &str) -> Vec<String> {
            let end = Instant::now() + Duration::from_secs(30);
            loop {
                let texts = self.frame();
                if texts.iter().any(|t| t == text) {
                    return texts;
                }
                assert!(Instant::now() < end, "no {text:?} in {texts:?}");
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn requests(&self) -> usize {
            self.network.requests.lock().unwrap().len()
        }
    }

    #[test]
    fn nothing_is_sent_before_the_user_agrees_or_after_no() {
        for allowed in [None, Some(false)] {
            let mut panel = Panel::new(allowed);
            panel.frame();
            std::thread::sleep(PAUSE + Duration::from_millis(100));
            let texts = panel.frame();
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(panel.requests(), 0);
            assert_eq!(
                texts.contains(&t!("online.row.ask").to_owned()),
                allowed.is_none()
            );
            assert_eq!(texts.is_empty(), allowed == Some(false), "{texts:?}");
        }
    }

    #[test]
    fn a_structure_left_alone_is_looked_up_once() {
        let mut panel = Panel::new(Some(true));
        panel.frame();
        assert_eq!(panel.requests(), 0, "not at once");
        panel.frames_until("PROPANE");
        assert_eq!(panel.requests(), 1);

        // Moved: another drawing, the same structure. The answer is known.
        panel.mol.atoms.iter_mut().for_each(|a| a.pos[0] += 5.0);
        assert!(!panel.frame().contains(&"PROPANE".to_owned()));
        panel.frames_until("PROPANE");
        assert_eq!(panel.requests(), 1);
    }

    #[test]
    fn a_failure_is_said_and_can_be_tried_again() {
        let mut panel = Panel::new(Some(true));
        panel.network = Arc::new(FakeTransport::default());
        panel.frames_until(t!("online.row.retry"));
    }
}
