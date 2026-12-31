//! 2D → 3D: turning the drawn structure into a 3D model with molecule_optimizer_rs.
//!
//! The pipeline is
//!
//! 1. [`molfile::to_molfile`] — the editor's [`Molecule`] (abbreviations expanded) as an MDL
//!    molfile, with wedges kept so the embedder sees the drawn stereochemistry;
//! 2. [`generate`] — the hydrogens are added, ETKDG embeds the structure in 3D and it is
//!    relaxed under the chosen [`ForceField`], giving a [`Model3d`];
//! 3. [`optimize`] / [`export`] — further minimisation, and writing the model out.
//!
//! [`job`] runs the slow part on a background thread.

use std::fmt;
use std::sync::atomic::AtomicBool;

use chembuider_rs::{Config, Molecule};

mod carry;
mod charges;
mod convert;
mod ctab;
pub mod edit;
mod engine;
pub mod geom;
pub mod interactions;
pub mod job;
mod mace;
pub mod molfile;
pub mod part;
pub mod push;
pub mod read;
pub mod saved;
pub mod segments;
pub mod to_2d;

pub use edit::{Constraint, Edit3d, PeriodicTorsion};
pub use job::{Job, JobState, Task};
pub use saved::Saved3d;
pub use segments::{Segment, Segments};

/// Minimiser iterations (BFGS) spent relaxing a freshly generated model, times the engine's
/// generate budget.
pub(crate) const GENERATE_STEPS: u32 = 500;
/// Minimiser iterations spent by an explicit "optimise" on an existing model.
pub const OPTIMIZE_STEPS: u32 = 2500;

/// The force fields offered for relaxing a model. One a later version added reads as the
/// default (see [`crate::serde_compat`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(remote = "Self")]
pub enum ForceField {
    #[default]
    Mmff94,
    Mmff94s,
    Uff,
    /// GAFF 1.81 with AM1-BCC charges.
    Gaff,
    /// GAFF 2.2.30 with AM1-BCC charges.
    Gaff2,
    /// The machine-learned potential, usable only in a build with the feature `mace`.
    Mace,
    /// The semi-empirical quantum method AM1: no force field, but chosen and used as one.
    Am1,
}
crate::serde_compat::lenient_unit_enum!(ForceField);

impl ForceField {
    /// The force fields that need nothing but the app.
    pub const ALL: [ForceField; 6] = [
        ForceField::Mmff94,
        ForceField::Mmff94s,
        ForceField::Uff,
        ForceField::Gaff,
        ForceField::Gaff2,
        ForceField::Am1,
    ];

    /// The force fields this build offers: [`ForceField::ALL`], and MACE when built with it.
    pub fn offered() -> impl Iterator<Item = ForceField> {
        let mace = cfg!(feature = "mace").then_some(ForceField::Mace);
        ForceField::ALL.into_iter().chain(mace)
    }

    /// Whether it has charges for a solvent to screen (AM1, whose charges are its electrons', is
    /// computed in the gas phase).
    pub fn has_charges(self) -> bool {
        match self {
            ForceField::Mmff94 | ForceField::Mmff94s | ForceField::Gaff | ForceField::Gaff2 => true,
            ForceField::Uff | ForceField::Mace | ForceField::Am1 => false,
        }
    }

    /// Whether its charges can be screened by a distance-dependent dielectric (ε·r).
    pub fn has_distance_dielectric(self) -> bool {
        matches!(self, ForceField::Mmff94 | ForceField::Mmff94s)
    }

    /// The force field's name, which is also how it is shown.
    pub fn id(self) -> &'static str {
        match self {
            ForceField::Mmff94 => "MMFF94",
            ForceField::Mmff94s => "MMFF94s",
            ForceField::Uff => "UFF",
            ForceField::Gaff => "GAFF",
            ForceField::Gaff2 => "GAFF2",
            ForceField::Mace => "MACE",
            ForceField::Am1 => "AM1",
        }
    }
}

impl fmt::Display for ForceField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

