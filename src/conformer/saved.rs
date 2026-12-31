//! A finished conformational search as a package (`.odchem`) keeps it, so the 配座探索 window
//! shows its conformers again once the document is opened and a click still puts one into the
//! model: [`SavedConformers`], made by [`Run::to_saved`] and turned back into a finished run
//! by [`Run::from_saved`]. A package writes it as two parts (see [`crate::io::package`]):
//!
//! - `conformers/conformers.sdf`: the conformers, lowest energy first, as the window's Save
//!   SDF writes them ([`SavedConformers::to_sdf`]), for other programs; the app does not read
//!   it back (its coordinates are rounded to 4 decimals);
//! - `conformers/meta.json`: everything the run is made of again
//!   ([`SavedConformers::meta_json`]): the settings, the structure searched (the model's
//!   molfile) and its elements (what [`Run::fits`] compares the model with), the restraints
//!   held, each conformer at full precision with its energy, start and convergence, the
//!   starts done and failed, whether the search was cancelled and how long it took.
//!
//! Only a search that has ended without failing is kept; one cancelled is kept as the window
//! shows it, with the conformers found by then. Every field of the JSON but the structure
//! may be left out (`#[serde(default)]`), so later versions can add to it.

use std::time::{Duration, Instant};

use molecule_optimizer_rs::Molecule;
use serde::{Deserialize, Deserializer, Serialize};

use super::{Found, Method, RUNS, Run, Settings, hopping};
use crate::three_d::{self, Constraint};

/// A finished conformational search, as a package saves it.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedConformers {
    pub settings: Settings,
    /// The model's molfile the search read: the structure searched, atom order and all.
    pub molfile: String,
    /// The model's elements, to tell whether the model is still the structure searched.
    pub elements: Vec<String>,
    /// The restraints every conformer held.
    pub constraints: Vec<Constraint>,
    /// The conformers, lowest energy first.
    pub conformers: Vec<Found>,
    /// Starts minimised, and starts that failed.
    pub completed: usize,
    pub failed: usize,
    pub cancelled: bool,
    /// How long the search took.
    pub elapsed: Duration,
}

/// `conformers/meta.json`. Built and taken apart field by field (no `..`), so a field added to
/// [`SavedConformers`] does not compile until it is saved or said not to be.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Meta {
    settings: Settings,
    structure: String,
    elements: Vec<String>,
    /// Of the kinds this version has: one a later version added is left out (see
    /// [`crate::serde_compat::known_elements`]).
    #[serde(deserialize_with = "crate::serde_compat::known_elements")]
    constraints: Vec<Constraint>,
    conformers: Vec<Found>,
    completed: usize,
    failed: usize,
    cancelled: bool,
    elapsed: Duration,
}

/// `f64::INFINITY` for `null`: serde_json writes a value that is not finite as `null`.
pub(crate) fn infinite_for_null<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.unwrap_or(f64::INFINITY))
}

impl SavedConformers {
    /// `conformers/meta.json`.
    pub fn meta_json(&self) -> Vec<u8> {
        let SavedConformers {
            settings,
            molfile,
            elements,
            constraints,
            conformers,
            completed,
            failed,
            cancelled,
            elapsed,
        } = self.clone();
        let meta = Meta {
            settings,
            structure: molfile,
            elements,
            constraints,
            conformers,
            completed,
            failed,
            cancelled,
            elapsed,
        };
        serde_json::to_vec_pretty(&meta).expect("a conformer search always serialises")
    }

    /// The search saved in `meta` (`conformers/meta.json`). The error, for the message, says
    /// what does not hold: JSON that cannot be read, or conformers, elements or restraints
    /// that do not fit the structure searched.
    pub fn from_meta(meta: &[u8]) -> Result<Self, String> {
        let Meta {
            settings,
            structure,
            elements,
            constraints,
            conformers,
            completed,
            failed,
            cancelled,
            elapsed,
        } = serde_json::from_slice(meta).map_err(|e| e.to_string())?;
        let saved = Self {
            settings,
            molfile: structure,
            elements,
            constraints,
            conformers,
            completed,
            failed,
            cancelled,
            elapsed,
        };
        saved.structure()?;
        Ok(saved)
    }

