//! MACE, the machine-learned potential, on libtorch: only in a build with the cargo feature
//! `mace` (see docs/DEVELOPMENT.md), as libtorch is several hundred megabytes and the released
//! app does without it.
//!
//! No model comes with the app: MACE-OFF's weights are for academic use only. The user picks a
//! model file converted by molecule_optimizer_rs's `tools/mace/export_torchscript.py`; its path
//! is kept in `mace_model.txt` in the settings folder, and `OPEN_DRAW_MACE_MODEL` overrides it.

use molecule_optimizer_rs::ff::{Constraint, ContribForceField, ForceFieldBuilder};
use molecule_optimizer_rs::{Error as MoError, Molecule};

use super::Error;

/// MACE as a force field: the model is read when a field is first built.
pub(super) struct Mace;

impl ForceFieldBuilder for Mace {
    fn name(&self) -> &str {
        "MACE"
    }

    fn build(
        &self,
        mol: &Molecule,
        constraints: &[Constraint],
    ) -> molecule_optimizer_rs::Result<ContribForceField> {
        loaded::build(mol, constraints)
    }
}

/// Whether MACE can be used, without reading the model: a quick look for the UI thread.
pub(super) fn check() -> Result<(), Error> {
    loaded::check()
}

/// Have the model read, or say why it cannot be.
pub(super) fn load() -> Result<(), Error> {
    loaded::load()
}

#[cfg(not(feature = "mace"))]
mod loaded {
    use super::*;

    pub fn build(
        _: &Molecule,
        _: &[Constraint],
    ) -> molecule_optimizer_rs::Result<ContribForceField> {
        Err(MoError::ForceField("built without MACE".into()))
    }

    pub fn check() -> Result<(), Error> {
        Err(Error::Mace(t!("three_d.error.mace_not_built").to_owned()))
    }

    pub fn load() -> Result<(), Error> {
        check()
    }
}

#[cfg(feature = "mace")]
pub use loaded::{model_path, set_model_path};

#[cfg(feature = "mace")]
mod loaded {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    use molecule_optimizer_rs::ml::mace::{MaceBuilder, MaceModel, MaceOptions};

    use super::*;

    /// The file in the settings folder that holds the chosen model file's path.
    const PATH_FILE: &str = "mace_model.txt";
    /// The environment variable that names the model file instead.
    const PATH_VAR: &str = "OPEN_DRAW_MACE_MODEL";

    /// The model read last, and the file it was read from.
    static MODEL: Mutex<Option<(PathBuf, MaceModel)>> = Mutex::new(None);

    /// The model file chosen.
    pub fn model_path() -> Option<PathBuf> {
        if let Some(path) = std::env::var_os(PATH_VAR).filter(|p| !p.is_empty()) {
            return Some(path.into());
        }
        let text = std::fs::read_to_string(crate::user_dir()?.join(PATH_FILE)).ok()?;
        let path = text.trim();
        (!path.is_empty()).then(|| path.into())
    }

    /// Choose the model file, now and for later starts.
    pub fn set_model_path(path: &Path) -> std::io::Result<()> {
        let dir = crate::user_dir().ok_or(std::io::ErrorKind::NotFound)?;
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(PATH_FILE), path.to_string_lossy().as_bytes())
    }

    pub fn check() -> Result<(), Error> {
        chosen().map(|_| ())
    }

    fn chosen() -> Result<PathBuf, Error> {
        let path = model_path()
            .ok_or_else(|| Error::Mace(t!("three_d.error.mace_no_model").to_owned()))?;
        if !path.is_file() {
            return Err(Error::Mace(t!(
                "three_d.error.mace_unreadable",
                path = path.display()
            )));
        }
        Ok(path)
    }

    pub fn load() -> Result<(), Error> {
        model().map(|_| ())
    }

    fn model() -> Result<MaceModel, Error> {
        let path = chosen()?;
        // Reading a model waits for nothing that could wait for this lock.
        let mut last = MODEL.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((from, model)) = &*last
            && *from == path
        {
            return Ok(model.clone());
        }
        let model = MaceModel::load_torchscript(&path, &MaceOptions::default()).map_err(|e| {
            eprintln!("warn: MACE model {}: {e}", path.display());
            Error::Mace(t!("three_d.error.mace_unreadable", path = path.display()))
        })?;
        *last = Some((path, model.clone()));
        Ok(model)
    }

    pub fn build(
        mol: &Molecule,
        constraints: &[Constraint],
    ) -> molecule_optimizer_rs::Result<ContribForceField> {
        let model = model().map_err(|e| MoError::ForceField(e.to_string()))?;
        MaceBuilder::new(model).build(mol, constraints)
    }
}