/// The medium the electrostatics are computed in: its relative permittivity ε divides every
/// charge–charge term, as RDKit's `setMMFFDielectricConstant` does. MMFF94/94s and GAFF/GAFF2
/// have such terms; UFF and MACE have none and AM1 is computed in the gas phase, so a solvent
/// changes nothing under them. It is the
/// continuum's screening of the charges and nothing more: no cavity, no solvation free energy.
/// One a later version added reads as a vacuum (see [`crate::serde_compat`]).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(remote = "Self")]
pub enum Solvent {
    #[default]
    Vacuum,
    Hexane,
    Toluene,
    DiethylEther,
    Chloroform,
    EthylAcetate,
    Thf,
    Dichloromethane,
    Acetone,
    Ethanol,
    Methanol,
    Acetonitrile,
    Dmf,
    Dmso,
    Water,
}
crate::serde_compat::lenient_unit_enum!(Solvent);

impl Solvent {
    /// Every solvent offered, roughly from the least polar to the most.
    pub const ALL: [Solvent; 15] = [
        Solvent::Vacuum,
        Solvent::Hexane,
        Solvent::Toluene,
        Solvent::DiethylEther,
        Solvent::Chloroform,
        Solvent::EthylAcetate,
        Solvent::Thf,
        Solvent::Dichloromethane,
        Solvent::Acetone,
        Solvent::Ethanol,
        Solvent::Methanol,
        Solvent::Acetonitrile,
        Solvent::Dmf,
        Solvent::Dmso,
        Solvent::Water,
    ];

    /// The solvent's English name: what files record (a scan's CSV, a conformer SD file),
    /// whatever the UI language.
    pub fn id(self) -> &'static str {
        match self {
            Solvent::Vacuum => "vacuum",
            Solvent::Hexane => "hexane",
            Solvent::Toluene => "toluene",
            Solvent::DiethylEther => "diethyl ether",
            Solvent::Chloroform => "chloroform",
            Solvent::EthylAcetate => "ethyl acetate",
            Solvent::Thf => "THF",
            Solvent::Dichloromethane => "dichloromethane",
            Solvent::Acetone => "acetone",
            Solvent::Ethanol => "ethanol",
            Solvent::Methanol => "methanol",
            Solvent::Acetonitrile => "acetonitrile",
            Solvent::Dmf => "DMF",
            Solvent::Dmso => "DMSO",
            Solvent::Water => "water",
        }
    }

    /// The solvent's name in the UI language.
    pub fn name(self) -> &'static str {
        match self {
            Solvent::Vacuum => t!("three_d.solvent.vacuum"),
            Solvent::Hexane => t!("three_d.solvent.hexane"),
            Solvent::Toluene => t!("three_d.solvent.toluene"),
            Solvent::DiethylEther => t!("three_d.solvent.diethyl_ether"),
            Solvent::Chloroform => t!("three_d.solvent.chloroform"),
            Solvent::EthylAcetate => t!("three_d.solvent.ethyl_acetate"),
            Solvent::Thf => t!("three_d.solvent.thf"),
            Solvent::Dichloromethane => t!("three_d.solvent.dichloromethane"),
            Solvent::Acetone => t!("three_d.solvent.acetone"),
            Solvent::Ethanol => t!("three_d.solvent.ethanol"),
            Solvent::Methanol => t!("three_d.solvent.methanol"),
            Solvent::Acetonitrile => t!("three_d.solvent.acetonitrile"),
            Solvent::Dmf => t!("three_d.solvent.dmf"),
            Solvent::Dmso => t!("three_d.solvent.dmso"),
            Solvent::Water => t!("three_d.solvent.water"),
        }
    }

    /// The relative permittivity ε at 25 °C (1 for a vacuum).
    pub fn dielectric(self) -> f64 {
        match self {
            Solvent::Vacuum => 1.0,
            Solvent::Hexane => 1.88,
            Solvent::Toluene => 2.38,
            Solvent::DiethylEther => 4.33,
            Solvent::Chloroform => 4.81,
            Solvent::EthylAcetate => 6.02,
            Solvent::Thf => 7.58,
            Solvent::Dichloromethane => 8.93,
            Solvent::Acetone => 20.7,
            Solvent::Ethanol => 24.5,
            Solvent::Methanol => 32.7,
            Solvent::Acetonitrile => 37.5,
            Solvent::Dmf => 36.7,
            Solvent::Dmso => 46.7,
            Solvent::Water => 78.4,
        }
    }
}

/// How the charges are screened: by the solvent's ε, and whether that also grows with the
/// distance (ε·r, RDKit's distance-dependent dielectric, a common stand-in for the solvent
/// that gets between charges far apart). The default — a vacuum, ε a constant 1 — is MMFF as
/// it was parametrised. GAFF takes the constant ε only; UFF, MACE and AM1 ignore it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct Solvation {
    pub solvent: Solvent,
    /// ε·r rather than ε: each charge–charge term falls with the square of the distance.
    pub distance_dependent: bool,
}

