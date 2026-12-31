//! The molecular mechanics behind [`super`]: building, minimising and writing models with
//! molecule_optimizer_rs (UFF and MMFF94/94s ported from RDKit, GAFF and GAFF2 with AM1-BCC
//! charges, MACE in builds that have it, ETKDG for the 3D build), or by the semi-empirical AM1.
//!
//! Every call here takes a while on a large structure, so it belongs on a background thread
//! (see [`super::job`]).

use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use molecule_optimizer_rs::calc::assembly::geometric_schedule;
use molecule_optimizer_rs::calc::{self, OptimizeOptions};
use molecule_optimizer_rs::distgeom::EmbedParams;
use molecule_optimizer_rs::ff::custom::{CustomTorsion, Globals, PreparedTerm, WithCustomTerms};
use molecule_optimizer_rs::ff::gaff::{GaffBuilder, GaffVariant};
use molecule_optimizer_rs::ff::mmff::{DielectricModel, MmffBuilder, MmffVariant};
use molecule_optimizer_rs::ff::softcore::{SoftCoreBuilder, SoftCoreParams};
use molecule_optimizer_rs::ff::uff::UffBuilder;
use molecule_optimizer_rs::ff::{self, ForceField as Field, ForceFieldBuilder, WarningKind};
use molecule_optimizer_rs::io::{self, Format};
use molecule_optimizer_rs::mopac::Am1Builder;
use molecule_optimizer_rs::optim::{self, IterationInfo, MinimizeOptions, MinimizeStatus};
use molecule_optimizer_rs::{BondOrder, Molecule};

use super::push::{Params as PushParams, Targets};
use super::{
    Atom3d, Bond3d, Constraint, Error, Export3d, ForceField, Model3d, PeriodicTorsion, Solvation,
    charges, mace,
};

/// The embedding seeds tried in turn until one gives a usable model.
pub(super) const SEEDS: [i32; 3] = [42, 7, 1234];

/// Two atoms closer than this (Å) mean the build failed; the shortest real bond, H–H, is 0.74.
const MIN_DISTANCE: f64 = 0.5;

/// How many times its `steps` a freshly built model may take to relax: an embedded structure
/// starts further from its minimum than one the user already relaxed.
const GENERATE_BUDGET: u32 = 8;

/// How many times its `steps` a restrained Optimize (or a relaxed scan's point) may take: the
/// structure first has to be pulled to the restrained values.
pub(crate) const RESTRAINED_BUDGET: u32 = 2;

/// The restraints' stiffness: kcal/mol/Å² for a distance (½·k·Δ²), kcal/mol/deg² for an angle
/// or a dihedral (k·Δ²) — what the library's own scans use. A restrained distance then ends
/// within a few thousandths of an ångström of its value, an angle within a few hundredths of a
/// degree.
const DISTANCE_FORCE: f64 = 1.0e4;
const ANGLE_FORCE: f64 = 1.0e3;

/// Non-bonded terms over every pair of atoms, wherever they start: a scan moves molecules
/// that begin far apart up against each other, and a salt's ions interact.
const NO_CUTOFF: f64 = 1.0e9;

/// A molfile as a molecule the force fields can type (rings, aromaticity, hybridisation
/// perceived). Hydrogens the molfile leaves implicit stay implicit.
pub(crate) fn read(molfile: &str) -> Result<Molecule, Error> {
    io::read_molfile(molfile).map_err(|_| Error::Unreadable)
}

/// MMFF94 or MMFF94s as the app sets them up: no cutoff, the molecules' interactions on, the
/// charges screened by `solvation`'s dielectric. A vacuum leaves MMFF's own (ε a constant 1).
fn mmff_builder(variant: MmffVariant, solvation: Solvation) -> MmffBuilder {
    MmffBuilder {
        variant,
        nonbonded_thresh: NO_CUTOFF,
        ignore_interfrag_interactions: false,
        dielectric_constant: solvation.solvent.dielectric(),
        dielectric_model: if solvation.distance_dependent {
            DielectricModel::Distance
        } else {
            DielectricModel::Constant
        },
    }
}

/// `field`, unless a type or parameter was missing for it. The library leaves such atoms and
/// terms out and only says so: a metal under MMFF would neither hold its ligands nor push
/// anything away. The app refuses instead, and UFF takes over (`with_uff_fallback`).
fn complete<F: Field>(field: F) -> molecule_optimizer_rs::Result<F> {
    let missing: Vec<String> = field
        .warnings()
        .iter()
        .filter(|w| w.kind != WarningKind::Note)
        .map(ToString::to_string)
        .collect();
    if missing.is_empty() {
        Ok(field)
    } else {
        Err(molecule_optimizer_rs::Error::MissingParameters(
            missing.join("; "),
        ))
    }
}

/// MMFF that refuses a structure it lacks a type or parameter for (see [`complete`]).
struct CompleteMmff(MmffBuilder);

