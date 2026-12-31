//! A finished dimer search as a package (`.odchem`) keeps it, so the ２量体探索 window shows its
//! dimers again once the document is opened and a click still puts one into the model:
//! [`SavedDimers`], made by [`Run::to_saved`] and turned back into a finished run by
//! [`Run::from_saved`]. A package writes it as two parts (see [`crate::io::package`]):
//!
//! - `dimers/dimers.sdf`: the dimers, lowest energy first, as the window's Save SDF writes
//!   them, for other programs; the app does not read it back;
//! - `dimers/meta.json`: everything the run is made of again ([`SavedDimers::meta_json`]).
//!
//! Only a search that has ended without failing is kept. Every field of the JSON but the
//! structure may be left out (`#[serde(default)]`), so later versions can add to it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::{Fingerprint, Found, RUNS, Run, Settings};
use crate::three_d::{self, Constraint, PeriodicTorsion};

/// A finished dimer search, as a package saves it.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedDimers {
    pub settings: Settings,
    /// The model's molfile the search read.
    pub molfile: String,
    /// The model's elements.
    pub elements: Vec<String>,
    /// The dihedral interactions in the energy (the model's).
    pub terms: Vec<PeriodicTorsion>,
    /// The restraints held (the model's).
    pub constraints: Vec<Constraint>,
    /// The dimers, lowest energy first.
    pub dimers: Vec<Found>,
    /// A's and B's reference energies.
    pub reference: [f64; 2],
    pub completed: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub elapsed: Duration,
}

/// `dimers/meta.json`, built and taken apart field by field.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Meta {
    settings: Settings,
    structure: String,
    elements: Vec<String>,
    #[serde(deserialize_with = "crate::serde_compat::known_elements")]
    terms: Vec<PeriodicTorsion>,
    #[serde(deserialize_with = "crate::serde_compat::known_elements")]
    constraints: Vec<Constraint>,
    dimers: Vec<Found>,
    reference: [Option<f64>; 2],
    completed: usize,
    failed: usize,
    cancelled: bool,
    elapsed: Duration,
}

impl SavedDimers {
    /// `dimers/meta.json`.
    pub fn meta_json(&self) -> Vec<u8> {
        let SavedDimers {
            settings,
            molfile,
            elements,
            terms,
            constraints,
            dimers,
            reference,
            completed,
            failed,
            cancelled,
            elapsed,
        } = self.clone();
        let meta = Meta {
            settings,
            structure: molfile,
            elements,
            terms,
            constraints,
            dimers,
            reference: reference.map(|e| e.is_finite().then_some(e)),
            completed,
            failed,
            cancelled,
            elapsed,
        };
        serde_json::to_vec_pretty(&meta).expect("a dimer search always serialises")
    }

    /// The search saved in `meta`; the error says what does not hold.
    pub fn from_meta(meta: &[u8]) -> Result<Self, String> {
        let Meta {
            settings,
            structure,
            elements,
            terms,
            constraints,
            dimers,
            reference,
            completed,
            failed,
            cancelled,
            elapsed,
        } = serde_json::from_slice(meta).map_err(|e| e.to_string())?;
        Ok(Self {
            settings,
            molfile: structure,
            elements,
            terms,
            constraints,
            dimers,
            reference: reference.map(|e| e.unwrap_or(f64::NAN)),
            completed,
            failed,
            cancelled,
            elapsed,
        })
    }
}

impl SavedDimers {
    /// `dimers/dimers.sdf`: what the window's Save SDF writes (see [`Run::to_sdf`]); empty
    /// when the structure cannot be set up again.
    pub fn to_sdf(&self) -> String {
        Run::from_saved(self.clone()).map_or_else(|_| String::new(), |run| run.to_sdf())
    }
}

impl Run {
    /// The search as a package saves it: `None` while it runs or when it failed.
    pub fn to_saved(&self) -> Option<SavedDimers> {
        if self.is_running() || self.error.is_some() {
            return None;
        }
        Some(SavedDimers {
            settings: self.settings,
            molfile: three_d::molblock(&self.structure, &self.structure.coords),
            elements: self.elements.clone(),
            terms: self.terms.clone(),
            constraints: self.constraints.clone(),
            dimers: self.dimers.clone(),
            reference: self.reference,
            completed: self.completed,
            failed: self.failed,
            cancelled: self.cancelled,
            elapsed: self.progress().elapsed,
        })
    }