impl Solvation {
    /// MMFF's own electrostatics: a vacuum, ε constant.
    pub fn is_vacuum(self) -> bool {
        self == Solvation::default()
    }

    /// The setting as it applies under `force_field`: itself under MMFF, the solvent's constant
    /// ε under GAFF, a vacuum under UFF, MACE and AM1 (which have no charges for a solvent to
    /// screen), so what was computed in effect is what is recorded and shown.
    pub fn under(self, force_field: ForceField) -> Solvation {
        if !force_field.has_charges() {
            return Solvation::default();
        }
        Solvation {
            distance_dependent: self.distance_dependent && force_field.has_distance_dielectric(),
            ..self
        }
    }

    /// The setting in English, for a file or an info row: "water (ε 78.4)", or with a
    /// distance-dependent dielectric "water (ε 78.4·r)".
    pub fn label(self) -> String {
        let r = if self.distance_dependent { "·r" } else { "" };
        format!("{} (ε {}{r})", self.solvent.id(), self.solvent.dielectric())
    }
}

/// A file format a 3D model can be exported to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Export3d {
    Mol,
    Sdf,
    Xyz,
    Pdb,
    Mol2,
}

impl Export3d {
    pub const ALL: [Export3d; 5] = [
        Export3d::Mol,
        Export3d::Sdf,
        Export3d::Xyz,
        Export3d::Pdb,
        Export3d::Mol2,
    ];

    /// The file extension.
    pub fn extension(self) -> &'static str {
        match self {
            Export3d::Mol => "mol",
            Export3d::Sdf => "sdf",
            Export3d::Xyz => "xyz",
            Export3d::Pdb => "pdb",
            Export3d::Mol2 => "mol2",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Export3d::Mol => "MDL Molfile",
            Export3d::Sdf => "SD File",
            Export3d::Xyz => "XYZ",
            Export3d::Pdb => "Protein Data Bank",
            Export3d::Mol2 => "Tripos MOL2",
        }
    }
}

/// One atom of a [`Model3d`].
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Atom3d {
    /// Element symbol ("C", "H", …).
    pub element: String,
    /// Position in ångström.
    pub pos: [f64; 3],
    /// Formal charge. This and what follows is written only when there is any, so the file of
    /// an ordinary structure is as it was before they were kept here; a model of an earlier
    /// version has them from its molfile ([`Model3d::complete_from`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub charge: i8,
    /// The mass number of an isotope (2 for deuterium), or 0 for the natural mix.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub isotope: u16,
    /// Unpaired electrons.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub radicals: u8,
}

fn is_zero<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// What a bond is besides its order. One a later version added reads as an ordinary bond (see
/// [`crate::serde_compat`]).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(remote = "Self")]
pub enum BondKind {
    #[default]
    Plain,
    /// A dative (coordination) bond, from the donor `begin` to the acceptor `end`.
    Dative,
    /// A contact a file gives that is no bond to the force fields.
    Zero,
    /// A double bond said to be of either geometry.
    Crossed,
}
crate::serde_compat::lenient_unit_enum!(BondKind);

/// One bond of a [`Model3d`], between indices into [`Model3d::atoms`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Bond3d {
    pub begin: usize,
    pub end: usize,
    /// 1–3; 5 marks an aromatic bond.
    pub order: u8,
    /// Apart from [`Bond3d::order`] (1 for a dative bond), and written only when not plain: an
    /// earlier version then reads the bond it always took it for.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub kind: BondKind,
}

/// A generated 3D structure, hydrogens included.
#[derive(Debug, Clone, PartialEq)]
pub struct Model3d {
    pub atoms: Vec<Atom3d>,
    pub bonds: Vec<Bond3d>,
    /// The force field the geometry was relaxed with, and its final energy (AM1's is the heat
    /// of formation).
    pub force_field: ForceField,
    pub energy: f64,
    /// The energy's unit (kcal/mol).
    pub energy_unit: String,
    /// The solvent the charges were screened by, for the geometry and the energy (always a
    /// vacuum under UFF, MACE and AM1, which have no charges to screen).
    pub solvation: Solvation,
    /// The molecular formula, hydrogens included (Hill order).
    pub formula: String,
    /// The structure's name, as a file gives it.
    pub name: String,
}

