//! A finished parameter scan as a package (`.odchem`) keeps it, so the パラメータスキャン window
//! shows its curve or map again once the document is opened, and a click still puts a point
//! into the design or the model: [`SavedScan`], made by [`super::Run::to_saved`] and turned back
//! into a finished run by [`super::Run::from_saved`]. A package writes it as one part,
//! `scan/scan.json` ([`SavedScan::to_json`]):
//!
//! - the axes: each parameter (its step or atoms), its name as the window showed it (named
//!   again in the app's language when read) and its values;
//! - each grid point's energy (`null` for a point not computed — the scan was cancelled — or
//!   one that failed: those are listed in `failed`), and the points whose minimisation did not
//!   converge;
//! - the force field, the solvent and the energy unit, and whether the scan was relaxed;
//! - what was scanned, as it was when the scan started, so a point is applied as before: the
//!   assembly's design (as its `.odasm` file holds it, version and all) or the 3D model (its
//!   molfile, atoms at full precision, bonds) with the atom that did not move;
//! - a relaxed scan's minimised structure at each point (what applying a point of it puts
//!   into the model);
//! - the atoms evaluated, whether the scan was cancelled and how long it took.
//!
//! Only a scan that has ended is kept: one that is cancelled with the points done by then, as
//! the window shows it; one that could not start not at all.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::source::Source;
use super::{Scan, ScanAxis};
use crate::three_d::geom::Vec3;
use crate::three_d::saved::{molfile_atom_count, nan_for_null};
use crate::three_d::{Atom3d, Bond3d, ForceField, Model3d, Solvation, restore_ions};

/// A finished scan, as a package saves it.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedScan {
    pub scan: Scan,
    /// What was scanned, as it was when the scan started.
    pub source: Source,
    /// A relaxed scan's minimised structure at each point (`None` for a point without one).
    pub structures: Vec<Option<Vec<Vec3>>>,
    /// Atoms in the structure evaluated, when the scan got as far as reading it.
    pub atoms: Option<usize>,
    /// How long the scan took.
    pub elapsed: Duration,
    pub cancelled: bool,
}

/// `scan/scan.json`. Built and taken apart field by field (no `..`), so a field added to
/// [`SavedScan`] or [`Scan`] does not compile until it is saved or said not to be.
#[derive(Debug, Serialize, Deserialize)]
struct Json {
    axes: Vec<ScanAxis>,
    /// One per grid point, in grid order: `null` for a point not computed or failed.
    energies: Vec<Option<f64>>,
    /// The points that failed (their energies `null`).
    #[serde(default)]
    failed: Vec<usize>,
    /// The points whose minimisation ran out of steps still moving.
    #[serde(default)]
    unconverged: Vec<usize>,
    force_field: ForceField,
    #[serde(default)]
    solvation: Solvation,
    unit: String,
    #[serde(default)]
    relaxed: bool,
    source: SourceJson,
    /// Empty, or one per grid point.
    #[serde(default)]
    structures: Vec<Option<Vec<Vec3>>>,
    #[serde(default)]
    atoms: Option<usize>,
    #[serde(default)]
    elapsed: Duration,
    #[serde(default)]
    cancelled: bool,
}

/// What was scanned; its parameters are the axes'.
#[derive(Debug, Serialize, Deserialize)]
enum SourceJson {
    /// The design as an `.odasm` file holds it (see [`crate::assembly::file`]).
    Assembly { design: serde_json::Value },
    Model {
        model: ModelJson,
        anchor: Option<usize>,
    },
}

/// A [`Model3d`], field by field.
#[derive(Debug, Serialize, Deserialize)]
struct ModelJson {
    molfile: String,
    atoms: Vec<Atom3d>,
    bonds: Vec<Bond3d>,
    force_field: ForceField,
    /// `null` for an energy that could not be computed (NaN).
    #[serde(deserialize_with = "nan_for_null")]
    energy: f64,
    energy_unit: String,
    #[serde(default)]
    solvation: Solvation,
    #[serde(default)]
    formula: String,
}