    /// The structure searched, read from its molfile, once it is checked that the elements,
    /// every conformer and every restraint fit it.
    fn structure(&self) -> Result<Molecule, String> {
        let mismatch = || t!("io.package.conformers_mismatch").to_owned();
        let mol = three_d::read_molfile(&self.molfile).map_err(|_| mismatch())?;
        let atoms = mol.num_atoms();
        let fits = atoms > 0
            && self.elements.len() == atoms
            && self.conformers.iter().all(|c| {
                c.coords.len() == atoms && c.coords.iter().flatten().all(|x| x.is_finite())
            })
            && self.constraints.iter().all(|c| c.is_valid_for(atoms));
        if fits { Ok(mol) } else { Err(mismatch()) }
    }

    /// `conformers/conformers.sdf`: what the window's Save SDF writes (see [`Run::to_sdf`]);
    /// empty when the structure cannot be read (never for one [`Run::to_saved`] made).
    pub fn to_sdf(&self) -> String {
        match three_d::read_molfile(&self.molfile) {
            Ok(mol) => super::sdf(&mol, &self.settings, &self.conformers),
            Err(_) => String::new(),
        }
    }
}

impl Run {
    /// The search as a package saves it: `None` while it runs (its conformers are not all in)
    /// or when it failed (there is nothing to show but why).
    pub fn to_saved(&self) -> Option<SavedConformers> {
        if self.is_running() || self.error.is_some() {
            return None;
        }
        Some(SavedConformers {
            settings: self.settings,
            molfile: three_d::molblock(&self.mol, &self.mol.coords),
            elements: self.elements.clone(),
            constraints: self.constraints.clone(),
            conformers: self.conformers.clone(),
            completed: self.completed,
            failed: self.failed,
            cancelled: self.cancelled,
            elapsed: self.progress().elapsed,
        })
    }