impl ForceFieldBuilder for CompleteMmff {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn build(
        &self,
        mol: &Molecule,
        constraints: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<ff::ContribForceField> {
        complete(self.0.build(mol, constraints)?)
    }

    fn build_dyn(
        &self,
        mol: &Molecule,
        constraints: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<Box<dyn Field>> {
        complete(self.0.build_dyn(mol, constraints)?)
    }
}

/// UFF as the app sets it up (see [`mmff_builder`]).
fn uff_builder() -> UffBuilder {
    UffBuilder {
        vdw_thresh: NO_CUTOFF,
        ignore_interfrag_interactions: false,
    }
}

/// The MMFF variant `force_field` is, or `None` for another.
fn mmff_variant(force_field: ForceField) -> Option<MmffVariant> {
    match force_field {
        ForceField::Mmff94 => Some(MmffVariant::Mmff94),
        ForceField::Mmff94s => Some(MmffVariant::Mmff94s),
        ForceField::Uff
        | ForceField::Gaff
        | ForceField::Gaff2
        | ForceField::Mace
        | ForceField::Am1 => None,
    }
}

/// The GAFF parameter set `force_field` is, or `None` for another.
fn gaff_variant(force_field: ForceField) -> Option<GaffVariant> {
    match force_field {
        ForceField::Gaff => Some(GaffVariant::Gaff),
        ForceField::Gaff2 => Some(GaffVariant::Gaff2),
        ForceField::Mmff94
        | ForceField::Mmff94s
        | ForceField::Uff
        | ForceField::Mace
        | ForceField::Am1 => None,
    }
}

/// GAFF or GAFF2 with AM1-BCC charges ([`charges`]), the charges screened by `dielectric`. It
/// refuses a structure it lacks a type or parameter for, rather than leave the term out.
struct ChargedGaff {
    variant: GaffVariant,
    dielectric: f64,
}

impl ChargedGaff {
    fn uncharged(&self) -> GaffBuilder {
        GaffBuilder {
            dielectric_constant: self.dielectric,
            strict: true,
            ..GaffBuilder::new(self.variant)
        }
    }

    fn charged(&self, mol: &Molecule) -> molecule_optimizer_rs::Result<GaffBuilder> {
        let charges = charges::of(mol, None).ok().flatten().ok_or_else(|| {
            molecule_optimizer_rs::Error::MissingParameters("no AM1-BCC charges".into())
        })?;
        Ok(self.uncharged().with_charges(charges))
    }
}

impl ForceFieldBuilder for ChargedGaff {
    fn name(&self) -> &str {
        self.variant.name()
    }

    fn build(
        &self,
        mol: &Molecule,
        constraints: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<ff::ContribForceField> {
        self.charged(mol)?.build(mol, constraints)
    }

    fn build_dyn(
        &self,
        mol: &Molecule,
        constraints: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<Box<dyn Field>> {
        self.charged(mol)?.build_dyn(mol, constraints)
    }
}

/// What to know about `force_field` before trusting its energies of the structure in `molfile`,
/// in the UI's language: atoms UFF has no type for even so (see [`TypedUff`]), which are left
/// out, and what GAFF is not made for. Nothing where the force field cannot be used at all, which
/// is said when it is tried. Quick: no charges are computed.
pub(crate) fn caveats(molfile: &str, force_field: ForceField) -> Vec<String> {
    let Ok(mol) = read(molfile) else {
        return Vec::new();
    };
    if force_field == ForceField::Uff {
        let typed = TypedUff::typed(&mol);
        let mut left_out: Vec<&str> = (0..typed.num_atoms())
            .filter(|&i| !TypedUff::knows(&typed, i))
            .map(|i| typed.atom(i).symbol())
            .collect();
        left_out.sort_unstable();
        left_out.dedup();
        if left_out.is_empty() {
            return Vec::new();
        }
        return vec![t!(
            "three_d.caveat.left_out",
            force_field = force_field,
            elements = left_out.join(t!("three_d.error.list_separator"))
        )];
    }
    let Some(variant) = gaff_variant(force_field) else {
        return Vec::new();
    };
    let gaff = ChargedGaff {
        variant,
        dielectric: 1.0,
    };
    // Any charges: without, the library remarks on that too.
    let zeros = vec![0.0; mol.num_atoms()];
    let Ok(assigned) = gaff.uncharged().with_charges(zeros).assign(&mol) else {
        return Vec::new();
    };
    if !assigned.is_complete() {
        return Vec::new();
    }
    let water = assigned.types.iter().any(|t| t == "ow");
    // The library's other remark is on conjugated systems, once for each bond.
    let conjugated = assigned.warnings.iter().any(|w| !w.starts_with("water "));
    [
        water.then(|| t!("three_d.caveat.gaff_water", force_field = force_field)),
        conjugated.then(|| t!("three_d.caveat.gaff_conjugated", force_field = force_field)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Have what `force_field` needs beyond its tables ready for `mol`: GAFF's charges (slow the
/// first time a molecule is met), MACE's model; and refuse what AM1 would take wrongly. `false`
/// when `cancel` was raised meanwhile.
pub(crate) fn prepare(
    mol: &Molecule,
    force_field: ForceField,
    cancel: Option<&AtomicBool>,
) -> Result<bool, Error> {
    if gaff_variant(force_field).is_some() {
        check(mol, force_field)?;
        return charges::of(mol, cancel)
            .map(|charges| charges.is_some())
            .map_err(|_| Error::ForceField(force_field));
    }
    if force_field == ForceField::Mace {
        mace::load()?;
    }
    if force_field == ForceField::Am1 && !charges::closed_shells(mol) {
        return Err(Error::ForceField(force_field));
    }
    Ok(true)
}

/// Whether `force_field` can be set up for `mol`, told quickly enough for the UI thread: a
/// GAFF's charges are not computed, MACE's model is not read and AM1's electrons are not solved
/// for, so each may still fail.
pub(crate) fn check(mol: &Molecule, force_field: ForceField) -> Result<(), Error> {
    let failed = Error::ForceField(force_field);
    match (gaff_variant(force_field), force_field) {
        (Some(variant), _) => {
            let complete = ChargedGaff {
                variant,
                dielectric: 1.0,
            }
            .uncharged()
            .assign(mol)
            .is_ok_and(|a| a.is_complete());
            if complete && charges::check(mol).is_ok() {
                Ok(())
            } else {
                Err(failed)
            }
        }
        (None, ForceField::Mace) => mace::check(),
        (None, _) => field(mol, force_field, Solvation::default(), &[], &[]).map(|_| ()),
    }
}

/// [`field`] for a job set up on the UI thread: [`check`]ed now, and set up at its first use
/// when that is slow. It is to be used once (see [`Field::num_points`]) before several threads
/// share it, or each sets it up; one that fails then gives NaN energies.
pub(crate) fn field_for_job(
    mol: &Molecule,
    force_field: ForceField,
    solvation: Solvation,
    constraints: &[Constraint],
    terms: &[PeriodicTorsion],
) -> Result<Box<dyn Field>, Error> {
    if gaff_variant(force_field).is_none() && force_field != ForceField::Mace {
        return field(mol, force_field, solvation, constraints, terms);
    }
    check(mol, force_field)?;
    let (atoms, constraints, terms) = (mol.num_atoms(), constraints.to_vec(), terms.to_vec());
    let mol = mol.clone();
    Ok(Box::new(Deferred {
        atoms,
        set_up: Box::new(move || field(&mol, force_field, solvation, &constraints, &terms).ok()),
        field: OnceLock::new(),
    }))
}

/// A force field set up at its first use (see [`field_for_job`]).
struct Deferred {
    atoms: usize,
    set_up: Box<dyn Fn() -> Option<Box<dyn Field>> + Send + Sync>,
    field: OnceLock<Option<Box<dyn Field>>>,
}

impl Deferred {
    fn get(&self) -> Option<&dyn Field> {
        if self.field.get().is_none() {
            // Not `get_or_init`: the set-up runs on rayon's threads, and one waiting for it
            // there could be asked for this very field.
            let _ = self.field.set((self.set_up)());
        }
        self.field.get()?.as_deref()
    }
}

impl Field for Deferred {
    fn num_points(&self) -> usize {
        self.atoms
    }

    fn energy(&self, pos: &[f64]) -> f64 {
        self.get().map_or(f64::NAN, |f| f.energy(pos))
    }

    fn energy_grad(&self, pos: &[f64], grad: &mut [f64]) -> f64 {
        match self.get() {
            Some(f) => f.energy_grad(pos, grad),
            None => {
                grad.fill(0.0);
                f64::NAN
            }
        }
    }

    fn fixed_points(&self) -> &[usize] {
        self.get().map_or(&[], |f| f.fixed_points())
    }

    fn on_accepted_step(&self, pos: &[f64]) {
        if let Some(f) = self.get() {
            f.on_accepted_step(pos);
        }
    }

    fn max_point_step(&self) -> Option<f64> {
        self.get().and_then(|f| f.max_point_step())
    }
}

/// Whether the cancel flag, if there is one, has been raised.
pub(super) fn raised(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}

/// The library's builder for `force_field` in `solvation`, as far as it applies to it (see
/// [`Solvation::under`]).
fn builder(force_field: ForceField, solvation: Solvation) -> Box<dyn ForceFieldBuilder> {
    if let Some(variant) = mmff_variant(force_field) {
        Box::new(CompleteMmff(mmff_builder(variant, solvation)))
    } else if let Some(variant) = gaff_variant(force_field) {
        Box::new(ChargedGaff {
            variant,
            dielectric: solvation.solvent.dielectric(),
        })
    } else if force_field == ForceField::Mace {
        Box::new(mace::Mace)
    } else if force_field == ForceField::Am1 {
        Box::new(Am1Builder::default())
    } else {
        Box::new(TypedUff(uff_builder()))
    }
}

/// UFF that types every atom it has a type for. UFF reads an atom's type off its perceived
/// shape, which for a metal depends on how its bonds and charge were drawn: an iron drawn
/// neutral with six ligands, or with its arrows pointing out, comes out of no known shape, and
/// UFF quietly leaves such an atom out of every term — the metal then flies off its ligands.
/// Such an atom is given the shape its number of bonds suggests instead (six: octahedral,
/// `Fe6+2`), or failing that any shape UFF has a type of the element for.
struct TypedUff(UffBuilder);

impl TypedUff {
    /// Whether UFF has a type for atom `i` of `mol` as it is.
    fn knows(mol: &Molecule, i: usize) -> bool {
        use molecule_optimizer_rs::ff::uff::{atom_label, params::params};
        params(&atom_label(mol, i)).is_some()
    }

    fn typed<'m>(mol: &'m Molecule) -> std::borrow::Cow<'m, Molecule> {
        use molecule_optimizer_rs::core::Hybridization as H;
        let untyped: Vec<usize> = (0..mol.num_atoms())
            .filter(|&i| !Self::knows(mol, i))
            .collect();
        if untyped.is_empty() {
            return std::borrow::Cow::Borrowed(mol);
        }
        let mut typed = mol.clone();
        for i in untyped {
            let by_degree: &[H] = match typed.total_degree(i) {
                6.. => &[H::SP3D2],
                5 => &[H::SP3D],
                4 => &[H::SP3, H::SP2D],
                3 => &[H::SP2, H::SP3],
                2 => &[H::SP, H::SP3],
                _ => &[H::SP, H::S],
            };
            let any = [H::SP3D2, H::SP3, H::SP2D, H::SP3D, H::SP2, H::SP, H::S];
            let original = typed.atom(i).hybridization;
            let found = by_degree.iter().chain(&any).any(|&h| {
                typed.atom_mut(i).hybridization = h;
                Self::knows(&typed, i)
            });
            if !found {
                typed.atom_mut(i).hybridization = original;
            }
        }
        std::borrow::Cow::Owned(typed)
    }
}

impl ForceFieldBuilder for TypedUff {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn build(
        &self,
        mol: &Molecule,
        constraints: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<ff::ContribForceField> {
        self.0.build(&Self::typed(mol), constraints)
    }

    fn build_dyn(
        &self,
        mol: &Molecule,
        constraints: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<Box<dyn Field>> {
        self.0.build_dyn(&Self::typed(mol), constraints)
    }
}

/// The name of the dihedral interactions' term: `Custom:dihedral_interaction` in a force
/// field's energy breakdown.
const TORSION_TERM: &str = "dihedral_interaction";

/// The energy of one dihedral interaction ([`PeriodicTorsion`]) in the library's expression
/// language: `phi` (the dihedral, radians, in the sign convention of [`super::geom::dihedral`])
/// is the term's variable, V (kcal/mol), n and δ (radians) its parameters.
const TORSION_ENERGY: &str = "0.5*V*(1 + cos(n*phi - delta))";

/// The dihedral interactions `terms` that fit a structure of `atoms` atoms as one of the
/// library's custom torsion terms, or `None` when none does.
fn torsion_term(terms: &[PeriodicTorsion], atoms: usize) -> Option<CustomTorsion> {
    let mut term = CustomTorsion::new(TORSION_TERM, TORSION_ENERGY, &["V", "n", "delta"]);
    for t in terms.iter().filter(|t| t.is_valid_for(atoms)) {
        term.add_term(
            t.atoms,
            &[t.barrier, f64::from(t.periodicity), t.phase.to_radians()],
        );
    }
    (!term.terms.is_empty()).then_some(term)
}

/// [`torsion_term`] compiled: the expression is fixed, so it always compiles (a test makes
/// sure).
fn prepared_torsion_term(
    terms: &[PeriodicTorsion],
    atoms: usize,
    globals: &Globals,
) -> Option<PreparedTerm> {
    let term = torsion_term(terms, atoms)?;
    Some(PreparedTerm::new(term.into(), globals).expect("the dihedral interaction compiles"))
}

/// `inner` with the dihedral interactions `terms` (those that fit a structure of `atoms` atoms)
/// added to every force field it builds — through [`WithCustomTerms`], whose fields add the
/// terms' energy and gradient to the force field's. `inner` itself without any.
fn with_torsion_terms(
    inner: Arc<dyn ForceFieldBuilder>,
    terms: &[PeriodicTorsion],
    atoms: usize,
) -> Arc<dyn ForceFieldBuilder> {
    let Some(term) = torsion_term(terms, atoms) else {
        return inner;
    };
    let with = WithCustomTerms::new(inner)
        .with(term)
        .expect("the dihedral interaction compiles");
    Arc::new(with)
}

/// The library's builder for `force_field` in `solvation` with the dihedral interactions
/// `terms` of a structure of `atoms` atoms in every force field it builds: what every
/// minimisation and energy of a model goes through, so the interactions are always in them.
fn model_builder(
    force_field: ForceField,
    solvation: Solvation,
    terms: &[PeriodicTorsion],
    atoms: usize,
) -> Arc<dyn ForceFieldBuilder> {
    with_torsion_terms(Arc::from(builder(force_field, solvation)), terms, atoms)
}

/// The library's builder for `force_field` with the dihedral interactions `terms`, shareable
/// across threads, whose every force field also holds `constraints`: what a conformer search
/// (see `crate::conformer`) minimises every conformer with, so its energies are the app's. A
/// conformer search builds its one field itself, without restraints, so they ride in on the
/// builder.
pub(crate) fn restrained_builder(
    force_field: ForceField,
    solvation: Solvation,
    constraints: &[Constraint],
    terms: &[PeriodicTorsion],
    atoms: usize,
) -> Arc<dyn ForceFieldBuilder> {
    let inner = model_builder(force_field, solvation, terms, atoms);
    let held = restraints(constraints, atoms);
    if held.is_empty() {
        return inner;
    }
    Arc::new(Restrained { inner, held })
}

/// A builder adding `held` to the restraints it is asked for (see [`restrained_builder`]).
struct Restrained {
    inner: Arc<dyn ForceFieldBuilder>,
    held: Vec<ff::Constraint>,
}

impl Restrained {
    fn with(&self, constraints: &[ff::Constraint]) -> Vec<ff::Constraint> {
        self.held.iter().chain(constraints).cloned().collect()
    }
}

impl ForceFieldBuilder for Restrained {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn build(
        &self,
        mol: &Molecule,
        constraints: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<ff::ContribForceField> {
        self.inner.build(mol, &self.with(constraints))
    }

    fn build_dyn(
        &self,
        mol: &Molecule,
        constraints: &[ff::Constraint],
    ) -> molecule_optimizer_rs::Result<Box<dyn Field>> {
        self.inner.build_dyn(mol, &self.with(constraints))
    }
}

/// The restraints' own penalty (kcal/mol) at `coords` of `mol`: what a minimisation under
/// [`restrained_builder`] adds to the molecule's energy. The dihedral interactions are not
/// part of it: they are the molecule's own.
pub(crate) fn restraint_energy(
    mol: &Molecule,
    constraints: &[Constraint],
    coords: &[[f64; 3]],
) -> f64 {
    let held = restraints(constraints, mol.num_atoms());
    if held.is_empty() || coords.len() != mol.num_atoms() {
        return 0.0;
    }
    let mut penalty = ff::ContribForceField::new(mol.num_atoms(), 3);
    penalty.add_constraints(&mol.coords, &held);
    let flat: Vec<f64> = coords.iter().flatten().copied().collect();
    penalty.energy(&flat)
}

/// `force_field` in `solvation` set up for `mol` with the dihedral interactions `terms`,
/// holding `constraints`, or [`Error::ForceField`] when it has no type or parameter for one of
/// its atoms.
pub(crate) fn field(
    mol: &Molecule,
    force_field: ForceField,
    solvation: Solvation,
    constraints: &[Constraint],
    terms: &[PeriodicTorsion],
) -> Result<Box<dyn Field>, Error> {
    prepare(mol, force_field, None)?;
    model_builder(force_field, solvation, terms, mol.num_atoms())
        .build_dyn(mol, &restraints(constraints, mol.num_atoms()))
        .map_err(|_| Error::ForceField(force_field))
}

/// The app's constraints as the library's restraints, those that do not fit the molecule left
/// out.
fn restraints(constraints: &[Constraint], atoms: usize) -> Vec<ff::Constraint> {
    constraints
        .iter()
        .filter(|c| c.is_valid_for(atoms))
        .map(|c| match *c {
            Constraint::Fix(i) => ff::Constraint::Fixed { i },
            Constraint::Distance([i, j], length) => {
                ff::Constraint::distance(i, j, length, DISTANCE_FORCE)
            }
            Constraint::Angle([i, j, k], degrees) => {
                ff::Constraint::angle(i, j, k, degrees, ANGLE_FORCE)
            }
            Constraint::Torsion([i, j, k, l], degrees) => {
                ff::Constraint::dihedral(i, j, k, l, degrees, ANGLE_FORCE)
            }
        })
        .collect()
}

/// The library's minimiser for `force_field`, for at most `max_iters` iterations: BFGS as RDKit
/// runs it, and for AM1 MOPAC's eigenvector following, which takes far fewer evaluations and
/// keeps its steps short enough for the electrons to be solved for.
pub(crate) fn minimizer(force_field: ForceField, max_iters: usize) -> MinimizeOptions {
    let options = if force_field == ForceField::Am1 {
        MinimizeOptions::mopac()
    } else {
        MinimizeOptions::default()
    };
    MinimizeOptions {
        max_iters,
        ..options
    }
}

/// How a minimisation ended (see [`relax`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Relaxed {
    /// The geometry reached, the molecule's own energy there (the restraints' penalty left
    /// out, the dihedral interactions in), and whether it is a minimum: the minimiser converged before the steps ran out.
    Done {
        coords: Vec<[f64; 3]>,
        energy: f64,
        converged: bool,
    },
    /// The cancel flag was raised part-way.
    Cancelled,
}

/// A restart that lowers the minimised energy (restraints included) by less than this
/// (kcal/mol) finds the minimum reached (see [`relax`]).
const SETTLED_ENERGY: f64 = 1.0e-4;

/// A minimiser run whose energy (restraints included) has not dropped by [`SETTLED_ENERGY`]
/// for this many iterations has stalled (see [`relax`]).
const STALL_ITERATIONS: usize = 200;

/// Watches one minimiser run's energy for a stall: [`STALL_ITERATIONS`] iterations without a
/// drop of [`SETTLED_ENERGY`].
#[derive(Debug, Default)]
struct StallWatch {
    /// The energy and iteration of the last drop of [`SETTLED_ENERGY`] or more.
    mark: Option<(f64, usize)>,
}

impl StallWatch {
    /// Take in the energy at `iteration`; whether the run has stalled.
    fn stalled(&mut self, iteration: usize, energy: f64) -> bool {
        match self.mark {
            Some((at, since)) if energy > at - SETTLED_ENERGY => {
                iteration.saturating_sub(since) >= STALL_ITERATIONS
            }
            _ => {
                self.mark = Some((energy, iteration));
                false
            }
        }
    }
}

/// Minimise `mol` from `coords` under `force_field` in `solvation` with the dihedral
/// interactions `terms`, holding `constraints`, for at most `steps` iterations of its
/// [`minimizer`] in all, looking at `cancel` (if any) after every one.
///
/// BFGS stops on RDKit's convergence test, which scales the gradient by the energy and the
/// coordinates: on a large, restrained structure it can stop on a slope that still leads half
/// a kcal/mol lower. So a run that converged is restarted from where it stopped (with a fresh
/// Hessian), and the minimisation is converged once a restart no longer lowers the energy by
/// [`SETTLED_ENERGY`].
///
/// Near a stiffly restrained minimum BFGS can also creep on without ever meeting that test:
/// the gradient there is mostly rounding, and whether it passes depends on the platform's
/// arithmetic (one 0° point of a relaxed dihedral scan spent all its 5000 iterations at its
/// minimum on aarch64 macOS and converged on x86-64). So a run that has not lowered the energy
/// by [`SETTLED_ENERGY`] for [`STALL_ITERATIONS`] iterations is stopped and treated as one
/// that converged: restarted, and settled when the restart does not lower the energy either.
///
/// AM1's minimiser stops on the gradient itself, so its restart ends where it starts. It can
/// also give up, its steps cut to nothing: then it is restarted too, but where the restart gets
/// no lower the structure is not called a minimum.
#[allow(clippy::too_many_arguments)]
pub(crate) fn relax(
    mol: &Molecule,
    coords: &[[f64; 3]],
    force_field: ForceField,
    solvation: Solvation,
    constraints: &[Constraint],
    terms: &[PeriodicTorsion],
    steps: u32,
    cancel: Option<&AtomicBool>,
) -> Result<Relaxed, Error> {
    if !prepare(mol, force_field, cancel)? {
        return Ok(Relaxed::Cancelled);
    }
    let builder = model_builder(force_field, solvation, terms, mol.num_atoms());
    let constraints = restraints(constraints, mol.num_atoms());
    let failed = || Error::ForceField(force_field);
    let mut left = steps.max(1) as usize;
    let mut at = coords.to_vec();
    let mut before = f64::INFINITY;
    loop {
        // The first iteration can be a long time coming (AM1).
        if raised(cancel) {
            return Ok(Relaxed::Cancelled);
        }
        let mut stall = StallWatch::default();
        let mut stalled = false;
        let mut watch = |info: &IterationInfo<'_>| {
            #[cfg(test)]
            iterations::note();
            if raised(cancel) {
                ControlFlow::Break(())
            } else if stall.stalled(info.iteration, info.energy) {
                stalled = true;
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let options = OptimizeOptions {
            minimize: minimizer(force_field, left),
            constraints: constraints.clone(),
        };
        let done =
            calc::optimize::optimize_coords(mol, &at, builder.as_ref(), &options, &mut watch)
                .map_err(|_| failed())?;
        if done.status == MinimizeStatus::Cancelled && !stalled {
            return Ok(Relaxed::Cancelled);
        }
        if !done.ff_energy.is_finite() {
            return Err(failed());
        }
        at = done.coords;
        let converged = stalled || done.status == MinimizeStatus::Converged;
        let gave_up = force_field == ForceField::Am1 && !converged && done.iterations < left;
        left = left.saturating_sub(done.iterations.max(1));
        let settled = (converged || gave_up) && before - done.energy < SETTLED_ENERGY;
        before = done.energy;
        if settled || !(converged || gave_up) || left == 0 {
            return Ok(Relaxed::Done {
                coords: at,
                energy: done.ff_energy,
                converged: settled && converged,
            });
        }
    }
}

/// What a test does at each iteration of this thread's [`relax`], such as to raise its cancel
/// flag at a given one.
#[cfg(test)]
pub(crate) mod iterations {
    use std::cell::RefCell;

    type Hook = Box<dyn FnMut()>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    pub(super) fn note() {
        HOOK.with_borrow_mut(|hook| {
            if let Some(hook) = hook {
                hook();
            }
        });
    }

    /// Run `f`, calling `hook` at each iteration, before the cancel flag is looked at.
    pub(crate) fn watched<R>(hook: impl FnMut() + 'static, f: impl FnOnce() -> R) -> R {
        HOOK.set(Some(Box::new(hook)));
        let result = f();
        HOOK.set(None);
        result
    }
}

/// `coords` of `mol` relaxed for at most `steps` iterations by molecular mechanics (MMFF94, or
/// UFF where that has no type for an atom), holding `constraints`. `None` when neither can, or
/// `cancel` was raised.
pub(super) fn relax_roughly(
    mol: &Molecule,
    coords: &[[f64; 3]],
    constraints: &[Constraint],
    steps: u32,
    cancel: Option<&AtomicBool>,
) -> Option<Vec<[f64; 3]>> {
    let vacuum = Solvation::default();
    [ForceField::Mmff94, ForceField::Uff]
        .into_iter()
        .find_map(
            |ff| match relax(mol, coords, ff, vacuum, constraints, &[], steps, cancel) {
                Ok(Relaxed::Done { coords, .. }) => Some(coords),
                _ => None,
            },
        )
}

/// Where a minimisation of `mol` under `force_field` starts from, given a geometry made up
/// (embedded, or its bonds turned at random): `coords` themselves, but for AM1 relaxed roughly
/// first. A force field pushes atoms put on top of each other apart again; AM1, which knows
/// nothing of the bonds drawn, would make new bonds of them, or find no solution. (The embedder
/// puts separate molecules on top of each other.) `coords` themselves too when `cancel` was
/// raised.
pub(crate) fn start_for(
    force_field: ForceField,
    mol: &Molecule,
    coords: &[[f64; 3]],
    constraints: &[Constraint],
    steps: u32,
    cancel: Option<&AtomicBool>,
) -> Vec<[f64; 3]> {
    (force_field == ForceField::Am1)
        .then(|| relax_roughly(mol, coords, constraints, steps, cancel))
        .flatten()
        .unwrap_or_else(|| coords.to_vec())
}

/// Where a soft-core build has got (see [`soft_core`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SoftCoreStage {
    /// Minimising at step `step` (from 0) of `of`, the molecules' interactions at `lambda`.
    Lambda { step: usize, of: usize, lambda: f64 },
    /// The last, ordinary minimisation at full strength.
    Final,
}

/// The coupling of the molecules' interactions at the first soft-core step: they start this
/// weak (and soft at short range) and grow geometrically to full strength.
const SOFT_CORE_START: f64 = 0.02;
/// How many soft-core steps lead up to full strength.
const SOFT_CORE_STEPS: usize = 12;

/// How many separate molecules (bonded fragments) `mol` holds.
pub(crate) fn fragment_count(mol: &Molecule) -> usize {
    mol.fragments().len()
}

/// Build up the structure of `mol` from `coords` by λ-continuation of soft-core interactions
/// between its molecules: the interactions between molecules start weak and soft (atoms of
/// different molecules may pass through each other) and are turned up to full strength over
/// [`SOFT_CORE_STEPS`] steps, the whole structure minimised by gradient (BFGS) for up to
/// `steps` iterations at every step; then it is minimised as usual ([`relax`]) for up to
/// `steps` more. Each molecule stays flexible; `constraints` hold and the dihedral interactions
/// `terms` act throughout (at full strength: they are not between molecules only). `stage`
/// hears of each step as it starts. The energy is the plain force field's with `terms`, in
/// `solvation` (whose dielectric the soft-core electrostatics share). Under GAFF, MACE and AM1,
/// which the library has no soft core for, the steps are MMFF94's (or UFF's).
#[allow(clippy::too_many_arguments)]
pub(crate) fn soft_core(
    mol: &Molecule,
    coords: &[[f64; 3]],
    force_field: ForceField,
    solvation: Solvation,
    constraints: &[Constraint],
    terms: &[PeriodicTorsion],
    steps: u32,
    cancel: Option<&AtomicBool>,
    stage: &mut dyn FnMut(SoftCoreStage),
) -> Result<Relaxed, Error> {
    let params = SoftCoreParams {
        include_all_pairs: true,
        ..SoftCoreParams::default()
    };
    let held = restraints(constraints, mol.num_atoms());
    let mut placed = mol.clone();
    placed.coords = coords.to_vec();
    let mmff = |variant| {
        SoftCoreBuilder::new(mmff_builder(variant, solvation))
            .with_params(params)
            .build_with_handle(&placed, &held)
            .and_then(|(field, handle)| Ok((complete(field)?, handle)))
    };
    let uff = || {
        SoftCoreBuilder::new(uff_builder())
            .with_params(params)
            .build_with_handle(&placed, &held)
    };
    let built = match (mmff_variant(force_field), force_field) {
        (Some(variant), _) => mmff(variant),
        (None, ForceField::Uff) => uff(),
        // The library has no soft core for GAFF, MACE and AM1. The steps only bring the
        // molecules together: MMFF94 does that for them, and the last minimisation is their own.
        (None, _) => mmff(MmffVariant::Mmff94).or_else(|_| uff()),
    };
    let (mut field, handle) = built.map_err(|_| Error::ForceField(force_field))?;
    let globals = Globals::new();
    if let Some(term) = prepared_torsion_term(terms, mol.num_atoms(), &globals) {
        let contrib = term
            .contrib(&placed, &globals)
            .map_err(|_| Error::ForceField(force_field))?;
        field.add_contribs([contrib]);
    }
    let mut watch = |_: &IterationInfo<'_>| {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let options = MinimizeOptions {
        max_iters: steps.max(1) as usize,
        ..MinimizeOptions::default()
    };
    let schedule = geometric_schedule(SOFT_CORE_START, SOFT_CORE_STEPS);
    let mut pos = placed.flat_coords();
    for (step, &(vdw, ele)) in schedule.iter().enumerate() {
        stage(SoftCoreStage::Lambda {
            step,
            of: schedule.len(),
            lambda: vdw,
        });
        handle.set_lambda(vdw, ele);
        let done = optim::minimize_with(&field, &mut pos, &options, false, &mut watch);
        if done.status == MinimizeStatus::Cancelled {
            return Ok(Relaxed::Cancelled);
        }
        if !done.energy.is_finite() {
            return Err(Error::ForceField(force_field));
        }
    }
    stage(SoftCoreStage::Final);
    let built: Vec<[f64; 3]> = pos.as_chunks::<3>().0.to_vec();
    relax(
        mol,
        &built,
        force_field,
        solvation,
        constraints,
        terms,
        steps,
        cancel,
    )
}

/// [`relax`] where nothing cancels it: Generate and Optimize run to the end.
#[allow(clippy::too_many_arguments)]
fn relax_all(
    mol: &Molecule,
    coords: &[[f64; 3]],
    force_field: ForceField,
    solvation: Solvation,
    constraints: &[Constraint],
    terms: &[PeriodicTorsion],
    steps: u32,
    cancel: Option<&AtomicBool>,
) -> Result<(Vec<[f64; 3]>, f64), Error> {
    match relax(
        mol,
        coords,
        force_field,
        solvation,
        constraints,
        terms,
        steps,
        cancel,
    )? {
        Relaxed::Done { coords, energy, .. } => Ok((coords, energy)),
        Relaxed::Cancelled => Err(Error::Cancelled),
    }
}

/// Up to `steps` iterations of `force_field`'s [`minimizer`] on `field` from the flat
/// coordinates `pos` (moved in place), without restraints or a cancel flag: one segment of a held
/// relaxation (see `scan::energy`). The iterations taken, one at least.
pub(crate) fn descend(
    field: &dyn Field,
    force_field: ForceField,
    pos: &mut [f64],
    steps: u32,
) -> u32 {
    let options = minimizer(force_field, steps.max(1) as usize);
    let done = optim::minimize_with(field, pos, &options, false, &mut optim::NoObserver);
    (done.iterations as u32).max(1)
}

/// A force field with a push ([`super::push`]) on top: the push is read anew at every
/// evaluation, so a change made while the run goes on takes at once.
struct Pushed<'a> {
    inner: Box<dyn Field>,
    targets: Targets,
    params: &'a Mutex<PushParams>,
}

impl Pushed<'_> {
    fn params(&self) -> PushParams {
        *self.params.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Field for Pushed<'_> {
    fn dimension(&self) -> usize {
        self.inner.dimension()
    }

    fn num_points(&self) -> usize {
        self.inner.num_points()
    }

    fn energy(&self, pos: &[f64]) -> f64 {
        self.inner.energy(pos) + self.targets.energy(&self.params(), pos, None)
    }

    fn energy_grad(&self, pos: &[f64], grad: &mut [f64]) -> f64 {
        let own = self.inner.energy_grad(pos, grad);
        own + self.targets.energy(&self.params(), pos, Some(grad))
    }

    fn fixed_points(&self) -> &[usize] {
        self.inner.fixed_points()
    }

    fn on_accepted_step(&self, pos: &[f64]) {
        self.inner.on_accepted_step(pos);
    }

    fn max_point_step(&self) -> Option<f64> {
        self.inner.max_point_step()
    }
}

/// How often a push run shows where it has got.
const PUSH_FRAME: std::time::Duration = std::time::Duration::from_millis(30);

/// Push the atoms `pushed` of `mol` as `params` says (read afresh as it goes), the structure
/// relaxing under `force_field` in `solvation` with the dihedral interactions `terms`, holding
/// `constraints`, meanwhile, until `cancel` is raised. With `follow` each molecule's push follows it (see [`Targets::new`]).
///
/// The structure moves by FIRE, damped dynamics: pushed on, it keeps moving until the push and
/// the force field balance, and moves again when the push changes. `frame` hears of its
/// coordinates every [`PUSH_FRAME`]. Returns the coordinates where it stopped.
#[allow(clippy::too_many_arguments)]
pub(crate) fn push_live(
    mol: &Molecule,
    force_field: ForceField,
    solvation: Solvation,
    constraints: &[Constraint],
    terms: &[PeriodicTorsion],
    pushed: &[usize],
    follow: bool,
    params: &Mutex<PushParams>,
    cancel: &AtomicBool,
    frame: &mut dyn FnMut(&[[f64; 3]]),
) -> Result<Vec<[f64; 3]>, Error> {
    if !prepare(mol, force_field, Some(cancel))? {
        return Ok(mol.coords.clone());
    }
    let inner = field(mol, force_field, solvation, constraints, terms)?;
    let targets = Targets::new(
        &(0..mol.num_atoms())
            .map(|i| mol.atom(i).mass())
            .collect::<Vec<_>>(),
        &mol.coords,
        pushed,
        &mol.fragments(),
        inner.fixed_points(),
        follow,
    );
    let field = Pushed {
        inner,
        targets,
        params,
    };
    let mut pos = mol.flat_coords();
    let mut shown = std::time::Instant::now();
    let mut broken = false;
    let mut watch = |info: &IterationInfo<'_>| {
        if !info.energy.is_finite() {
            broken = true;
            return ControlFlow::Break(());
        }
        if cancel.load(Ordering::Relaxed) {
            return ControlFlow::Break(());
        }
        if shown.elapsed() >= PUSH_FRAME {
            shown = std::time::Instant::now();
            frame(info.pos.as_chunks::<3>().0);
        }
        ControlFlow::Continue(())
    };
    let options = optim::fire::FireOptions {
        max_iters: usize::MAX,
        // Never done: it runs until it is stopped.
        force_tol: 0.0,
        ..optim::fire::FireOptions::default()
    };
    optim::fire::minimize_fire(&field, &mut pos, &options, &mut watch);
    if broken || pos.iter().any(|x| !x.is_finite()) {
        return Err(Error::ForceField(force_field));
    }
    Ok(pos.as_chunks::<3>().0.to_vec())
}

/// Build a 3D model from a 2D molfile: add the hydrogens, embed the structure with ETKDG (the
/// stereo its wedges and double bonds show kept), then relax it under `force_field` in
/// `solvation` for up to [`GENERATE_BUDGET`] × `steps` iterations. [`Error::Cancelled`] when
/// `cancel` is raised meanwhile.
pub fn generate(
    molfile: &str,
    force_field: ForceField,
    solvation: Solvation,
    steps: u32,
    cancel: Option<&AtomicBool>,
) -> Result<Model3d, Error> {
    let drawing = read(molfile)?;
    let mut last = Error::GenerationFailed;
    for seed in SEEDS {
        let built =
            embed(&drawing, seed, cancel).or_else(|| embed_neutral_metals(&drawing, seed, cancel));
        if raised(cancel) {
            return Err(Error::Cancelled);
        }
        let Some(built) = built else {
            continue;
        };
        let budget = steps.saturating_mul(GENERATE_BUDGET);
        let start = start_for(force_field, &built, &built.coords, &[], steps, cancel);
        let (coords, energy) = relax_all(
            &built,
            &start,
            force_field,
            solvation,
            &[],
            &[],
            budget,
            cancel,
        )?;
        match model(&built, &coords, force_field, solvation, energy) {
            // An sp³ centre left straight is a saddle point the minimiser cannot leave; another
            // embedding does not start there.
            Ok(model) if has_straightened_centre(&model) => last = Error::GenerationFailed,
            Ok(model) => return Ok(model),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// `drawing` embedded in 3D with `seed`. ETKDG starts from the distance matrix's
/// eigenvectors, which fails on a long flexible structure (a C166 chain, say); then it starts
/// from random coordinates, as RDKit advises for large molecules. `None` when that fails too,
/// or `cancel` was raised: it is looked at after every iteration of the embedder's
/// minimisations, not while the distance bounds are set up before them.
pub(super) fn embed(
    drawing: &Molecule,
    seed: i32,
    cancel: Option<&AtomicBool>,
) -> Option<Molecule> {
    let mut watch = |_: &IterationInfo<'_>| {
        if raised(cancel) {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    [false, true].into_iter().find_map(|use_random_coords| {
        if raised(cancel) {
            return None;
        }
        let params = EmbedParams {
            random_seed: seed,
            use_random_coords,
            ..EmbedParams::etkdg_v3()
        };
        calc::build_3d(drawing, &params, &mut watch).ok()
    })
}

/// `drawing` embedded with `seed` with the charges of its metal ions (the acceptors of its
/// dative bonds) taken off, and read back with them on. ETKDG embeds an octahedral centre
/// with six monodentate ligands ([Co(NH₃)₆]³⁺) only as an atom of unknown shape: the charge
/// makes it one (six orbitals, no lone pair) whose bounds it cannot meet. The embedding is
/// only where the relaxation starts; the force field sees the charges. `None` when there is
/// no such ion or this embedding fails too.
fn embed_neutral_metals(
    drawing: &Molecule,
    seed: i32,
    cancel: Option<&AtomicBool>,
) -> Option<Molecule> {
    let charged: Vec<(usize, i8)> = (0..drawing.num_atoms())
        .filter(|&i| {
            drawing
                .bonds()
                .iter()
                .any(|b| b.order == BondOrder::Dative && b.end == i)
        })
        .map(|i| (i, drawing.atom(i).formal_charge))
        .filter(|&(_, charge)| charge != 0)
        .collect();
    if charged.is_empty() {
        return None;
    }
    let mut neutral = drawing.clone();
    for &(i, _) in &charged {
        neutral.atom_mut(i).formal_charge = 0;
    }
    // Read again, so the atoms' shapes are perceived as neutral.
    let neutral = read(&molblock(&neutral, &neutral.coords)).ok()?;
    let mut built = embed(&neutral, seed, cancel)?;
    for &(i, charge) in &charged {
        built.atom_mut(i).formal_charge = charge;
    }
    read(&molblock(&built, &built.coords)).ok()
}

fn has_straightened_centre(model: &Model3d) -> bool {
    let coords: Vec<[f64; 3]> = model.atoms.iter().map(|a| a.pos).collect();
    let elements: Vec<&str> = model.atoms.iter().map(|a| a.element.as_str()).collect();
    let graph = super::edit::graph(model);
    !super::geom::straightened_centres(&coords, &elements, &graph, |a, b| {
        super::edit::bond_order(model, a, b)
    })
    .is_empty()
}

/// Minimise an existing 3D model (a molfile written by [`model`]) further with the dihedral
/// interactions `terms`, holding `constraints`, for at most `steps` iterations —
/// [`RESTRAINED_BUDGET`] times that with restraints or interactions, which may first have to
/// pull the structure a long way. The energy is the molecule's with the interactions.
/// [`Error::Cancelled`] when `cancel` is raised meanwhile.
#[allow(clippy::too_many_arguments)]
pub fn optimize(
    molfile: &str,
    force_field: ForceField,
    solvation: Solvation,
    steps: u32,
    constraints: &[Constraint],
    terms: &[PeriodicTorsion],
    cancel: Option<&AtomicBool>,
) -> Result<Model3d, Error> {
    let mol = read(molfile)?;
    let steps = if constraints.is_empty() && terms.is_empty() {
        steps
    } else {
        steps.saturating_mul(RESTRAINED_BUDGET)
    };
    let (coords, energy) = relax_all(
        &mol,
        &mol.coords,
        force_field,
        solvation,
        constraints,
        terms,
        steps,
        cancel,
    )?;
    model(&mol, &coords, force_field, solvation, energy)
}

/// The single-point energy of a model's geometry (kcal/mol) in `solvation`, the dihedral
/// interactions `terms` included.
pub fn energy(
    molfile: &str,
    force_field: ForceField,
    solvation: Solvation,
    terms: &[PeriodicTorsion],
) -> Result<f64, Error> {
    let mol = read(molfile)?;
    let field = field(&mol, force_field, solvation, &[], terms)?;
    Some(field.energy(&mol.flat_coords()))
        .filter(|e| e.is_finite())
        .ok_or(Error::ForceField(force_field))
}

/// Write a model's molfile out in `format`.
pub fn export(molfile: &str, format: Export3d) -> Result<String, Error> {
    let mol = read(molfile)?;
    let format = match format {
        Export3d::Mol => Format::Mol,
        Export3d::Sdf => Format::Sdf,
        Export3d::Xyz => Format::Xyz,
        Export3d::Pdb => Format::Pdb,
        Export3d::Mol2 => Format::Mol2,
    };
    Ok(match format {
        Format::Mol => molblock(&mol, &mol.coords),
        Format::Sdf => sdf_record(&mol, &mol.coords, &[]),
        _ => io::write_str(&mol, None, format),
    })
}

/// The model of `mol` at `coords`, or [`Error::GenerationFailed`] when its geometry or energy
/// is unusable.
pub(crate) fn model(
    mol: &Molecule,
    coords: &[[f64; 3]],
    force_field: ForceField,
    solvation: Solvation,
    energy: f64,
) -> Result<Model3d, Error> {
    let model = assemble(mol, coords, force_field, solvation, energy);
    if usable(&model) {
        Ok(model)
    } else {
        Err(Error::GenerationFailed)
    }
}

/// The model of `mol` at `coords`, as it is (a file opened keeps its geometry, usable or not).
/// It records `solvation` as far as it had an effect (none under UFF, say).
pub(crate) fn assemble(
    mol: &Molecule,
    coords: &[[f64; 3]],
    force_field: ForceField,
    solvation: Solvation,
    energy: f64,
) -> Model3d {
    let mut placed = mol.clone();
    placed.coords = coords.to_vec();
    // Bond orders as the molfile has them: Kekulé, not aromatic.
    let kekule = molecule_optimizer_rs::perception::kekulized_copy(&placed)
        .unwrap_or_else(|_| placed.clone());
    let atoms: Vec<Atom3d> = placed
        .atoms()
        .iter()
        .zip(coords)
        .map(|(a, &pos)| Atom3d {
            element: a.symbol().to_owned(),
            pos,
            charge: a.formal_charge,
        })
        .collect();
    let bonds: Vec<Bond3d> = kekule
        .bonds()
        .iter()
        .map(|b| Bond3d {
            begin: b.begin,
            end: b.end,
            order: match b.order {
                BondOrder::Double => 2,
                BondOrder::Triple => 3,
                BondOrder::Aromatic => 5,
                _ => 1,
            },
            dative: b.order == BondOrder::Dative,
        })
        .collect();
    Model3d {
        formula: formula(&atoms),
        atoms,
        bonds,
        force_field,
        energy,
        energy_unit: ENERGY_UNIT.to_owned(),
        solvation: solvation.under(force_field),
        molfile: molblock(&placed, coords),
    }
}

/// Give `atoms` and `bonds`, read from a file of a version that did not keep them there, the
/// formal charges and dative bonds of `molfile`, the same model's. Nothing changes when the
/// molfile cannot be read or is of other atoms.
pub(crate) fn restore_ions(atoms: &mut [Atom3d], bonds: &mut [Bond3d], molfile: &str) {
    let Ok(mol) = read(molfile) else {
        return;
    };
    let same = mol.num_atoms() == atoms.len()
        && mol
            .atoms()
            .iter()
            .zip(atoms.iter())
            .all(|(m, a)| m.symbol() == a.element);
    if !same {
        return;
    }
    for (atom, read) in atoms.iter_mut().zip(mol.atoms()) {
        atom.charge = read.formal_charge;
    }
    let dative: std::collections::HashSet<(usize, usize)> = mol
        .bonds()
        .iter()
        .filter(|b| b.order == BondOrder::Dative)
        .map(|b| (b.begin, b.end))
        .collect();
    for bond in bonds {
        bond.dative = dative.contains(&(bond.begin, bond.end));
    }
}

/// `model` without the atoms flagged in `remove`, and with a hydrogen bonded to each atom of
/// `caps` (an index into `model`'s atoms, of one that stays) at the position given. The atoms
/// left keep their order and the new hydrogens follow them; everything else a molfile carries
/// (bond orders, formal charges) is kept. The energy is the old one: the caller has it
/// recomputed.
pub(crate) fn without_atoms(
    model: &Model3d,
    remove: &[bool],
    caps: &[(usize, [f64; 3])],
) -> Result<Model3d, Error> {
    use molecule_optimizer_rs::Atom;

    let old = read(&model.molfile)?;
    if old.num_atoms() != model.atoms.len() || remove.len() != model.atoms.len() {
        return Err(Error::Unreadable);
    }
    // Kekulé, as a molfile is written: aromaticity is perceived again on the atoms left.
    let old = molecule_optimizer_rs::perception::kekulized_copy(&old).unwrap_or(old);
    let mut next = Molecule::new();
    next.name = old.name.clone();
    next.props = old.props.clone();
    let mut map: Vec<Option<usize>> = vec![None; remove.len()];
    for (i, atom) in old.atoms().iter().enumerate() {
        if !remove[i] {
            let mut kept = Atom::new(atom.atomic_num);
            kept.formal_charge = atom.formal_charge;
            map[i] = Some(next.add_atom(kept, model.atoms[i].pos));
        }
    }
    for bond in old.bonds() {
        if let (Some(begin), Some(end)) = (map[bond.begin], map[bond.end]) {
            let added = next.add_bond(begin, end, bond.order);
            next.bond_mut(added).dir = bond.dir;
        }
    }
    for &(atom, pos) in caps {
        if let Some(atom) = map.get(atom).copied().flatten() {
            let hydrogen = next.add_atom(Atom::new(1), pos);
            next.add_bond(atom, hydrogen, BondOrder::Single);
        }
    }
    if next.num_atoms() == 0 {
        return Err(Error::Empty);
    }
    let coords = next.coords.clone();
    // Read back as any model's molfile is, so the atoms are perceived as an optimisation or an
    // export will perceive them.
    let mol = read(&molblock(&next, &coords))?;
    Ok(assemble(
        &mol,
        &coords,
        model.force_field,
        model.solvation,
        model.energy,
    ))
}

/// A V2000 count field is three digits wide; beyond it a molblock is written as V3000.
const V2000_MAX: usize = 999;

/// `mol` at `coords` as a molblock: the library's V2000 one when the counts fit, V3000
/// (Kekulé bond orders and formal charges, as the V2000 one) otherwise.
pub(crate) fn molblock(mol: &Molecule, coords: &[[f64; 3]]) -> String {
    use std::fmt::Write as _;
    if mol.num_atoms() <= V2000_MAX && mol.num_bonds() <= V2000_MAX {
        return io::molfile::write_molblock_coords(mol, coords);
    }
    let km = molecule_optimizer_rs::perception::kekulized_copy(mol).unwrap_or_else(|_| mol.clone());
    let mut s = String::with_capacity(80 * (km.num_atoms() + km.num_bonds()) + 200);
    let _ = writeln!(s, "{}", mol.name);
    let _ = writeln!(s, "  molecule_optimizer_rs   3D");
    let _ = writeln!(s);
    let _ = writeln!(s, "  0  0  0     0  0            999 V3000");
    let _ = writeln!(s, "M  V30 BEGIN CTAB");
    let _ = writeln!(
        s,
        "M  V30 COUNTS {} {} 0 0 0",
        km.num_atoms(),
        km.num_bonds()
    );
    let _ = writeln!(s, "M  V30 BEGIN ATOM");
    for (i, (a, p)) in km.atoms().iter().zip(coords).enumerate() {
        let _ = write!(
            s,
            "M  V30 {} {} {:.4} {:.4} {:.4} 0",
            i + 1,
            a.symbol(),
            p[0],
            p[1],
            p[2]
        );
        if a.formal_charge != 0 {
            let _ = write!(s, " CHG={}", a.formal_charge);
        }
        let _ = writeln!(s);
    }
    let _ = writeln!(s, "M  V30 END ATOM");
    let _ = writeln!(s, "M  V30 BEGIN BOND");
    for (i, b) in km.bonds().iter().enumerate() {
        let t = match b.order {
            BondOrder::Single => 1,
            BondOrder::Double => 2,
            BondOrder::Triple => 3,
            BondOrder::Aromatic => 4,
            BondOrder::Dative => 9,
            BondOrder::Zero => 0,
        };
        let _ = write!(s, "M  V30 {} {} {} {}", i + 1, t, b.begin + 1, b.end + 1);
        if b.order == BondOrder::Double
            && b.dir == molecule_optimizer_rs::core::molecule::BondDir::Either
        {
            let _ = write!(s, " CFG=2");
        }
        let _ = writeln!(s);
    }
    let _ = writeln!(s, "M  V30 END BOND");
    let _ = writeln!(s, "M  V30 END CTAB");
    let _ = writeln!(s, "M  END");
    s
}

/// An SD file record of `mol` at `coords` with `extra` data fields, written through
/// [`molblock`] so a structure of any size is written whole.
pub(crate) fn sdf_record(mol: &Molecule, coords: &[[f64; 3]], extra: &[(&str, String)]) -> String {
    use std::fmt::Write as _;
    let mut s = molblock(mol, coords);
    for (k, v) in mol.props.iter() {
        let _ = writeln!(s, "> <{k}>\n{v}\n");
    }
    for (k, v) in extra {
        let _ = writeln!(s, "> <{k}>\n{v}\n");
    }
    s.push_str("$$$$\n");
    s
}

/// The unit every force field here reports its energy in.
pub(crate) const ENERGY_UNIT: &str = "kcal/mol";

/// The molecular formula in Hill order: C, then H, then the rest alphabetically (all
/// alphabetically when there is no carbon).
pub(crate) fn formula(atoms: &[Atom3d]) -> String {
    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    for a in atoms {
        *counts.entry(a.element.as_str()).or_default() += 1;
    }
    let mut out = String::new();
    let mut put = |element: &str, n: usize| {
        out.push_str(element);
        if n > 1 {
            out.push_str(&n.to_string());
        }
    };
    if let Some(c) = counts.remove("C") {
        put("C", c);
        if let Some(h) = counts.remove("H") {
            put("H", h);
        }
    }
    for (element, n) in counts {
        put(element, n);
    }
    out
}

/// Finite energy and coordinates, and no two atoms on top of each other.
fn usable(model: &Model3d) -> bool {
    if !model.energy.is_finite() || model.atoms.is_empty() {
        return false;
    }
    if model
        .atoms
        .iter()
        .any(|a| a.pos.iter().any(|c| !c.is_finite()))
    {
        return false;
    }
    let n = model.atoms.len();
    (0..n).all(|i| (i + 1..n).all(|j| model.distance(i, j) >= MIN_DISTANCE))
}

#[cfg(test)]
pub(super) mod tests {
    use molecule_optimizer_rs::mopac::single_point;

    use super::*;
    use crate::three_d::{GENERATE_STEPS, OPTIMIZE_STEPS, edit, geom};

    /// A model beyond V2000's three-digit counts carries a V3000 molfile that reads back
    /// whole, as do its MOL and SDF exports.
    #[test]
    fn a_large_model_is_written_as_v3000() {
        let atoms: Vec<Atom3d> = (0..1200)
            .map(|k| Atom3d {
                element: "C".to_owned(),
                pos: [k as f64 * 1.5, (k % 2) as f64, 0.0],
                ..Default::default()
            })
            .collect();
        let bonds: Vec<Bond3d> = (1..1200)
            .map(|k| Bond3d {
                begin: k - 1,
                end: k,
                order: 1,
                ..Default::default()
            })
            .collect();
        let mol = read(&crate::scan::energy::molfile(&atoms, &bonds)).expect("read");
        let model = assemble(
            &mol,
            &mol.coords,
            ForceField::Uff,
            Solvation::default(),
            0.0,
        );
        assert!(model.molfile.lines().nth(3).unwrap().ends_with("V3000"));
        assert_eq!(
            read(&model.molfile).expect("reads back").num_atoms(),
            mol.num_atoms()
        );
        for format in [Export3d::Mol, Export3d::Sdf] {
            let text = export(&model.molfile, format).expect("export");
            assert!(text.contains("V3000"));
            assert_eq!(
                read(&text).expect("reads back").num_atoms(),
                mol.num_atoms()
            );
        }
    }

    /// A run whose energy keeps dropping has not stalled, however long it takes.
    #[test]
    fn a_falling_energy_is_no_stall() {
        let mut watch = StallWatch::default();
        for i in 0..10 * STALL_ITERATIONS {
            assert!(
                !watch.stalled(i, -(i as f64) * 2.0 * SETTLED_ENERGY),
                "iteration {i}"
            );
        }
    }

    /// A run creeping by less than [`SETTLED_ENERGY`] per [`STALL_ITERATIONS`] iterations has
    /// stalled, once that many iterations have passed since its last real drop.
    #[test]
    fn a_flat_energy_stalls_after_the_window() {
        let mut watch = StallWatch::default();
        assert!(!watch.stalled(0, 10.0));
        assert!(!watch.stalled(1, 9.0));
        for i in 2..1 + STALL_ITERATIONS {
            let creep = 9.0 - (i as f64) * 1.0e-8;
            assert!(!watch.stalled(i, creep), "iteration {i}");
        }
        assert!(watch.stalled(1 + STALL_ITERATIONS, 9.0 - 1.0e-6));
    }

    /// The model of a 3D molfile under `force_field`, as the 3D view holds it.
    pub(crate) fn model_from_molfile(molfile: &str, force_field: ForceField) -> Model3d {
        let mol = read(molfile).expect("molfile");
        let energy = field(&mol, force_field, Solvation::default(), &[], &[])
            .expect("force field")
            .energy(&mol.flat_coords());
        model(&mol, &mol.coords, force_field, Solvation::default(), energy).expect("model")
    }

    /// A 2D molfile as a structure editor writes it (laid out by RDKit once), from
    /// `tests/data/drawn/`.
    fn drawing(name: &str) -> &'static str {
        macro_rules! drawn {
            ($($name:literal),*) => {
                match name {
                    $($name => include_str!(concat!("../../tests/data/drawn/", $name, ".mol")),)*
                    _ => panic!("no drawing of {name}"),
                }
            };
        }
        drawn!(
            "butane",
            "benzene",
            "acetic_acid",
            "acetamide",
            "acetate",
            "methylammonium",
            "ammonium_acetate",
            "nitromethane",
            "pyridinium",
            "pentane",
            "ethanol"
        )
    }

    fn built(name: &str, force_field: ForceField) -> Model3d {
        generate(
            drawing(name),
            force_field,
            Solvation::default(),
            GENERATE_STEPS,
            None,
        )
        .unwrap_or_else(|e| panic!("{name} under {force_field}: {e:?}"))
    }

    fn pentane() -> Model3d {
        built("pentane", ForceField::Uff)
    }

    /// Structures with the groups a force field types specially: alkane, aromatic ring,
    /// carboxylic acid, amide, carboxylate, ammonium, a salt (two ions), a nitro group, an
    /// aromatic cation.
    const TYPED: [(&str, &str); 9] = [
        ("butane", "C4H10"),
        ("benzene", "C6H6"),
        ("acetic_acid", "C2H4O2"),
        ("acetamide", "C2H5NO"),
        ("acetate", "C2H3O2"),
        ("methylammonium", "CH6N"),
        ("ammonium_acetate", "C2H7NO2"),
        ("nitromethane", "CH3NO2"),
        ("pyridinium", "C5H6N"),
    ];

    /// Every force field sets up on every typed structure, adds the hydrogens it should, and
    /// the molfile a model carries — what Optimize and the energy readout read — gives the
    /// same energy at the same geometry.
    #[test]
    fn every_force_field_types_the_model_molfile_as_generated() {
        for (name, formula) in TYPED {
            for force_field in ForceField::ALL {
                let model = built(name, force_field);
                assert_eq!(model.formula, formula, "{name} under {force_field}");
                assert_eq!(model.energy_unit, "kcal/mol");
                let again = energy(&model.molfile, force_field, Solvation::default(), &[])
                    .unwrap_or_else(|e| panic!("{name} under {force_field}: {e:?}"));
                // Only as close as the molfile's coordinates, written to 1e-4 Å.
                assert!(
                    (again - model.energy).abs() < 1e-2 * (1.0 + model.energy.abs()),
                    "{name} under {force_field}: generated E {}, read back {again}",
                    model.energy
                );
            }
        }
    }

    /// [`geom`]'s measurements agree with the library's: a dihedral restrained to a value the
    /// panel shows ends at that value as the panel measures it.
    #[test]
    fn a_restrained_dihedral_ends_where_the_panel_measures_it() {
        let m = pentane();
        for target in [75.0, -75.0, 180.0] {
            let out = optimize(
                &m.molfile,
                ForceField::Uff,
                Solvation::default(),
                OPTIMIZE_STEPS,
                &[Constraint::Torsion([0, 1, 2, 3], target)],
                &[],
                None,
            )
            .expect("optimise");
            let c = edit::coords(&out);
            let at = geom::dihedral(c[0], c[1], c[2], c[3]);
            assert!(
                geom::wrap_degrees(at - target).abs() < 0.25,
                "target {target}, dihedral {at}"
            );
        }
    }

    /// The dihedral interactions over `atoms`.
    fn interaction(
        atoms: [usize; 4],
        barrier: f64,
        periodicity: u8,
        phase: f64,
    ) -> PeriodicTorsion {
        PeriodicTorsion {
            atoms,
            barrier,
            periodicity,
            phase,
        }
    }

    /// A dihedral interaction adds to the force field exactly the energy the model's own
    /// arithmetic gives it (½·V·(1 + cos(n·φ − δ)), φ as the panel measures it: δ not 0 or 180°
    /// tells the sign of φ), and a gradient that is that energy's slope — over atoms that are
    /// not a chain, with a negative V too, under every force field.
    #[test]
    fn a_dihedral_interaction_adds_its_energy_and_gradient_to_the_force_field() {
        let m = pentane();
        let mol = read(&m.molfile).unwrap();
        let terms = [
            interaction([0, 3, 1, 4], 7.0, 2, 40.0),
            interaction([5, 0, 4, 2], -3.0, 1, -100.0),
            interaction([1, 2, 3, 4], 2.0, 3, 15.0),
        ];
        let graph = edit::graph(&m);
        assert_eq!(
            edit::Target::of(&[0, 3, 1, 4], &graph),
            edit::Target::Unbonded
        );
        // Off the relaxed geometry, so no term sits at a turning point.
        let x0: Vec<f64> = mol
            .flat_coords()
            .iter()
            .enumerate()
            .map(|(i, x)| x + 0.05 * ((i * 7 % 5) as f64 - 2.0))
            .collect();
        let at: Vec<[f64; 3]> = x0.as_chunks::<3>().0.to_vec();
        let expected: f64 = terms.iter().map(|t| t.energy(&at).unwrap()).sum();
        assert!(expected.abs() > 0.1, "{expected}");
        for force_field in ForceField::ALL {
            let plain = field(&mol, force_field, Solvation::default(), &[], &[]).unwrap();
            let with = field(&mol, force_field, Solvation::default(), &[], &terms).unwrap();
            let added = |x: &[f64]| with.energy(x) - plain.energy(x);
            assert!(
                (added(&x0) - expected).abs() < 1e-9,
                "{force_field}: added {}, expected {expected}",
                added(&x0)
            );
            let mut g_with = vec![0.0; x0.len()];
            let mut g_plain = vec![0.0; x0.len()];
            with.energy_grad(&x0, &mut g_with);
            plain.energy_grad(&x0, &mut g_plain);
            let h = 1e-6;
            for i in 0..x0.len() {
                let mut x = x0.clone();
                x[i] = x0[i] + h;
                let up = added(&x);
                x[i] = x0[i] - h;
                let down = added(&x);
                let slope = (up - down) / (2.0 * h);
                let analytic = g_with[i] - g_plain[i];
                assert!(
                    (slope - analytic).abs() < 1e-5 * (1.0 + slope.abs()),
                    "{force_field}, coordinate {i}: dE/dx {slope} by differences, {analytic} \
                     by the gradient"
                );
            }
        }
    }

    /// Two waters side by side, their H–O···O–H dihedral (atoms 1, 0, 3, 4: not bonded to each
    /// other) at 0°.
    fn two_waters() -> Model3d {
        let atom = |element: &str, pos: [f64; 3]| Atom3d {
            element: element.to_owned(),
            pos,
            ..Default::default()
        };
        let atoms = vec![
            atom("O", [0.0, 0.0, 0.0]),
            atom("H", [-0.24, 0.93, 0.0]),
            atom("H", [-0.24, -0.47, 0.8]),
            atom("O", [3.2, 0.0, 0.0]),
            atom("H", [3.44, 0.93, 0.0]),
            atom("H", [3.44, -0.47, 0.8]),
        ];
        let bond = |begin, end| Bond3d {
            begin,
            end,
            order: 1,
            ..Default::default()
        };
        let bonds = vec![bond(0, 1), bond(0, 2), bond(3, 4), bond(3, 5)];
        model_from_molfile(
            &crate::scan::energy::molfile(&atoms, &bonds),
            ForceField::Uff,
        )
    }

    /// The H–O···O–H dihedral of [`two_waters`] in `coords`.
    fn waters_dihedral(coords: &[[f64; 3]]) -> f64 {
        geom::dihedral(coords[1], coords[0], coords[3], coords[4])
    }

    /// A strong dihedral interaction between two molecules turns them, in Optimize, to its
    /// minimum — at +120°, as the panel measures it, not −120° — and Optimize reports the
    /// energy with the interaction in it, as the energy readout computes it.
    #[test]
    fn optimize_turns_unbonded_atoms_to_the_minimum_of_a_dihedral_interaction() {
        let m = two_waters();
        let start = waters_dihedral(&edit::coords(&m));
        assert!(start.abs() < 1.0, "{start}");
        let graph = edit::graph(&m);
        assert_eq!(
            edit::Target::of(&[1, 0, 3, 4], &graph),
            edit::Target::Unbonded
        );
        let terms = [PeriodicTorsion::with_minimum_at(
            [1, 0, 3, 4],
            50.0,
            1,
            120.0,
        )];
        assert_eq!(terms[0].minima(), vec![120.0]);
        // GAFF2's published table has no van der Waals parameters for water (GAFF's has).
        let mol = read(&m.molfile).unwrap();
        assert_eq!(
            check(&mol, ForceField::Gaff2),
            Err(Error::ForceField(ForceField::Gaff2))
        );
        for force_field in ForceField::ALL {
            if force_field == ForceField::Gaff2 {
                continue;
            }
            let out = optimize(
                &m.molfile,
                force_field,
                Solvation::default(),
                OPTIMIZE_STEPS,
                &[],
                &terms,
                None,
            )
            .expect("optimise");
            let at = waters_dihedral(&edit::coords(&out));
            assert!(
                geom::wrap_degrees(at - 120.0).abs() < 10.0,
                "{force_field}: dihedral {at}"
            );
            let again = energy(&out.molfile, force_field, Solvation::default(), &terms).unwrap();
            assert!(
                (again - out.energy).abs() < 1e-2,
                "{force_field}: reported {}, recomputed {again}",
                out.energy
            );
            let without = energy(&out.molfile, force_field, Solvation::default(), &[]).unwrap();
            // At the molfile's coordinates (rounded to 1e-4 Å), as the energies are.
            let own = terms[0]
                .energy(&read(&out.molfile).unwrap().coords)
                .unwrap();
            assert!(
                (again - without - own).abs() < 1e-6,
                "{force_field}: {again} = {without} + {own}?"
            );
        }
    }

    /// The soft-core build and the conformer search's builder carry the dihedral interactions
    /// too: the build ends at the interaction's minimum with the energy that includes it, and
    /// every field the builder makes is the one Optimize minimises.
    #[test]
    fn a_soft_core_build_and_a_conformer_search_feel_the_dihedral_interactions() {
        let m = two_waters();
        let mol = read(&m.molfile).unwrap();
        assert_eq!(fragment_count(&mol), 2);
        let terms = [PeriodicTorsion::with_minimum_at(
            [1, 0, 3, 4],
            50.0,
            1,
            -90.0,
        )];
        let with = field(&mol, ForceField::Uff, Solvation::default(), &[], &terms).unwrap();
        let Relaxed::Done { coords, energy, .. } = soft_core(
            &mol,
            &mol.coords,
            ForceField::Uff,
            Solvation::default(),
            &[],
            &terms,
            OPTIMIZE_STEPS,
            None,
            &mut |_| {},
        )
        .unwrap() else {
            unreachable!("nothing raises the flag")
        };
        let at = waters_dihedral(&coords);
        assert!(geom::wrap_degrees(at + 90.0).abs() < 10.0, "dihedral {at}");
        let flat: Vec<f64> = coords.iter().flatten().copied().collect();
        assert!((energy - with.energy(&flat)).abs() < 1e-6, "{energy}");

        let builder = restrained_builder(
            ForceField::Uff,
            Solvation::default(),
            &[Constraint::Fix(0)],
            &terms,
            mol.num_atoms(),
        );
        let built = builder.build_dyn(&mol, &[]).unwrap();
        let x = mol.flat_coords();
        let penalty = restraint_energy(&mol, &[Constraint::Fix(0)], &mol.coords);
        assert!(
            (built.energy(&x) - penalty - with.energy(&x)).abs() < 1e-9,
            "{} vs {}",
            built.energy(&x),
            with.energy(&x)
        );
    }

    /// `elements` as a line of atoms joined by single bonds, 2 Å apart.
    fn chain(elements: &[&str]) -> Molecule {
        let atoms: Vec<Atom3d> = (0u8..)
            .zip(elements)
            .map(|(i, e)| Atom3d {
                element: (*e).to_owned(),
                pos: [2.0 * f64::from(i), 0.0, 0.0],
                ..Default::default()
            })
            .collect();
        let bonds: Vec<Bond3d> = (1..atoms.len())
            .map(|end| Bond3d {
                begin: end - 1,
                end,
                order: 1,
                ..Default::default()
            })
            .collect();
        read(&crate::scan::energy::molfile(&atoms, &bonds)).unwrap()
    }

    /// MMFF is refused for a structure with an atom it has no type for, whichever way it is set
    /// up: the library would leave the atom out of every term and go on.
    #[test]
    fn mmff_refuses_an_atom_it_has_no_type_for() {
        let mol = chain(&["C", "Pt", "C"]);
        for force_field in [ForceField::Mmff94, ForceField::Mmff94s] {
            let refused = Err(Error::ForceField(force_field));
            assert_eq!(check(&mol, force_field), refused);
            let vacuum = Solvation::default();
            let relaxed = relax(&mol, &mol.coords, force_field, vacuum, &[], &[], 10, None);
            assert_eq!(relaxed, Err(Error::ForceField(force_field)));
            let builder = restrained_builder(force_field, vacuum, &[], &[], mol.num_atoms());
            assert!(builder.build(&mol, &[]).is_err());
            assert!(builder.build_dyn(&mol, &[]).is_err());
        }
        assert_eq!(check(&mol, ForceField::Uff), Ok(()));
    }

    /// A soft-core build under MMFF94 is refused for such an atom too.
    #[test]
    fn a_soft_core_build_under_mmff_refuses_an_atom_it_has_no_type_for() {
        let mut mol = chain(&["C", "Pt", "C"]);
        let far = mol.add_atom(molecule_optimizer_rs::Atom::new(10), [0.0, 9.0, 0.0]);
        let mol = read(&molblock(&mol, &mol.coords)).unwrap();
        assert_eq!((far, fragment_count(&mol)), (3, 2));
        let mut stages = 0;
        let built = soft_core(
            &mol,
            &mol.coords,
            ForceField::Mmff94,
            Solvation::default(),
            &[],
            &[],
            10,
            None,
            &mut |_| stages += 1,
        );
        assert_eq!(built, Err(Error::ForceField(ForceField::Mmff94)));
        assert_eq!(stages, 0, "before any step");
    }

    /// What is said of a force field's energies names every atom the library left out, and is
    /// silent where it left out none.
    #[test]
    fn caveats_say_what_the_force_field_left_out() {
        let text = |mol: &Molecule| molblock(mol, &mol.coords);
        for (elements, left_out) in [
            (&["C", "Rf", "C"][..], Some("Rf")),
            (&["C", "Pt", "C"][..], None),
        ] {
            let mol = chain(elements);
            let field = field(&mol, ForceField::Uff, Solvation::default(), &[], &[]).unwrap();
            assert_eq!(field.warnings().is_empty(), left_out.is_none());
            let expected: Vec<String> = left_out
                .map(|elements| {
                    t!(
                        "three_d.caveat.left_out",
                        force_field = ForceField::Uff,
                        elements = elements
                    )
                })
                .into_iter()
                .collect();
            assert_eq!(caveats(&text(&mol), ForceField::Uff), expected);
        }

        let waters = two_waters().molfile;
        let water = t!("three_d.caveat.gaff_water", force_field = ForceField::Gaff);
        assert_eq!(caveats(&waters, ForceField::Gaff), [water]);
        // GAFF2 cannot be used for it, nor MMFF for platinum: that is an error, not a caveat.
        assert!(caveats(&waters, ForceField::Gaff2).is_empty());
        assert!(caveats(&waters, ForceField::Mmff94).is_empty());
        assert!(caveats(&waters, ForceField::Uff).is_empty());
        let pentane = pentane().molfile;
        for force_field in ForceField::ALL {
            assert!(caveats(&pentane, force_field).is_empty(), "{force_field}");
        }
    }

    /// Heptalene: a seven-membered ring has three double bonds, across each of which GAFF's
    /// paired types should change, which cannot come out even around it.
    #[test]
    fn caveats_say_where_gaff_cannot_tell_the_bonds_apart() {
        let place = |i: usize, r: f64| {
            let a = std::f64::consts::TAU * i as f64 / 12.0;
            [r * a.cos(), r * a.sin(), 0.0]
        };
        let atom = |element: &str, pos| Atom3d {
            element: element.to_owned(),
            pos,
            ..Default::default()
        };
        let bond = |begin, end, order| Bond3d {
            begin,
            end,
            order,
            ..Default::default()
        };
        let mut atoms: Vec<Atom3d> = (0..12).map(|i| atom("C", place(i, 2.7))).collect();
        let mut bonds: Vec<Bond3d> = (0..12)
            .map(|i| bond(i, (i + 1) % 12, if i % 2 == 0 { 2 } else { 1 }))
            .collect();
        bonds.push(bond(0, 6, 1));
        for i in (1..6).chain(7..12) {
            bonds.push(bond(i, atoms.len(), 1));
            atoms.push(atom("H", place(i, 3.8)));
        }
        let molfile = crate::scan::energy::molfile(&atoms, &bonds);
        let note = t!(
            "three_d.caveat.gaff_conjugated",
            force_field = ForceField::Gaff2
        );
        assert_eq!(caveats(&molfile, ForceField::Gaff2), [note]);
    }

    #[test]
    fn a_restrained_distance_and_angle_hold_through_optimisation() {
        let m = pentane();
        let restrained = [
            Constraint::Distance([0, 4], 3.2),
            Constraint::Angle([1, 2, 3], 118.0),
            Constraint::Fix(2),
        ];
        let fixed = m.atoms[2].pos;
        for force_field in ForceField::ALL {
            let out = optimize(
                &m.molfile,
                force_field,
                Solvation::default(),
                OPTIMIZE_STEPS,
                &restrained,
                &[],
                None,
            )
            .expect("optimise");
            let c = edit::coords(&out);
            assert!(
                (out.distance(0, 4) - 3.2).abs() < 0.01,
                "{force_field}: {}",
                out.distance(0, 4)
            );
            let angle = geom::angle(c[1], c[2], c[3]);
            assert!((angle - 118.0).abs() < 0.1, "{force_field}: {angle}");
            assert!(
                geom::distance(out.atoms[2].pos, fixed) < 1e-3,
                "{force_field}: the fixed atom moved"
            );
        }
    }

    /// An angle and a dihedral restrained together both hold (OpenBabel dropped the dihedral).
    #[test]
    fn an_angle_and_a_dihedral_hold_together() {
        let m = pentane();
        let restrained = [
            Constraint::Angle([0, 1, 2], 120.0),
            Constraint::Torsion([1, 2, 3, 4], 65.0),
        ];
        for force_field in ForceField::ALL {
            let out = optimize(
                &m.molfile,
                force_field,
                Solvation::default(),
                OPTIMIZE_STEPS,
                &restrained,
                &[],
                None,
            )
            .expect("optimise");
            let c = edit::coords(&out);
            let angle = geom::angle(c[0], c[1], c[2]);
            let dihedral = geom::dihedral(c[1], c[2], c[3], c[4]);
            assert!((angle - 120.0).abs() < 0.1, "{force_field}: angle {angle}");
            assert!(
                geom::wrap_degrees(dihedral - 65.0).abs() < 0.25,
                "{force_field}: dihedral {dihedral}"
            );
        }
    }

    fn butane_drawing() -> chembuider_rs::Molecule {
        let mut drawing = chembuider_rs::Molecule::default();
        let mut prev = drawing.add_atom("C".to_owned(), [0.0, 0.0], 0);
        for i in 1..4 {
            let next = drawing.add_atom("C".to_owned(), [1.3 * i as f32, 0.0], 0);
            drawing.add_bond(prev, next, chembuider_rs::BondOrder::Single);
            prev = next;
        }
        drawing
    }

    /// A chain drawn along one straight line gives a relaxed chain, never one with an sp³
    /// centre left straight (a saddle point with undefined torsions).
    #[test]
    fn a_straight_drawing_gives_a_relaxed_chain() {
        let m = crate::three_d::generate(
            &butane_drawing(),
            &chembuider_rs::Config::default(),
            ForceField::Uff,
            Solvation::default(),
        )
        .expect("generate");
        assert!(
            !has_straightened_centre(&m),
            "a straight sp3 centre was kept"
        );
        let c = edit::coords(&m);
        let bend = geom::angle(c[0], c[1], c[2]);
        assert!((100.0..125.0).contains(&bend), "C-C-C {bend}");
        // Relaxed butane is under 1 kcal/mol (UFF).
        assert!(m.energy < 5.0, "unrelaxed: E {}", m.energy);
    }

    /// trans-But-2-ene turned about its C=C in the 3D view stays cis through Optimize, and an
    /// embedding of the edited model (as the ETKDG conformer search does) keeps it cis too.
    #[test]
    fn a_double_bond_turned_by_hand_stays_turned() {
        let mut drawing = chembuider_rs::Molecule::default();
        let points = [[0.0, 0.0], [1.3, -0.75], [2.6, 0.0], [3.9, -0.75]];
        let atoms: Vec<_> = points
            .iter()
            .map(|&p| drawing.add_atom("C".to_owned(), p, 0))
            .collect();
        drawing.add_bond(atoms[0], atoms[1], chembuider_rs::BondOrder::Single);
        drawing.add_bond(atoms[1], atoms[2], chembuider_rs::BondOrder::Double);
        drawing.add_bond(atoms[2], atoms[3], chembuider_rs::BondOrder::Single);
        let mut m = crate::three_d::generate(
            &drawing,
            &chembuider_rs::Config::default(),
            ForceField::Uff,
            Solvation::default(),
        )
        .expect("generate");
        let torsion = |m: &Model3d| {
            let c = edit::coords(m);
            geom::dihedral(c[0], c[1], c[2], c[3])
        };
        assert!(torsion(&m).abs() > 160.0, "drawn trans: {}", torsion(&m));

        let mut edit3d = crate::three_d::Edit3d::default();
        edit3d.picked = vec![1, 2];
        assert!(edit::rotate_picked(&mut m, &mut edit3d, 180.0));
        assert!(torsion(&m).abs() < 20.0, "turned: {}", torsion(&m));

        let relaxed = optimize(
            &m.molfile,
            ForceField::Uff,
            Solvation::default(),
            OPTIMIZE_STEPS,
            &[],
            &[],
            None,
        )
        .unwrap();
        assert!(
            torsion(&relaxed).abs() < 20.0,
            "optimised: {}",
            torsion(&relaxed)
        );
        let embedded = generate(
            &m.molfile,
            ForceField::Uff,
            Solvation::default(),
            GENERATE_STEPS,
            None,
        )
        .unwrap();
        assert!(
            torsion(&embedded).abs() < 20.0,
            "re-embedded: {}",
            torsion(&embedded)
        );
    }

    /// Where the Optimize tests start: acetamide, sodium acetate and ibuprofen as OpenBabel's
    /// builder once placed them.
    const OPTIMIZE_STARTS: [(&str, ForceField, &str); 9] = {
        use ForceField::{Mmff94, Mmff94s, Uff};
        macro_rules! start {
            ($name:literal, $force_field:expr, $file:literal) => {
                (
                    $name,
                    $force_field,
                    include_str!(concat!("../../tests/data/optimize/", $file)),
                )
            };
        }
        [
            start!("acetamide", Mmff94, "acetamide_mmff94.mol"),
            start!("acetamide", Mmff94s, "acetamide_mmff94s.mol"),
            start!("acetamide", Uff, "acetamide_uff.mol"),
            start!("sodium acetate", Mmff94, "sodium_acetate_mmff94.mol"),
            start!("sodium acetate", Mmff94s, "sodium_acetate_mmff94s.mol"),
            start!("sodium acetate", Uff, "sodium_acetate_uff.mol"),
            start!("ibuprofen", Mmff94, "ibuprofen_mmff94.mol"),
            start!("ibuprofen", Mmff94s, "ibuprofen_mmff94s.mol"),
            start!("ibuprofen", Uff, "ibuprofen_uff.mol"),
        ]
    };

    /// Root-mean-square of the force field's gradient (kcal/mol/Å) at the model's own
    /// coordinates, by central differences of the energy.
    fn rms_gradient(model: &Model3d) -> f64 {
        let mol = read(&model.molfile).expect("molfile");
        let field =
            field(&mol, model.force_field, Solvation::default(), &[], &[]).expect("force field");
        let x0: Vec<f64> = model.atoms.iter().flat_map(|a| a.pos).collect();
        let h = 1e-5;
        let mut sum = 0.0;
        for i in 0..x0.len() {
            let mut x = x0.clone();
            x[i] = x0[i] + h;
            let up = field.energy(&x);
            x[i] = x0[i] - h;
            let down = field.energy(&x);
            sum += ((up - down) / (2.0 * h)).powi(2);
        }
        (sum / x0.len() as f64).sqrt()
    }

    /// Optimize finishes the minimisation: it ends at a minimum (a small gradient), within its
    /// steps, lower than it started; a second Optimize hardly moves it; and the energy reported
    /// is the energy of the geometry handed back.
    #[test]
    fn optimize_reaches_the_minimum() {
        for (name, force_field, molfile) in OPTIMIZE_STARTS {
            let what = format!("{name} under {force_field}");
            let model = model_from_molfile(molfile, force_field);
            let once = optimize(
                &model.molfile,
                force_field,
                Solvation::default(),
                OPTIMIZE_STEPS,
                &[],
                &[],
                None,
            )
            .unwrap();
            let twice = optimize(
                &once.molfile,
                force_field,
                Solvation::default(),
                OPTIMIZE_STEPS,
                &[],
                &[],
                None,
            )
            .unwrap();
            assert!(
                once.energy <= model.energy + 1e-6,
                "{what}: E rose {} -> {}",
                model.energy,
                once.energy
            );
            let at = energy(&once.molfile, force_field, Solvation::default(), &[]).unwrap();
            assert!(
                (at - once.energy).abs() < 1e-2,
                "{what}: {at} vs {}",
                once.energy
            );
            let mol = read(&model.molfile).unwrap();
            let Relaxed::Done { converged, .. } = relax(
                &mol,
                &mol.coords,
                force_field,
                Solvation::default(),
                &[],
                &[],
                OPTIMIZE_STEPS,
                None,
            )
            .unwrap() else {
                unreachable!()
            };
            assert!(
                converged,
                "{what}: not at a minimum after {OPTIMIZE_STEPS} steps"
            );
            let g = rms_gradient(&once);
            assert!(g < 0.1, "{what}: RMS gradient {g} after Optimize");
            assert!(
                (once.energy - twice.energy).abs() < 0.02,
                "{what}: a second Optimize still moved E {} -> {}",
                once.energy,
                twice.energy
            );
        }
    }

    #[test]
    fn a_raised_flag_cancels_a_relaxation() {
        let m = pentane();
        let mol = read(&m.molfile).unwrap();
        let cancel = AtomicBool::new(true);
        let kicked: Vec<[f64; 3]> = mol
            .coords
            .iter()
            .enumerate()
            .map(|(i, p)| [p[0] + 0.1 * (i % 3) as f64, p[1], p[2]])
            .collect();
        for force_field in [ForceField::Uff, ForceField::Am1] {
            let relaxed = relax(
                &mol,
                &kicked,
                force_field,
                Solvation::default(),
                &[],
                &[],
                100,
                Some(&cancel),
            )
            .unwrap();
            assert_eq!(relaxed, Relaxed::Cancelled, "{force_field}");
        }
    }

    #[test]
    fn exports_every_format() {
        let m = built("ethanol", ForceField::Mmff94);
        for format in Export3d::ALL {
            let text = export(&m.molfile, format).expect("export");
            assert!(!text.is_empty(), "{format:?}");
        }
    }

    #[test]
    fn hill_formula() {
        let atoms = |symbols: &[&str]| -> Vec<Atom3d> {
            symbols
                .iter()
                .map(|s| Atom3d {
                    element: (*s).to_owned(),
                    pos: [0.0; 3],
                    ..Default::default()
                })
                .collect()
        };
        assert_eq!(formula(&atoms(&["O", "C", "H", "H", "C", "Br"])), "C2H2BrO");
        assert_eq!(formula(&atoms(&["O", "H", "H"])), "H2O");
        assert_eq!(formula(&atoms(&["Na", "Cl"])), "ClNa");
    }

    /// Paclitaxel (taxol): 113 atoms with its hydrogens, a crowded polycyclic core and floppy
    /// side chains, as OpenBabel's builder once placed it.
    const TAXOL_3D: &str = include_str!("../../tests/data/taxol_3d.mol");

    /// A mid-sized molecule relaxes to a minimum within Optimize's steps under MMFF, and a
    /// restrained Optimize holds its restraint.
    #[test]
    fn relaxes_a_mid_sized_molecule_under_mmff() {
        for force_field in [ForceField::Mmff94, ForceField::Mmff94s] {
            let start = model_from_molfile(TAXOL_3D, force_field);
            assert_eq!(start.atoms.len(), 113);
            let mol = read(TAXOL_3D).unwrap();
            let Relaxed::Done {
                energy, converged, ..
            } = relax(
                &mol,
                &mol.coords,
                force_field,
                Solvation::default(),
                &[],
                &[],
                OPTIMIZE_STEPS,
                None,
            )
            .unwrap()
            else {
                unreachable!()
            };
            assert!(converged, "taxol under {force_field}: not converged");
            assert!(energy < start.energy, "taxol under {force_field}");

            let ends = [0, 22];
            let target = start.distance(ends[0], ends[1]) + 0.1;
            let out = optimize(
                TAXOL_3D,
                force_field,
                Solvation::default(),
                OPTIMIZE_STEPS,
                &[Constraint::Distance(ends, target)],
                &[],
                None,
            )
            .unwrap();
            let at = out.distance(ends[0], ends[1]);
            assert!(
                (at - target).abs() < 0.01,
                "{force_field}: {at}, restrained to {target}"
            );
        }
    }

    /// Sodium acetate as OpenBabel's builder once placed it under MMFF94: an ion pair, whose
    /// energy is mostly the charges' attraction.
    const SODIUM_ACETATE: &str =
        include_str!("../../tests/data/optimize/sodium_acetate_mmff94.mol");

    fn in_water(distance_dependent: bool) -> Solvation {
        Solvation {
            solvent: super::super::Solvent::Water,
            distance_dependent,
        }
    }

    /// The library's MMFF94 as the app sets it up, with the dielectric given.
    fn direct_mmff94(model: DielectricModel, constant: f64) -> MmffBuilder {
        MmffBuilder {
            dielectric_constant: constant,
            dielectric_model: model,
            nonbonded_thresh: NO_CUTOFF,
            ignore_interfrag_interactions: false,
            ..MmffBuilder::default()
        }
    }

    /// A solvent screens MMFF's charges exactly as the library's own dielectric settings do,
    /// constant or distance-dependent, and a vacuum is MMFF as the library defaults it.
    #[test]
    fn a_solvent_screens_the_charges_as_the_library_does() {
        let mol = read(SODIUM_ACETATE).unwrap();
        let coords = mol.flat_coords();
        let direct = |model, constant| {
            direct_mmff94(model, constant)
                .build_dyn(&mol, &[])
                .expect("MMFF94")
                .energy(&coords)
        };
        let vacuum = energy(
            SODIUM_ACETATE,
            ForceField::Mmff94,
            Solvation::default(),
            &[],
        )
        .unwrap();
        assert!(
            (vacuum - direct(DielectricModel::Constant, 1.0)).abs() < 1e-9,
            "a vacuum is MMFF's own: {vacuum}"
        );
        for (distance_dependent, model) in [
            (false, DielectricModel::Constant),
            (true, DielectricModel::Distance),
        ] {
            let ours = energy(
                SODIUM_ACETATE,
                ForceField::Mmff94,
                in_water(distance_dependent),
                &[],
            )
            .unwrap();
            let theirs = direct(model, 78.4);
            assert!(
                (ours - theirs).abs() < 1e-9,
                "{model:?}: {ours} vs the library's {theirs}"
            );
            // The ion pair's attraction, screened 78.4 times over.
            assert!(
                ours - vacuum > 10.0,
                "{model:?}: in water {ours}, in a vacuum {vacuum}"
            );
        }
    }

    /// UFF has no electrostatics: a solvent changes no energy under it, and a model made
    /// under it says it was made in a vacuum; under MMFF the model says which solvent, and its
    /// energy is that solvent's.
    #[test]
    fn a_solvent_is_recorded_only_where_it_applies() {
        let start = include_str!("../../tests/data/optimize/sodium_acetate_uff.mol");
        for solvation in [in_water(false), in_water(true)] {
            assert_eq!(
                energy(start, ForceField::Uff, solvation, &[]).unwrap(),
                energy(start, ForceField::Uff, Solvation::default(), &[]).unwrap()
            );
        }
        let out = optimize(
            start,
            ForceField::Uff,
            in_water(false),
            OPTIMIZE_STEPS,
            &[],
            &[],
            None,
        )
        .unwrap();
        assert!(out.solvation.is_vacuum(), "{:?}", out.solvation);

        let out = optimize(
            SODIUM_ACETATE,
            ForceField::Mmff94,
            in_water(false),
            OPTIMIZE_STEPS,
            &[],
            &[],
            None,
        )
        .unwrap();
        assert_eq!(out.solvation, in_water(false));
        let at = energy(&out.molfile, ForceField::Mmff94, in_water(false), &[]).unwrap();
        assert!((at - out.energy).abs() < 1e-2, "{at} vs {}", out.energy);
    }

    /// A soft-core build in water ends with the energy of the force field in water: the
    /// solvent reaches its last, ordinary minimisation.
    #[test]
    fn a_soft_core_build_in_water_ends_in_water() {
        let mol = read(SODIUM_ACETATE).unwrap();
        assert_eq!(fragment_count(&mol), 2);
        let water = in_water(false);
        let Relaxed::Done { coords, energy, .. } = soft_core(
            &mol,
            &mol.coords,
            ForceField::Mmff94,
            water,
            &[],
            &[],
            OPTIMIZE_STEPS,
            None,
            &mut |_| {},
        )
        .unwrap() else {
            unreachable!("nothing raises the flag")
        };
        let flat: Vec<f64> = coords.iter().flatten().copied().collect();
        let in_water = field(&mol, ForceField::Mmff94, water, &[], &[])
            .unwrap()
            .energy(&flat);
        let in_vacuum = field(&mol, ForceField::Mmff94, Solvation::default(), &[], &[])
            .unwrap()
            .energy(&flat);
        assert!(
            (energy - in_water).abs() < 1e-6,
            "{energy} vs {in_water} in water"
        );
        assert!(
            (energy - in_vacuum).abs() > 1.0,
            "{energy} vs {in_vacuum} in a vacuum"
        );
    }

    /// AM1 ends at a minimum lower than it started, and the energy reported is the library's
    /// heat of formation there.
    #[test]
    fn am1_optimises_to_a_minimum() {
        let mut mol = read(OPTIMIZE_STARTS[0].2).unwrap();
        let am1 = Am1Builder::default();
        let start = single_point(&mol, &am1).unwrap().heat_of_formation;
        let vacuum = Solvation::default();
        let from = mol.coords.clone();
        let steps = OPTIMIZE_STEPS;
        let done = relax(&mol, &from, ForceField::Am1, vacuum, &[], &[], steps, None).unwrap();
        let Relaxed::Done {
            coords,
            energy,
            converged,
        } = done
        else {
            unreachable!()
        };
        assert!(converged);
        assert!(energy < start - 0.1, "{start} -> {energy}");
        mol.coords = coords;
        let at = single_point(&mol, &am1).unwrap();
        assert!((at.heat_of_formation - energy).abs() < 1e-6);
        let gradient = at.gradient.iter().flatten().map(|g| g * g).sum::<f64>();
        assert!(gradient.sqrt() < 0.1, "|g| = {}", gradient.sqrt());
    }

    /// AM1's minimiser holds a stiff dihedral and a fixed atom, and still ends converged; the
    /// energy is AM1's own, the restraint's penalty left out.
    #[test]
    fn am1_holds_restraints() {
        let mut mol = read(&pentane().molfile).unwrap();
        let held = [Constraint::Torsion([0, 1, 2, 3], 75.0), Constraint::Fix(1)];
        let vacuum = Solvation::default();
        let from = mol.coords.clone();
        let steps = OPTIMIZE_STEPS;
        let done = relax(
            &mol,
            &from,
            ForceField::Am1,
            vacuum,
            &held,
            &[],
            steps,
            None,
        )
        .unwrap();
        let Relaxed::Done {
            coords: c,
            energy,
            converged,
        } = done
        else {
            unreachable!()
        };
        assert!(converged);
        let at = geom::dihedral(c[0], c[1], c[2], c[3]);
        assert!((at - 75.0).abs() < 0.1, "{at}");
        assert!(geom::distance(c[1], from[1]) < 1e-9);
        mol.coords = c;
        let own = single_point(&mol, &Am1Builder::default()).unwrap();
        assert!((own.heat_of_formation - energy).abs() < 1e-6);
    }

    /// AM1 refuses, before anything is computed, an element it has no parameters for, hydrogens
    /// left out, and an odd number of electrons in any one molecule.
    #[test]
    fn am1_refuses_what_it_cannot_take() {
        let refused = Err(Error::ForceField(ForceField::Am1));
        let check = |mol: &Molecule| check(mol, ForceField::Am1);
        let salt = OPTIMIZE_STARTS[3].2;
        assert_eq!(check(&read(salt).unwrap()), refused);
        let model = model_from_molfile(salt, ForceField::Uff);
        let relaxed = crate::three_d::optimize(&model, ForceField::Am1, Solvation::default());
        assert_eq!(relaxed.unwrap().force_field, ForceField::Uff);

        assert_eq!(check(&read(drawing("ethanol")).unwrap()), refused);

        let waters = read(&two_waters().molfile).unwrap();
        assert_eq!(check(&waters), Ok(()));
        let mut radical = waters.clone();
        radical.atom_mut(0).formal_charge = 1;
        assert_eq!(check(&radical), refused);
        // Two radicals have an even number of electrons between them.
        radical.atom_mut(3).formal_charge = 1;
        assert_eq!(check(&radical), refused);
        assert!(
            energy(
                drawing("ethanol"),
                ForceField::Am1,
                Solvation::default(),
                &[]
            )
            .is_err()
        );
    }

    /// A soft-core build under AM1 takes its steps under MMFF94 and ends at AM1's minimum.
    #[test]
    fn a_soft_core_build_ends_under_am1() {
        let mol = read(&two_waters().molfile).unwrap();
        let mut stages = 0;
        let done = soft_core(
            &mol,
            &mol.coords,
            ForceField::Am1,
            Solvation::default(),
            &[],
            &[],
            OPTIMIZE_STEPS,
            None,
            &mut |_| stages += 1,
        )
        .unwrap();
        let Relaxed::Done { coords, energy, .. } = done else {
            unreachable!()
        };
        assert_eq!(stages, SOFT_CORE_STEPS + 1);
        let mut placed = mol.clone();
        placed.coords = coords;
        let at = single_point(&placed, &Am1Builder::default()).unwrap();
        assert!((at.heat_of_formation - energy).abs() < 1e-6);
    }
}