impl SavedScan {
    /// `scan/scan.json`.
    pub fn to_json(&self) -> Vec<u8> {
        let SavedScan {
            scan:
                Scan {
                    axes,
                    energies,
                    force_field,
                    solvation,
                    unit,
                    // Whether the first axis is the assembly's: the parameters say.
                    assembly: _,
                    relaxed,
                    unconverged,
                },
            source,
            structures,
            atoms,
            elapsed,
            cancelled,
        } = self.clone();
        let indices = |flag: &dyn Fn(usize) -> bool| -> Vec<usize> {
            (0..energies.len()).filter(|&i| flag(i)).collect()
        };
        let failed = indices(&|i| energies[i].is_some_and(f64::is_nan));
        let unconverged = indices(&|i| unconverged.get(i).copied().unwrap_or(false));
        let source = match source {
            Source::Assembly { design, .. } => SourceJson::Assembly {
                design: serde_json::from_str(&crate::assembly::file::to_string(&design))
                    .expect("an .odasm file is JSON"),
            },
            Source::Model { model, anchor, .. } => {
                let Model3d {
                    atoms,
                    bonds,
                    force_field,
                    energy,
                    energy_unit,
                    solvation,
                    formula,
                    molfile,
                } = model;
                SourceJson::Model {
                    model: ModelJson {
                        molfile,
                        atoms,
                        bonds,
                        force_field,
                        energy,
                        energy_unit,
                        solvation,
                        formula,
                    },
                    anchor,
                }
            }
        };
        let json = Json {
            axes,
            energies: energies
                .into_iter()
                .map(|e| e.filter(|e| !e.is_nan()))
                .collect(),
            failed,
            unconverged,
            force_field,
            solvation,
            unit,
            relaxed,
            source,
            structures,
            atoms,
            elapsed,
            cancelled,
        };
        serde_json::to_vec(&json).expect("a scan always serialises")
    }