    /// The finished search `saved` holds, as it was when saved; the error says why it cannot
    /// be (see [`SavedConformers::from_meta`]).
    pub fn from_saved(saved: SavedConformers) -> Result<Run, String> {
        let mol = saved.structure()?;
        // A Monte Carlo search under a slow force field had as many starts as minima were found.
        let total = (saved.settings.method == Method::MonteCarlo
            && !saved.cancelled
            && hopping::is_slow(saved.settings.force_field))
        .then_some(saved.completed + saved.failed);
        let SavedConformers {
            settings,
            molfile: _,
            elements,
            constraints,
            conformers,
            completed,
            failed,
            cancelled,
            elapsed,
        } = saved;
        Ok(Run {
            id: RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            handle: None,
            mol,
            elements,
            settings,
            constraints,
            conformers,
            completed,
            failed,
            best: None,
            cancelled,
            error: None,
            started: Instant::now(),
            elapsed: Some(elapsed),
            seen: 0,
            total,
            devices: Default::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three_d::ForceField;

    fn finished() -> Run {
        let model = super::super::tests::butane(ForceField::Uff);
        let settings = Settings {
            starts: 6,
            force_field: ForceField::Uff,
            energy_window: f64::INFINITY,
            ..Settings::default()
        };
        let mut run = Run::start(&model, settings, &[Constraint::Fix(0)], &[]).expect("search");
        run.wait();
        assert!(run.error().is_none());
        run
    }

    /// A finished search comes back from its meta as it was: the same conformers at full
    /// precision, settings (an infinite energy window too), counts and time; the SD file is
    /// the one the window saves.
    #[test]
    fn a_search_reads_back_from_its_meta() {
        let run = finished();
        let saved = run.to_saved().expect("finished");
        let back = SavedConformers::from_meta(&saved.meta_json()).unwrap();
        assert_eq!(back, saved);
        assert!(back.settings.energy_window.is_infinite());
        assert_eq!(back.to_sdf(), run.to_sdf());
        let reopened = Run::from_saved(back).unwrap();
        assert!(!reopened.is_running());
        assert_ne!(reopened.id(), run.id());
        assert_eq!(reopened.conformers, run.conformers);
        assert_eq!(reopened.progress(), run.progress());
        assert_eq!(reopened.to_sdf(), run.to_sdf());
        assert_eq!(reopened.to_saved(), Some(saved));
    }

    /// A Monte Carlo search comes back too, under a slow force field with as many starts as
    /// minima were found. A file from before it reads with the defaults of its settings.
    #[test]
    fn a_monte_carlo_search_reads_back_and_older_files_still_do() {
        let model = super::super::tests::butane(ForceField::Uff);
        for force_field in [ForceField::Uff, ForceField::Am1] {
            let settings = Settings {
                method: Method::MonteCarlo,
                chains: 3,
                hops: 7,
                temperature: 650.0,
                force_field,
                ..Settings::default()
            };
            let mut run = Run::start(&model, settings, &[], &[]).expect("search");
            run.wait();
            let saved = run.to_saved().expect("finished");
            let back = SavedConformers::from_meta(&saved.meta_json()).unwrap();
            assert_eq!(back, saved);
            let reopened = Run::from_saved(back).unwrap();
            assert_eq!(reopened.settings, settings);
            assert_eq!(reopened.progress(), run.progress());
        }
        let saved = finished().to_saved().unwrap();
        let mut json: serde_json::Value = serde_json::from_slice(&saved.meta_json()).unwrap();
        let settings = json["settings"].as_object_mut().unwrap();
        for new in ["chains", "hops", "temperature"] {
            assert!(settings.remove(new).is_some());
        }
        let back = SavedConformers::from_meta(&serde_json::to_vec(&json).unwrap()).unwrap();
        assert_eq!(back, saved);
    }

    /// Meta written by a later version with values this one does not have still reads: a
    /// method, force field or solvent it does not know as the default, a restraint of a kind
    /// it does not know left out.
    #[test]
    fn a_search_reads_a_later_versions_values() {
        let saved = finished().to_saved().unwrap();
        assert_eq!(saved.constraints, [Constraint::Fix(0)]);
        let mut json: serde_json::Value = serde_json::from_slice(&saved.meta_json()).unwrap();
        json["settings"]["method"] = serde_json::json!("Metadynamics");
        json["settings"]["force_field"] = serde_json::json!("Amoeba");
        json["settings"]["solvation"]["solvent"] = serde_json::json!("Supercritical CO2");
        json["constraints"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"Plane": [[0, 1, 2], 0.0]}));
        let back = SavedConformers::from_meta(&serde_json::to_vec(&json).unwrap()).unwrap();
        assert_eq!(back.settings.method, super::super::Method::default());
        assert_eq!(back.settings.force_field, ForceField::default());
        assert_eq!(back.settings.solvation.solvent, three_d::Solvent::default());
        assert_eq!(
            back.settings.starts, saved.settings.starts,
            "the rest is kept"
        );
        assert_eq!(back.constraints, saved.constraints);
        assert_eq!(back.conformers, saved.conformers);
    }

    /// A search still running, or one that failed, is not saved.
    #[test]
    fn only_a_search_that_ended_is_saved() {
        let mut run = Run::running_for_test();
        assert_eq!(run.to_saved(), None);
        run.cancel();
        run.wait();
        let saved = run
            .to_saved()
            .expect("a cancelled search keeps what it found");
        assert!(saved.cancelled);
        assert_eq!(saved.conformers, run.conformers);
        run.error = Some("failed".into());
        assert_eq!(run.to_saved(), None);
    }

    /// Meta that does not fit the structure searched is refused, saying so.
    #[test]
    fn meta_that_does_not_fit_its_structure_is_refused() {
        let saved = finished().to_saved().unwrap();
        let mismatch = t!("io.package.conformers_mismatch");
        let refused = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut json: serde_json::Value = serde_json::from_slice(&saved.meta_json()).unwrap();
            change(&mut json);
            SavedConformers::from_meta(&serde_json::to_vec(&json).unwrap()).unwrap_err()
        };
        assert_eq!(
            refused(&|j| j["elements"] = serde_json::json!(["C"])),
            mismatch
        );
        assert_eq!(
            refused(&|j| j["conformers"][0]["coords"] = serde_json::json!([[0.0, 0.0, 0.0]])),
            mismatch
        );
        assert_eq!(
            refused(&|j| j["constraints"] = serde_json::json!([{"Fix": 99}])),
            mismatch
        );
        assert_eq!(
            refused(&|j| j["structure"] = serde_json::json!("")),
            mismatch
        );
        assert!(SavedConformers::from_meta(b"{\"conformers\": [").is_err());
    }
}
