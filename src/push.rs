//! 外力最適化: pushing a 3D model out of shape on purpose — blown along a direction (Dryer),
//! spun about an axis (Spin) or dropped onto a wall (Floor) — while it relaxes under its force
//! field, live: the structure moves on screen as it goes and stays where it is when the user
//! stops the run. The forces are [`crate::three_d::push`]'s.
//!
//! Dryer and Spin are aimed by the camera — a Dryer blows along a direction on the screen,
//! Spin turns about the line of sight — and follow it as the view is turned ([`Run::steer`]).
//! Floor's plate is placed in the model's space instead, against the atoms from the side the
//! user brings it from ([`Run::set_plate`]), wherever the camera is. The whole run is one
//! undoable step.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::de::value::StrDeserializer;
use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::assembly::place::ScreenBasis;
use crate::serde_compat;
use crate::three_d::edit::LiveStep;
use crate::three_d::geom::{self, Vec3};
use crate::three_d::push::{self as forces, Params, Plate, Pull, PushKind};
use crate::three_d::{self, Constraint, ForceField, Model3d, PeriodicTorsion, Solvation};

/// How a push is set up in the panel: its kind, each kind's strength, and the Dryer's
/// direction on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub kind: PushKind,
    /// The strength of each kind, in [`PushKind::ALL`]'s order: saved so, as 0.15 and 0.16
    /// saved it, and read however many kinds were saved ([`read_strengths`]).
    #[serde(deserialize_with = "read_strengths")]
    pub strengths: [f64; 3],
    /// The Dryer's direction on the screen, in degrees anticlockwise from the right.
    pub angle: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            kind: PushKind::default(),
            strengths: PushKind::ALL.map(PushKind::default_strength),
            angle: 0.0,
        }
    }
}

impl Settings {
    fn index(kind: PushKind) -> usize {
        PushKind::ALL.iter().position(|&k| k == kind).unwrap_or(0)
    }

    /// The strength of the kind chosen, within its range.
    pub fn strength(&self) -> f64 {
        self.strengths[Self::index(self.kind)].clamp(forces::MIN_STRENGTH, self.kind.max_strength())
    }

    pub fn strength_mut(&mut self) -> &mut f64 {
        &mut self.strengths[Self::index(self.kind)]
    }

    /// The Dryer's direction on the screen: (right, up).
    pub fn screen_direction(&self) -> [f64; 2] {
        let radians = self.angle.to_radians();
        [radians.cos(), radians.sin()]
    }
}

/// The strengths as saved: one for each kind in [`PushKind::ALL`]'s order (as this version
/// writes them), however many a later version wrote, or by kind (`{Dryer: 5.0, ..}`), which a
/// later version may write instead. A kind this version does not know is left out, a kind
/// missing takes its default strength: a kind a later version adds does not fail every
/// setting. Neither a list nor a map fails as it did.
///
/// So a later version keeps the kinds that are here in this order, adding a kind after them,
/// or saves the strengths by kind.
fn read_strengths<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[f64; 3], D::Error> {
    // RON writes an array as a tuple, `(5.0, 2.0, 5.0)`, and a `Vec` as a list, `[..]`: only
    // `deserialize_any` reads both (and a map).
    deserializer.deserialize_any(Strengths)
}

struct Strengths;

impl<'de> Visitor<'de> for Strengths {
    type Value = [f64; 3];

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("the strength of each kind of push")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut strengths = Settings::default().strengths;
        for strength in &mut strengths {
            match seq.next_element()? {
                Some(saved) => *strength = saved,
                None => return Ok(strengths),
            }
        }
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(strengths)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut strengths = Settings::default().strengths;
        while let Some(SavedKind(kind)) = map.next_key()? {
            match kind {
                Some(kind) => strengths[Settings::index(kind)] = map.next_value()?,
                None => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(strengths)
    }
}

/// A kind of push as a key of the strengths: `None` for one this version does not know, which
/// [`PushKind`]'s own reading would take for the default kind.
struct SavedKind(Option<PushKind>);

impl<'de> Deserialize<'de> for SavedKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = serde_compat::unit_name(deserializer)?;
        // The derived reading (`#[serde(remote = "Self")]`), which fails on a name it does not
        // know.
        let kind = PushKind::deserialize(StrDeserializer::<serde::de::value::Error>::new(&name));
        Ok(SavedKind(kind.ok()))
    }
}