    /// The scan saved in `bytes` (`scan/scan.json`). The error, for the message, says what does
    /// not hold: JSON or a design that cannot be read, or energies, structures or parameters
    /// that do not fit the grid or what was scanned.
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        let Json {
            axes,
            energies,
            failed,
            unconverged,
            force_field,
            solvation,
            unit,
            relaxed,
            source,
            structures,
            atoms,
            elapsed,
            cancelled,
        } = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let mismatch = || t!("io.package.scan_mismatch").to_owned();
        let total = energies.len();
        let grid_fits = !axes.is_empty()
            && axes
                .iter()
                .all(|a| !a.values.is_empty() && a.values.iter().all(|v| v.is_finite()))
            && axes
                .iter()
                .try_fold(1usize, |points, a| points.checked_mul(a.values.len()))
                == Some(total)
            && failed.iter().chain(&unconverged).all(|&i| i < total)
            && (structures.is_empty() || structures.len() == total);
        if !grid_fits {
            return Err(mismatch());
        }
        let params: Vec<_> = axes.iter().map(|a| a.param.clone()).collect();
        let source = match source {
            SourceJson::Assembly { design } => {
                if !params.iter().all(super::Param::is_assembly) {
                    return Err(mismatch());
                }
                let design = crate::assembly::file::from_str(&design.to_string())
                    .map_err(|e| e.to_string())?;
                Source::assembly(&design, params)
            }
            SourceJson::Model { model, anchor } => {
                let ModelJson {
                    molfile,
                    mut atoms,
                    mut bonds,
                    force_field,
                    energy,
                    energy_unit,
                    solvation,
                    formula,
                } = model;
                let n = atoms.len();
                let fits = n > 0
                    && molfile_atom_count(&molfile) == Some(n)
                    && bonds.iter().all(|b| b.begin < n && b.end < n)
                    && anchor.is_none_or(|a| a < n)
                    && params.iter().all(|p| {
                        p.restraint(0.0)
                            .is_some_and(|restraint| restraint.is_valid_for(n))
                    })
                    && structures.iter().flatten().all(|s| s.len() == n);
                if !fits {
                    return Err(mismatch());
                }
                restore_ions(&mut atoms, &mut bonds, &molfile);
                let model = Model3d {
                    atoms,
                    bonds,
                    force_field,
                    energy,
                    energy_unit,
                    solvation,
                    formula,
                    molfile,
                };
                Source::model(&model, anchor, params)
            }
        };
        if structures
            .iter()
            .flatten()
            .flatten()
            .flatten()
            .any(|x| !x.is_finite())
        {
            return Err(mismatch());
        }
        // Each axis named again in the app's language (the file's names are those of the
        // language it was saved in).
        let (design, model) = match &source {
            Source::Assembly { design, .. } => (Some(design), None),
            Source::Model { model, .. } => (None, Some(model)),
        };
        let axes = axes
            .into_iter()
            .map(|a| ScanAxis {
                label: a.param.label(design, model),
                ..a
            })
            .collect();
        let mut scan = Scan::new(axes, force_field, solvation, unit);
        scan.energies = energies;
        for i in failed {
            scan.energies[i] = Some(f64::NAN);
        }
        for i in unconverged {
            scan.unconverged[i] = true;
        }
        scan.relaxed = relaxed;
        let mut structures = structures;
        structures.resize(total, None);
        Ok(Self {
            scan,
            source,
            structures,
            atoms,
            elapsed,
            cancelled,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::assembly::math::Rigid;
    use crate::assembly::{Component, Design, Instance};
    use crate::scan::run::Relax;
    use crate::scan::{Axis, Param, PoseField, Run};

    fn butane() -> Model3d {
        crate::conformer::tests::butane(ForceField::Uff)
    }

    fn dihedral(points: usize) -> Axis {
        Axis {
            param: Param::Dihedral([0, 1, 2, 3]),
            start: -180.0,
            end: 180.0,
            points,
        }
    }

    /// A relaxed scan of butane's C–C–C–C dihedral over 3 points, finished.
    pub(crate) fn relaxed_butane_scan(model: &Model3d) -> Run {
        let source = Source::model(model, None, vec![Param::Dihedral([0, 1, 2, 3])]);
        let mut run = Run::start_relaxed(
            source,
            &[dihedral(3)],
            ForceField::Uff,
            Solvation::default(),
            Relax::new(Vec::new()),
        )
        .expect("starts");
        run.wait();
        assert!(run.error.is_none(), "{:?}", run.error);
        run
    }

    /// Two waters placed by hand: the second's x scanned.
    fn two_waters() -> (Design, Param) {
        let atom = |element: &str, pos| Atom3d {
            element: element.into(),
            pos,
            ..Default::default()
        };
        let bond = |end| Bond3d {
            begin: 0,
            end,
            order: 1,
            ..Default::default()
        };
        let placed = |x| Instance {
            component: 0,
            transform: Rigid::translation([x, 0.0, 0.0]),
        };
        let design = Design {
            components: vec![Component {
                name: "water".into(),
                atoms: vec![
                    atom("O", [0.0, 0.0, 0.0]),
                    atom("H", [0.96, 0.0, 0.0]),
                    atom("H", [-0.24, 0.93, 0.0]),
                ],
                bonds: vec![bond(1), bond(2)],
                orient: None,
                ..Default::default()
            }],
            manual: vec![placed(0.0), placed(3.0)],
            ..Default::default()
        };
        let param = Param::Pose {
            index: 1,
            field: PoseField::Position(0),
        };
        (design, param)
    }

    /// A relaxed scan of the model comes back from its JSON as it was: the grid, the energies,
    /// the minimised structures at full precision, the model scanned and the time it took.
    #[test]
    fn a_relaxed_scan_of_the_model_reads_back() {
        let model = butane();
        let run = relaxed_butane_scan(&model);
        let saved = run.to_saved().expect("finished");
        assert!(saved.scan.relaxed);
        assert!(saved.structures.iter().all(Option::is_some));
        let back = SavedScan::from_json(&saved.to_json()).unwrap();
        assert_eq!(back, saved);
        let Source::Model { model: scanned, .. } = &back.source else {
            panic!("the model");
        };
        assert_eq!(*scanned, model);

        let reopened = Run::from_saved(back);
        assert!(!reopened.is_running() && !reopened.was_cancelled());
        assert_ne!(reopened.id(), run.id());
        assert_eq!(reopened.scan, run.scan);
        for i in 0..run.scan.total() {
            assert_eq!(reopened.structure(i), run.structure(i));
        }
        // The setup's time is not kept: the window shows it only while a scan runs.
        let (p, q) = (reopened.progress(), run.progress());
        assert_eq!((p.done, p.total, p.elapsed), (q.done, q.total, q.elapsed));
        assert_eq!(reopened.to_saved(), Some(saved));
    }

    /// JSON written by a later version with a force field or solvent this one does not have
    /// still reads, as the default.
    #[test]
    fn a_scan_reads_a_later_versions_force_field_and_solvent() {
        let saved = relaxed_butane_scan(&butane()).to_saved().unwrap();
        let mut json: serde_json::Value = serde_json::from_slice(&saved.to_json()).unwrap();
        json["force_field"] = serde_json::json!("Amoeba");
        json["solvation"] =
            serde_json::json!({"solvent": "Supercritical CO2", "distance_dependent": false});
        json["source"]["Model"]["model"]["force_field"] = serde_json::json!("Amoeba");
        let back = SavedScan::from_json(&serde_json::to_vec(&json).unwrap()).unwrap();
        assert_eq!(back.scan.force_field, ForceField::default());
        assert_eq!(back.scan.solvation, Solvation::default());
        assert_eq!(back.scan.energies, saved.scan.energies);
        assert_eq!(back.structures, saved.structures);
    }

    /// A cancelled scan of the assembly keeps its points as they were: those not computed,
    /// a failed one, an unconverged one; the design it scanned is read back as its `.odasm`
    /// file is.
    #[test]
    fn a_cancelled_scan_of_the_assembly_reads_back_partial() {
        let (design, param) = two_waters();
        let source = Source::assembly(&design, vec![param.clone()]);
        let axis = Axis {
            param,
            start: 2.5,
            end: 4.0,
            points: 4,
        };
        let mut run =
            Run::start(source, &[axis], ForceField::Uff, Solvation::default()).expect("starts");
        run.wait();
        let mut saved = run.to_saved().unwrap();
        saved.scan.energies[1] = Some(f64::NAN);
        saved.scan.energies[3] = None;
        saved.scan.unconverged[0] = true;
        saved.cancelled = true;
        saved.elapsed = Duration::from_nanos(1_234_567_891);
        let json = saved.to_json();
        let back = SavedScan::from_json(&json).unwrap();
        assert_eq!(back.scan.energies[0], saved.scan.energies[0]);
        assert!(back.scan.energies[1].unwrap().is_nan(), "failed");
        assert_eq!(back.scan.energies[2], saved.scan.energies[2]);
        assert_eq!(back.scan.energies[3], None, "not computed");
        assert!(back.scan.is_unconverged(0));
        assert_eq!(back.scan.done(), 3);
        assert_eq!(back.scan.axes, saved.scan.axes);
        assert!(back.scan.assembly);
        assert_eq!(back.source, saved.source);
        assert_eq!((back.cancelled, back.elapsed), (true, saved.elapsed));
        let reopened = Run::from_saved(back);
        assert!(reopened.was_cancelled());
        assert_eq!(reopened.progress().elapsed, saved.elapsed);
        // The design is the `.odasm` file's JSON, version and all.
        let text: serde_json::Value = serde_json::from_slice(&json).unwrap();
        let file = &text["source"]["Assembly"]["design"];
        assert_eq!(
            crate::assembly::file::from_str(&file.to_string()).unwrap(),
            design
        );
        assert!(file["version"].is_u64());
    }

    /// A scan still running, or one that could not start, is not saved.
    #[test]
    fn only_a_scan_that_ended_is_saved() {
        let mut run = Run::running_for_test();
        assert_eq!(run.to_saved(), None);
        run.cancel();
        run.wait();
        assert!(run.to_saved().is_some_and(|s| s.cancelled));
        run.error = Some("could not start".into());
        assert_eq!(run.to_saved(), None);
    }

    /// JSON that does not fit its grid or what was scanned is refused, saying so; a design
    /// from a newer version says that.
    #[test]
    fn a_scan_that_does_not_fit_is_refused() {
        let run = relaxed_butane_scan(&butane());
        let json: serde_json::Value =
            serde_json::from_slice(&run.to_saved().unwrap().to_json()).unwrap();
        let refused = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut json = json.clone();
            change(&mut json);
            SavedScan::from_json(&serde_json::to_vec(&json).unwrap()).unwrap_err()
        };
        let mismatch = t!("io.package.scan_mismatch");
        let cases: [&dyn Fn(&mut serde_json::Value); 7] = [
            &|j| j["energies"] = serde_json::json!([1.0]),
            &|j| j["failed"] = serde_json::json!([3]),
            &|j| j["axes"] = serde_json::json!([]),
            &|j| j["axes"][0]["param"] = serde_json::json!({"Dihedral": [0, 1, 2, 99]}),
            &|j| j["structures"][0] = serde_json::json!([[0.0, 0.0, 0.0]]),
            &|j| j["source"]["Model"]["model"]["molfile"] = serde_json::json!(""),
            &|j| {
                j["axes"][0]["param"] =
                    serde_json::json!({"Pose": {"index": 0, "field": {"Position": 0}}})
            },
        ];
        for (i, case) in cases.iter().enumerate() {
            assert_eq!(refused(case), mismatch, "case {i}");
        }
        assert!(SavedScan::from_json(b"{\"axes\": [").is_err());

        let (design, param) = two_waters();
        let mut saved = run.to_saved().unwrap();
        saved.source = Source::assembly(&design, vec![param.clone()]);
        saved.scan.axes[0].param = param;
        let mut json: serde_json::Value = serde_json::from_slice(&saved.to_json()).unwrap();
        json["structures"] = serde_json::json!([]);
        json["source"]["Assembly"]["design"]["version"] = serde_json::json!(99);
        let e = SavedScan::from_json(&serde_json::to_vec(&json).unwrap()).unwrap_err();
        assert!(e.contains("99"), "{e}");
    }
}