    /// The finished search `saved` holds, as it was when saved; the error says why it cannot
    /// be (a structure that cannot be read or set up, or dimers that do not fit it).
    pub fn from_saved(saved: SavedDimers) -> Result<Run, String> {
        let mismatch = || t!("io.package.dimers_mismatch").to_owned();
        let SavedDimers {
            settings,
            molfile,
            elements,
            terms,
            constraints,
            mut dimers,
            reference,
            completed,
            failed,
            cancelled,
            elapsed,
        } = saved;
        let structure = three_d::read_molfile(&molfile).map_err(|_| mismatch())?;
        let (system, kind) = Run::system(structure.clone(), &settings, &terms, &constraints)
            .map_err(|_| mismatch())?;
        let atoms = system.ab.num_atoms();
        let fits = elements.len() * if kind == super::Kind::Copies { 2 } else { 1 } == atoms
            && dimers.iter().all(|d| {
                d.coords.len() == atoms && d.coords.iter().flatten().all(|x| x.is_finite())
            });
        if !fits {
            return Err(mismatch());
        }
        for d in &mut dimers {
            d.print = Fingerprint::of(&system.parts, &d.coords);
        }
        Ok(Run {
            id: RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            handle: None,
            system: Arc::new(system),
            kind,
            structure,
            elements,
            terms,
            constraints,
            settings,
            dimers,
            reference,
            completed,
            failed,
            cancelled,
            error: None,
            started: Instant::now(),
            elapsed: Some(elapsed),
            seen: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dimer::Mode;
    use crate::three_d::ForceField;

    fn finished() -> Run {
        let model = super::super::tests::molecule("acetic_acid", ForceField::Uff);
        super::super::tests::search(
            &model,
            Settings {
                mode: Mode::Flexible,
                trials: 3,
                hops: 2,
                force_field: ForceField::Uff,
                energy_window: f64::INFINITY,
                ..Settings::default()
            },
        )
    }

    /// A finished search comes back from its meta as it was.
    #[test]
    fn a_search_reads_back_from_its_meta() {
        let run = finished();
        let saved = run.to_saved().expect("finished");
        let back = SavedDimers::from_meta(&saved.meta_json()).unwrap();
        assert_eq!(back, saved);
        assert!(back.settings.energy_window.is_infinite());
        let reopened = Run::from_saved(back).unwrap();
        assert!(!reopened.is_running());
        assert_ne!(reopened.id(), run.id());
        assert_eq!(reopened.dimers.len(), run.dimers.len());
        for (a, b) in reopened.dimers.iter().zip(&run.dimers) {
            assert_eq!(a.coords, b.coords);
            assert_eq!(a.energy, b.energy);
            assert!(a.print.matches(&b.print, 1e-6));
        }
        assert_eq!(
            reopened.binding(&reopened.dimers[0]),
            run.binding(&run.dimers[0])
        );
        assert_eq!(reopened.to_sdf(), run.to_sdf());
    }

    /// A later version's mode, force field or solvent reads as the default.
    #[test]
    fn a_search_reads_a_later_versions_values() {
        let saved = finished().to_saved().unwrap();
        let mut json: serde_json::Value = serde_json::from_slice(&saved.meta_json()).unwrap();
        json["settings"]["mode"] = serde_json::json!("Metadynamics");
        json["settings"]["force_field"] = serde_json::json!("Amoeba");
        json["future"] = serde_json::json!(1);
        let back = SavedDimers::from_meta(&serde_json::to_vec(&json).unwrap()).unwrap();
        assert_eq!(back.settings.mode, Mode::default());
        assert_eq!(back.settings.force_field, ForceField::default());
    }

    /// Dimers that do not fit the structure are refused.
    #[test]
    fn a_mismatch_is_refused() {
        let mut saved = finished().to_saved().unwrap();
        saved.dimers[0].coords.pop();
        assert!(Run::from_saved(saved).is_err());
    }
}