enum Message {
    Frame(Vec<Vec3>),
    Done(Result<Vec<Vec3>, String>),
}

/// What a run has done since it was last asked.
#[derive(Debug, Default, PartialEq)]
pub struct Polled {
    /// Where the structure has got, if it has moved.
    pub coords: Option<Vec<Vec3>>,
    /// The run ended: `Ok` when it was stopped, with the structure where it stopped (also in
    /// `coords`), or why it failed.
    pub ended: Option<Result<(), String>>,
}

/// A push of one document's 3D model, running or stopping.
pub struct Run {
    pub kind: PushKind,
    /// The atoms pushed.
    pub pushed: Vec<usize>,
    /// Spin's centre: where it was when the run began.
    centre: Vec3,
    /// Floor's plate.
    plate: Plate,
    params: Arc<Mutex<Params>>,
    cancel: Arc<AtomicBool>,
    receiver: Option<Receiver<Message>>,
    /// The elements of the model pushed, to tell whether the model is still that structure.
    elements: Vec<String>,
    /// The run's place in the model's history.
    pub step: LiveStep,
}

impl Run {
    /// Start pushing `model` as `settings` says, aimed through the camera `basis`: the atoms
    /// `selected`, or every atom when none are (refused for a Dryer, which would do nothing
    /// then). Spin turns about the last atom `picked`, or the centre of those pushed; Floor
    /// drops them onto `plate`, or without one onto a plate below them on the screen. The
    /// structure relaxes under `force_field` in `solvation` with the dihedral interactions
    /// `terms`, holding `constraints`.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        model: &Model3d,
        force_field: ForceField,
        solvation: Solvation,
        constraints: Vec<Constraint>,
        terms: Vec<PeriodicTorsion>,
        selected: &[usize],
        picked: &[usize],
        settings: &Settings,
        basis: &ScreenBasis,
        plate: Option<Plate>,
    ) -> Result<Run, String> {
        let kind = settings.kind;
        let n = model.atoms.len();
        let mut pushed: Vec<usize> = selected.iter().copied().filter(|&i| i < n).collect();
        if pushed.is_empty() {
            if !kind.works_on_everything() {
                return Err(t!("three_d.push.select_first").to_owned());
            }
            pushed = (0..n).collect();
        }
        let mol = three_d::read_molfile(&model.molfile).map_err(|e| e.to_string())?;
        if mol.num_atoms() != n {
            return Err(three_d::Error::Unreadable.to_string());
        }
        let coords: Vec<Vec3> = model.atoms.iter().map(|a| a.pos).collect();
        let (middle, _) = forces::spread(&coords, &pushed);
        let centre = match kind {
            PushKind::Spin => picked
                .last()
                .and_then(|&i| coords.get(i).copied())
                .unwrap_or(middle),
            PushKind::Dryer | PushKind::Floor => middle,
        };
        let plate =
            plate.unwrap_or_else(|| Plate::touching(&coords, &pushed, geom::scale(basis.up, -1.0)));
        let mut run = Run {
            kind,
            pushed,
            centre,
            plate,
            params: Arc::new(Mutex::new(Params {
                pull: Pull::Dryer {
                    dir: [1.0, 0.0, 0.0],
                },
                strength: 0.0,
            })),
            cancel: Arc::new(AtomicBool::new(false)),
            receiver: None,
            elements: model.atoms.iter().map(|a| a.element.clone()).collect(),
            step: LiveStep::default(),
        };
        run.steer(basis, settings);
        let (sender, receiver) = mpsc::channel();
        let (params, cancel) = (run.params.clone(), run.cancel.clone());
        let pushed = run.pushed.clone();
        let follow = kind != PushKind::Floor;
        std::thread::Builder::new()
            .name("push".into())
            .spawn(move || {
                let mut frame = |coords: &[Vec3]| {
                    let _ = sender.send(Message::Frame(coords.to_vec()));
                };
                let done = three_d::push_live(
                    &mol,
                    force_field,
                    solvation,
                    &constraints,
                    &terms,
                    &pushed,
                    follow,
                    &params,
                    &cancel,
                    &mut frame,
                )
                .map_err(|e| e.to_string());
                let _ = sender.send(Message::Done(done));
            })
            .map_err(|e| e.to_string())?;
        run.receiver = Some(receiver);
        Ok(run)
    }

    /// The push `settings` asks for, aimed through the camera `basis` (Floor's plate is its
    /// own, wherever the camera is).
    pub fn params_for(&self, basis: &ScreenBasis, settings: &Settings) -> Params {
        let pull = match self.kind {
            PushKind::Dryer => {
                let [x, y] = settings.screen_direction();
                let dir = geom::add(geom::scale(basis.right, x), geom::scale(basis.up, y));
                Pull::Dryer {
                    dir: geom::unit(dir).unwrap_or(basis.right),
                }
            }
            PushKind::Spin => Pull::Spin {
                centre: self.centre,
                axis: geom::unit(basis.toward_viewer).unwrap_or([0.0, 0.0, 1.0]),
            },
            PushKind::Floor => Pull::Floor { plate: self.plate },
        };
        let strength = settings.strengths[Settings::index(self.kind)]
            .clamp(forces::MIN_STRENGTH, self.kind.max_strength());
        Params { pull, strength }
    }

    /// Aim the push through the camera `basis` at the strength `settings` give: the run takes
    /// it at once.
    pub fn steer(&mut self, basis: &ScreenBasis, settings: &Settings) {
        let params = self.params_for(basis, settings);
        *self.params.lock().unwrap_or_else(|e| e.into_inner()) = params;
    }

    /// Move Floor's plate to `plate`: the run takes it at once.
    pub fn set_plate(&mut self, plate: Plate) {
        self.plate = plate;
        let mut params = self.params.lock().unwrap_or_else(|e| e.into_inner());
        if let Pull::Floor { .. } = params.pull {
            params.pull = Pull::Floor { plate };
        }
    }

    /// The push as it now acts.
    pub fn params(&self) -> Params {
        *self.params.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_running(&self) -> bool {
        self.receiver.is_some()
    }

    /// Whether the run has been asked to stop.
    pub fn is_stopping(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Ask the run to stop: the structure stays where it has got ([`Run::poll`] gives it).
    pub fn stop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Take in what the run has done: the latest structure, and whether it has ended.
    pub fn poll(&mut self) -> Polled {
        let mut polled = Polled::default();
        let Some(receiver) = &self.receiver else {
            return polled;
        };
        loop {
            match receiver.try_recv() {
                Ok(Message::Frame(coords)) => polled.coords = Some(coords),
                Ok(Message::Done(done)) => {
                    polled.ended = Some(done.map(|coords| {
                        polled.coords = Some(coords);
                    }));
                    break;
                }
                Err(TryRecvError::Empty) => return polled,
                // The thread ended without a word: it panicked.
                Err(TryRecvError::Disconnected) => {
                    polled.ended = Some(Err(three_d::Error::GenerationFailed.to_string()));
                    break;
                }
            }
        }
        self.receiver = None;
        polled
    }

    /// Stop the run and wait until it has (tests).
    pub fn finish(&mut self) -> Polled {
        self.stop();
        let mut last = Polled::default();
        loop {
            let polled = self.poll();
            if polled.coords.is_some() {
                last.coords = polled.coords;
            }
            if polled.ended.is_some() {
                last.ended = polled.ended;
                return last;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Whether `model` is still the structure this run pushes (the same atoms in the same
    /// order), so its coordinates can be put into it.
    pub fn fits(&self, model: &Model3d) -> bool {
        model.atoms.len() == self.elements.len()
            && model
                .atoms
                .iter()
                .zip(&self.elements)
                .all(|(a, e)| &a.element == e)
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looking down -z: right is +x, up is +y.
    fn front() -> ScreenBasis {
        ScreenBasis {
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            toward_viewer: [0.0, 0.0, 1.0],
            angstrom_per_point: 0.05,
        }
    }

    fn pentane() -> Model3d {
        three_d::generate_from_molfile(
            include_str!("../tests/data/drawn/pentane.mol"),
            ForceField::Uff,
            Solvation::default(),
        )
        .expect("pentane")
    }

    fn mean(coords: &[Vec3], atoms: &[usize]) -> Vec3 {
        let sum = atoms.iter().fold([0.0; 3], |s, &i| geom::add(s, coords[i]));
        geom::scale(sum, 1.0 / atoms.len() as f64)
    }

    fn settings(kind: PushKind, strength: f64, angle: f64) -> Settings {
        let mut settings = Settings {
            kind,
            angle,
            ..Settings::default()
        };
        *settings.strength_mut() = strength;
        settings
    }

    /// Run a push until the structure it shows passes `done` (ten seconds at most), then stop
    /// it: where the structure got.
    fn pushed(
        model: &Model3d,
        selected: &[usize],
        settings: &Settings,
        done: impl Fn(&[Vec3]) -> bool,
    ) -> Vec<Vec3> {
        let mut run = Run::start(
            model,
            ForceField::Uff,
            Solvation::default(),
            Vec::new(),
            Vec::new(),
            selected,
            &[],
            settings,
            &front(),
            None,
        )
        .expect("started");
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            let polled = run.poll();
            assert_eq!(polled.ended, None, "the run ended by itself");
            if polled.coords.as_deref().is_some_and(&done) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let polled = run.finish();
        assert_eq!(polled.ended, Some(Ok(())));
        polled.coords.expect("the structure")
    }

    /// A Dryer blowing up the screen on one end of pentane bends that end up, and the molecule
    /// as a whole stays where it was.
    #[test]
    fn a_dryer_blows_the_selected_end_along_the_screen() {
        let model = pentane();
        let before: Vec<Vec3> = model.atoms.iter().map(|a| a.pos).collect();
        // The first carbon and its hydrogens.
        let end: Vec<usize> = std::iter::once(0)
            .chain(model.bonds.iter().filter_map(|b| match (b.begin, b.end) {
                (0, h) | (h, 0) if model.atoms[h].element == "H" => Some(h),
                _ => None,
            }))
            .collect();
        let lifted = |coords: &[Vec3]| mean(coords, &end)[1] - mean(&before, &end)[1] > 0.5;
        let after = pushed(&model, &end, &settings(PushKind::Dryer, 20.0, 90.0), lifted);
        let moved = geom::sub(mean(&after, &end), mean(&before, &end));
        assert!(moved[1] > 0.3, "the end moved by {moved:?}");
        let all: Vec<usize> = (0..before.len()).collect();
        let drift = geom::sub(mean(&after, &all), mean(&before, &all));
        assert!(
            geom::norm(drift) < moved[1],
            "the whole drifted by {drift:?}"
        );
    }

    /// A Dryer needs atoms to blow on.
    #[test]
    fn a_dryer_with_nothing_selected_is_refused() {
        let refused = Run::start(
            &pentane(),
            ForceField::Uff,
            Solvation::default(),
            Vec::new(),
            Vec::new(),
            &[],
            &[],
            &Settings::default(),
            &front(),
            None,
        );
        assert!(refused.is_err());
    }

    /// Spin about the line of sight spreads the molecule out across the screen.
    #[test]
    fn spin_spreads_the_structure_out_from_the_axis() {
        let model = pentane();
        let before: Vec<Vec3> = model.atoms.iter().map(|a| a.pos).collect();
        let all: Vec<usize> = (0..before.len()).collect();
        let radius = |coords: &[Vec3]| {
            let centre = mean(coords, &all);
            coords
                .iter()
                .map(|p| {
                    let d = geom::sub(*p, centre);
                    d[0] * d[0] + d[1] * d[1]
                })
                .sum::<f64>()
        };
        let spread = |coords: &[Vec3]| radius(coords) > radius(&before) * 1.05;
        let after = pushed(&model, &[], &settings(PushKind::Spin, 10.0, 0.0), spread);
        assert!(spread(&after));
    }

    /// Floor drops the structure onto its plate, put a little below it, which it does not go
    /// through; the plate stays where it was put whichever way the camera turns, and goes
    /// where it is put anew while the push runs.
    #[test]
    fn floor_drops_the_structure_onto_its_plate() {
        let model = pentane();
        let before: Vec<Vec3> = model.atoms.iter().map(|a| a.pos).collect();
        let all: Vec<usize> = (0..before.len()).collect();
        // Slanted, and 1.5 Å clear of the molecule.
        let normal = geom::unit([0.3, -1.0, 0.2]).unwrap();
        let touching = Plate::touching(&before, &[], normal);
        let plate = Plate {
            point: geom::add(touching.point, geom::scale(normal, 1.5)),
            ..touching
        };
        let mut run = Run::start(
            &model,
            ForceField::Uff,
            Solvation::default(),
            Vec::new(),
            Vec::new(),
            &[],
            &[],
            &settings(PushKind::Floor, 20.0, 0.0),
            &front(),
            Some(plate),
        )
        .expect("started");
        assert_eq!(run.params().pull, Pull::Floor { plate });
        let turned = ScreenBasis {
            right: [0.0, 0.0, -1.0],
            toward_viewer: [1.0, 0.0, 0.0],
            ..front()
        };
        run.steer(&turned, &settings(PushKind::Floor, 20.0, 0.0));
        assert_eq!(run.params().pull, Pull::Floor { plate });
        let along = |coords: &[Vec3]| geom::dot(mean(coords, &all), normal);
        let fallen = |coords: &[Vec3]| along(coords) > along(&before) + 1.0;
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(10)
            && !run.poll().coords.as_deref().is_some_and(fallen)
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        // Let it settle on the plate a while.
        std::thread::sleep(Duration::from_millis(300));
        let moved = Plate {
            point: geom::add(plate.point, [0.0, 0.0, 1.0]),
            ..plate
        };
        run.set_plate(moved);
        assert_eq!(run.params().pull, Pull::Floor { plate: moved });
        let after = run.finish().coords.expect("the structure");
        assert!(fallen(&after));
        // No atom deeper into the wall than the push can press it.
        let deepest = after
            .iter()
            .map(|p| geom::dot(geom::sub(*p, plate.point), normal))
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(deepest < 0.6, "{deepest} Å into the wall");
    }

    /// Without a plate given, Floor's plate is put against the atoms, below them on the
    /// screen.
    #[test]
    fn floor_without_a_plate_puts_one_against_the_atoms() {
        let model = pentane();
        let coords: Vec<Vec3> = model.atoms.iter().map(|a| a.pos).collect();
        let mut run = Run::start(
            &model,
            ForceField::Uff,
            Solvation::default(),
            Vec::new(),
            Vec::new(),
            &[],
            &[],
            &settings(PushKind::Floor, 5.0, 0.0),
            &front(),
            None,
        )
        .expect("started");
        let Pull::Floor { plate } = run.params().pull else {
            panic!("a plate");
        };
        assert_eq!(plate, Plate::touching(&coords, &[], [0.0, -1.0, 0.0]));
        run.finish();
    }

    /// The push turns with the camera.
    #[test]
    fn the_push_follows_the_camera() {
        let model = pentane();
        let mut run = Run::start(
            &model,
            ForceField::Uff,
            Solvation::default(),
            Vec::new(),
            Vec::new(),
            &[0],
            &[],
            &settings(PushKind::Dryer, 5.0, 0.0),
            &front(),
            None,
        )
        .expect("started");
        assert!(matches!(run.params().pull, Pull::Dryer { dir } if dir == [1.0, 0.0, 0.0]));
        let turned = ScreenBasis {
            right: [0.0, 0.0, -1.0],
            toward_viewer: [1.0, 0.0, 0.0],
            ..front()
        };
        run.steer(&turned, &settings(PushKind::Dryer, 5.0, 0.0));
        assert!(matches!(run.params().pull, Pull::Dryer { dir } if dir == [0.0, 0.0, -1.0]));
        run.finish();
    }
}