impl Model3d {
    /// How many of the atoms are hydrogens.
    pub fn hydrogen_count(&self) -> usize {
        self.atoms.iter().filter(|a| a.element == "H").count()
    }

    /// Distance in ångström between the atoms at indices `a` and `b`.
    pub fn distance(&self, a: usize, b: usize) -> f64 {
        let (p, q) = (self.atoms[a].pos, self.atoms[b].pos);
        ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// Nothing is drawn.
    Empty,
    /// Atom labels that are neither elements nor abbreviations the editor can expand.
    UnknownLabels(Vec<String>),
    /// Labels of fragments that hold themselves, directly or through others.
    NestedFragments(Vec<String>),
    /// A quadruple bond, which a molfile cannot express.
    QuadrupleBond,
    /// A multiple-group bracket (×n) that cannot be written out (its count no number, say).
    MultipleGroup,
    /// The structure handed to the force field could not be read.
    Unreadable,
    /// No usable 3D geometry came out, even after retrying.
    GenerationFailed,
    /// The force field cannot be set up for this structure (an atom it has no type for).
    ForceField(ForceField),
    /// MACE cannot be used, and why (no model file, say).
    Mace(String),
    /// The model could not be written in this format.
    ExportFailed(Export3d),
    /// The cancel flag was raised part-way.
    Cancelled,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Empty => f.write_str(t!("three_d.error.empty")),
            Error::UnknownLabels(labels) => f.write_str(&t!(
                "three_d.error.unknown_labels",
                labels = labels.join(t!("three_d.error.list_separator"))
            )),
            Error::NestedFragments(labels) => f.write_str(&t!(
                "three_d.error.nested_fragments",
                labels = labels.join(t!("three_d.error.list_separator"))
            )),
            Error::QuadrupleBond => f.write_str(t!("three_d.error.quadruple_bond")),
            Error::MultipleGroup => f.write_str(t!("three_d.error.multiple_group")),
            Error::Unreadable => f.write_str(t!("three_d.error.unreadable")),
            Error::GenerationFailed => f.write_str(t!("three_d.error.generation_failed")),
            Error::ForceField(ff) => {
                f.write_str(&t!("three_d.error.force_field", force_field = ff))
            }
            Error::Mace(why) => f.write_str(why),
            Error::ExportFailed(export) => f.write_str(&t!(
                "three_d.error.export_failed",
                format = export.description()
            )),
            Error::Cancelled => f.write_str(t!("three_d.job.cancelled")),
        }
    }
}

impl std::error::Error for Error {}

/// Generate a 3D model of `mol` relaxed under `force_field` in `solvation`. Slow on a large
/// structure (it is embedded and minimised): call it off the UI thread, as [`Job`] does.
pub fn generate(
    mol: &Molecule,
    config: &Config,
    force_field: ForceField,
    solvation: Solvation,
) -> Result<Model3d, Error> {
    let molfile = molfile::to_molfile(mol, config)?;
    generate_from_molfile(&molfile, force_field, solvation)
}

/// [`generate`] from a 2D molfile already made by [`molfile::to_molfile`].
pub fn generate_from_molfile(
    molfile: &str,
    force_field: ForceField,
    solvation: Solvation,
) -> Result<Model3d, Error> {
    generate_unless(molfile, force_field, solvation, None)
}

/// [`generate_from_molfile`], given up with [`Error::Cancelled`] once `cancel` is raised.
fn generate_unless(
    molfile: &str,
    force_field: ForceField,
    solvation: Solvation,
    cancel: Option<&AtomicBool>,
) -> Result<Model3d, Error> {
    with_uff_fallback(force_field, |ff| {
        engine::generate(molfile, ff, solvation, GENERATE_STEPS, cancel)
    })
}

/// `work` under `force_field`, or under UFF when `force_field` has no type for one of the
/// structure's atoms: MMFF94 and AM1 know no metal, UFF the whole periodic table, so a complex
/// is still built and relaxed. The model says which force field it was made with — and, as UFF
/// ignores the solvent, a model that fell back says it was made in a vacuum.
fn with_uff_fallback(
    force_field: ForceField,
    work: impl Fn(ForceField) -> Result<Model3d, Error>,
) -> Result<Model3d, Error> {
    match work(force_field) {
        Err(Error::ForceField(_)) if force_field != ForceField::Uff => work(ForceField::Uff),
        result => result,
    }
}

/// Minimise `model` further under `force_field` in `solvation`, which may differ from those it
/// was made with.
pub fn optimize(
    model: &Model3d,
    force_field: ForceField,
    solvation: Solvation,
) -> Result<Model3d, Error> {
    optimize_with(model, force_field, solvation, &[], &[])
}

/// [`optimize`] holding `constraints` (fixed atoms, restrained lengths, angles and dihedrals),
/// with the dihedral interactions `terms` in the energy minimised and reported.
pub fn optimize_with(
    model: &Model3d,
    force_field: ForceField,
    solvation: Solvation,
    constraints: &[Constraint],
    terms: &[PeriodicTorsion],
) -> Result<Model3d, Error> {
    optimize_unless(model, force_field, solvation, constraints, terms, None)
}

/// [`optimize_with`], given up with [`Error::Cancelled`] once `cancel` is raised.
fn optimize_unless(
    model: &Model3d,
    force_field: ForceField,
    solvation: Solvation,
    constraints: &[Constraint],
    terms: &[PeriodicTorsion],
    cancel: Option<&AtomicBool>,
) -> Result<Model3d, Error> {
    with_uff_fallback(force_field, |ff| {
        engine::optimize(
            model,
            ff,
            solvation,
            OPTIMIZE_STEPS,
            constraints,
            terms,
            cancel,
        )
    })
}

pub(crate) use convert::molblock;
/// The minimiser behind [`optimize_with`]: a relaxed scan minimises each point with it (see
/// `scan::energy`).
pub(crate) use convert::{perceived, read_molfile, sdf_record, structure};
pub(crate) use engine::{
    ENERGY_UNIT, Relaxed, SoftCoreStage, assemble, caveats, check, descend, field, field_for_job,
    formula, fragment_count, minimizer, model as checked_model, prepare, push_live, relax,
    restrained_builder, restraint_energy, soft_core, start_for,
};

#[cfg(test)]
pub(crate) use engine::iterations;

#[cfg(feature = "mace")]
pub use mace::{model_path as mace_model_path, set_model_path as set_mace_model_path};

#[cfg(test)]
pub(crate) use engine::tests::model_from_molfile;

/// The most minimiser iterations a restrained [`optimize_with`] takes.
pub const RESTRAINED_OPTIMIZE_STEPS: u32 = OPTIMIZE_STEPS * engine::RESTRAINED_BUDGET;

/// The single-point energy of `model`'s current geometry under `force_field` in `solvation` (kcal/mol). For the energy after a hand edit; slow-ish, so off the UI thread.
pub fn energy(
    model: &Model3d,
    force_field: ForceField,
    solvation: Solvation,
) -> Result<f64, Error> {
    energy_with(model, force_field, solvation, &[])
}

/// [`energy`] with the dihedral interactions `terms` (see [`PeriodicTorsion`]) in it: the
/// energy the 3D view shows of an edited model.
pub fn energy_with(
    model: &Model3d,
    force_field: ForceField,
    solvation: Solvation,
    terms: &[PeriodicTorsion],
) -> Result<f64, Error> {
    engine::energy(model, force_field, solvation, terms)
}

/// `model` as the text of a file in `format`.
pub fn export(model: &Model3d, format: Export3d) -> Result<String, Error> {
    engine::export(model, format)
}

/// `model` with its `segments` as the text of a file in `format`: a PDB file writes each
/// segment's atoms in its residue (name, number, chain), a MOL2 file makes each segment a
/// substructure; the other formats have no residues and are written as [`export`] writes them.
/// Without segments (or with segments of another model) it is [`export`]'s text.
pub fn export_with(
    model: &Model3d,
    format: Export3d,
    segments: &Segments,
) -> Result<String, Error> {
    let text = export(model, format)?;
    if segments.is_empty() || !segments.fits(model.atoms.len()) {
        return Ok(text);
    }
    Ok(match format {
        Export3d::Pdb => segments::pdb_with_residues(&text, segments),
        Export3d::Mol2 => {
            let bonds: Vec<(usize, usize)> = model.bonds.iter().map(|b| (b.begin, b.end)).collect();
            segments::mol2_with_residues(&text, segments, &bonds)
        }
        Export3d::Mol | Export3d::Sdf | Export3d::Xyz => text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cancelled job is not one the force field failed for: UFF does not take over.
    #[test]
    fn a_cancelled_job_does_not_fall_back_to_uff() {
        let raised = AtomicBool::new(true);
        let vacuum = Solvation::default();
        let drawn = include_str!("../../tests/data/drawn/ethanol.mol");
        let model = generate_from_molfile(drawn, ForceField::Uff, vacuum).unwrap();
        for ff in ForceField::ALL {
            if ff == ForceField::Mace {
                continue;
            }
            let made = generate_unless(drawn, ff, vacuum, Some(&raised));
            assert_eq!(made, Err(Error::Cancelled), "{ff}");
            let relaxed = optimize_unless(&model, ff, vacuum, &[], &[], Some(&raised));
            assert_eq!(relaxed, Err(Error::Cancelled), "{ff}");
        }
        let tried = std::cell::RefCell::new(Vec::new());
        let outcome = with_uff_fallback(ForceField::Am1, |ff| {
            tried.borrow_mut().push(ff);
            Err(Error::Cancelled)
        });
        assert_eq!(outcome, Err(Error::Cancelled));
        assert_eq!(*tried.borrow(), [ForceField::Am1]);
    }

    #[test]
    fn a_solvent_applies_as_far_as_the_force_field_has_charges() {
        let set = Solvation {
            solvent: Solvent::Water,
            distance_dependent: true,
        };
        assert_eq!(set.under(ForceField::Mmff94), set);
        let constant = Solvation {
            distance_dependent: false,
            ..set
        };
        assert_eq!(set.under(ForceField::Gaff), constant);
        assert_eq!(set.under(ForceField::Gaff2), constant);
        assert!(set.under(ForceField::Uff).is_vacuum());
        assert!(set.under(ForceField::Mace).is_vacuum());
        assert!(set.under(ForceField::Am1).is_vacuum());
    }

    /// AM1 is among the choices and saved by name; a name this version does not know (as AM1's is
    /// to an older one) reads as the default.
    #[test]
    fn am1_is_offered_and_saved_by_name() {
        assert!(ForceField::offered().any(|ff| ff == ForceField::Am1));
        for ff in ForceField::ALL {
            let json = serde_json::to_string(&ff).unwrap();
            assert_eq!(serde_json::from_str::<ForceField>(&json).unwrap(), ff);
        }
        assert_eq!(serde_json::to_string(&ForceField::Am1).unwrap(), "\"Am1\"");
        let unknown = serde_json::from_str::<ForceField>("\"Pm9\"").unwrap();
        assert_eq!(unknown, ForceField::default());
    }

    /// With a model file (named in `OPEN_DRAW_MACE_MODEL`; skipped without one), MACE makes a
    /// model whose energy a single point gives again, and an element it lacks gives way to UFF.
    #[cfg(feature = "mace")]
    #[test]
    fn mace_generates_and_optimises() {
        if std::env::var_os("OPEN_DRAW_MACE_MODEL").is_none() {
            eprintln!("no MACE model: skipped");
            return;
        }
        assert!(ForceField::offered().any(|ff| ff == ForceField::Mace));
        let vacuum = Solvation::default();
        let butane = include_str!("../../tests/data/drawn/butane.mol");
        let made = generate_from_molfile(butane, ForceField::Mace, vacuum).expect("generated");
        assert_eq!(made.force_field, ForceField::Mace);
        let again = energy(&made, ForceField::Mace, vacuum).expect("energy");
        // The molfile rounds the coordinates.
        assert!(
            (again - made.energy).abs() < 0.1,
            "{again} vs {}",
            made.energy
        );
        let better = optimize(&made, ForceField::Mace, vacuum).expect("optimised");
        assert!(better.energy <= made.energy + 0.1);

        let salt = include_str!("../../tests/data/optimize/sodium_acetate_uff.mol");
        let salt = model_from_molfile(salt, ForceField::Uff);
        let relaxed = optimize(&salt, ForceField::Mace, vacuum).expect("optimised");
        assert_eq!(relaxed.force_field, ForceField::Uff);
    }

    /// A model saved under MACE opens in a build without it, which says why it cannot go on
    /// rather than quietly using another force field.
    #[cfg(not(feature = "mace"))]
    #[test]
    fn mace_says_so_where_it_is_not_built_in() {
        assert!(!ForceField::offered().any(|ff| ff == ForceField::Mace));
        let generated = generate_from_molfile(
            include_str!("../../tests/data/drawn/ethanol.mol"),
            ForceField::Mace,
            Solvation::default(),
        );
        assert!(matches!(generated, Err(Error::Mace(_))), "{generated:?}");
    }
}
