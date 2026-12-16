//! Physical-property estimates for the 解析 panel: the critical point, the normal boiling point,
//! and the vapour pressure, liquid density and enthalpy of vaporisation at 25 °C.
//!
//! They come from **homosegmented group-contribution PC-SAFT** (Sauer, Stavrou & Gross, *Ind.
//! Eng. Chem. Res.* 2014, 53, 14854, doi:10.1021/ie502203w) as implemented by
//! [feos](https://github.com/feos-org/feos): the drawing is split into the method's groups
//! ([`groups::assign`]), the groups' parameters are combined into one PC-SAFT pure-component
//! record, and feos's solvers do the rest. The parameters and SMARTS are feos's own files,
//! copied into `assets/thermo/` (see the README there). They are estimates, not measured
//! values: expect a few per cent on boiling points and critical temperatures of the
//! molecules the method was fitted to.
//!
//! The homosegmented method only counts groups, so bonds play no part past the assignment.
//! Only one molecule is estimated at a time (no mixtures).

pub mod groups;

use chembuider_rs::Config;
use feos::core::parameter::{Identifier, PureRecord, SegmentRecord};
use feos::core::{FeosError, PhaseEquilibrium, SolverOptions, State};
use feos::pcsaft::{PcSaft, PcSaftAssociationRecord, PcSaftParameters, PcSaftRecord};
use quantity::{ATM, JOULE, KELVIN, KILOGRAM, METER, MOL, PASCAL};

use crate::three_d::molfile;
use groups::AssignError;

/// feos's PC-SAFT parameters of the groups of Sauer et al. 2014.
const PARAMETERS_JSON: &str = include_str!("../../assets/thermo/sauer2014_homo.json");

type Segment = SegmentRecord<PcSaftRecord, PcSaftAssociationRecord>;

/// The temperature of the "at 25 °C" values, in kelvin.
pub const ROOM_TEMPERATURE: f64 = 298.15;

/// Why one value could not be had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// There is no liquid–vapour equilibrium there: above the critical point.
    Supercritical,
    /// The solver did not find it.
    NotConverged,
}

/// The critical point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Critical {
    /// K
    pub temperature: f64,
    /// Pa
    pub pressure: f64,
    /// kg/m³
    pub density: f64,
}

/// The liquid–vapour equilibrium at [`ROOM_TEMPERATURE`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Saturation {
    /// Pa
    pub vapor_pressure: f64,
    /// kg/m³, of the saturated liquid
    pub liquid_density: f64,
    /// J/mol
    pub enthalpy_of_vaporization: f64,
}

/// The estimates for one molecule. Each value is tried on its own, so one that fails leaves
/// the others.
#[derive(Debug, Clone, PartialEq)]
pub struct Properties {
    /// The groups the molecule was split into, as (group, count).
    pub groups: Vec<(String, usize)>,
    pub critical: Result<Critical, Failure>,
    /// K, at 1 atm
    pub boiling_point: Result<f64, Failure>,
    pub at_room_temperature: Result<Saturation, Failure>,
}

/// Why there are no estimates for a molecule.
#[derive(Debug, Clone, PartialEq)]
pub enum Unsupported {
    /// The drawing could not be made into a molecule (unknown labels, say).
    Structure(String),
    /// More than one molecule is selected.
    SeveralMolecules,
    Groups(AssignError),
    /// The groups add up to less than one PC-SAFT segment.
    TooSmall,
}

impl Unsupported {
    /// A short, translated reason.
    pub fn reason(&self) -> String {
        match self {
            Unsupported::Structure(reason) => reason.clone(),
            Unsupported::SeveralMolecules => t!("thermo.error.several_molecules").to_owned(),
            Unsupported::Groups(AssignError::Elements(elements)) => t!(
                "thermo.error.elements",
                elements = elements.join(t!("thermo.error.list_separator"))
            ),
            Unsupported::Groups(AssignError::Charged) => t!("thermo.error.charged").to_owned(),
            Unsupported::Groups(AssignError::Radical) => t!("thermo.error.radical").to_owned(),
            Unsupported::Groups(AssignError::Uncovered(elements)) => t!(
                "thermo.error.uncovered",
                elements = elements.join(t!("thermo.error.list_separator"))
            ),
            Unsupported::Groups(AssignError::Overlap) => t!("thermo.error.overlap").to_owned(),
            Unsupported::TooSmall => t!("thermo.error.too_small").to_owned(),
        }
    }
}

/// The estimates for `mol` (the analysed structures, as [`crate::smiles::target`] gives
/// them), or a short reason why there are none. Takes a moment: call it off the UI thread.
pub fn compute(mol: &chembuider_rs::Molecule, config: &Config) -> Result<Properties, String> {
    perceive(mol, config)
        .and_then(|m| groups::assign(&m).map_err(Unsupported::Groups))
        .and_then(|groups| estimate(&groups))
        .map_err(|e| e.reason())
}

/// `mol` as a sanitized molecule (implicit hydrogens, rings, aromaticity), through the same
/// molfile the 3D builder reads.
fn perceive(
    mol: &chembuider_rs::Molecule,
    config: &Config,
) -> Result<molecule_optimizer_rs::Molecule, Unsupported> {
    let text =
        molfile::to_molfile(mol, config).map_err(|e| Unsupported::Structure(e.to_string()))?;
    let mol = molecule_optimizer_rs::io::read_molfile(&text)
        .map_err(|_| Unsupported::Structure(crate::three_d::Error::Unreadable.to_string()))?;
    if mol.fragments().len() > 1 {
        return Err(Unsupported::SeveralMolecules);
    }
    Ok(mol)
}

/// The group parameters, by name.
fn segments() -> &'static [Segment] {
    static SEGMENTS: std::sync::LazyLock<Vec<Segment>> = std::sync::LazyLock::new(|| {
        serde_json::from_str(PARAMETERS_JSON).expect("the embedded group parameters are valid")
    });
    &SEGMENTS
}

/// The PC-SAFT model of a molecule made of `groups`.
fn eos(groups: &[(String, usize)]) -> Result<PcSaft, Unsupported> {
    let records = groups
        .iter()
        .map(|(name, count)| {
            segments()
                .iter()
                .find(|s| &s.identifier == name)
                .map(|s| (s.clone(), *count as f64))
                .ok_or(Unsupported::TooSmall)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let record = PureRecord::from_segments(Identifier::default(), records)
        .map_err(|_| Unsupported::TooSmall)?;
    let m = &record.model_record;
    // A chain of less than one segment has no meaning in PC-SAFT (its chain term turns
    // positive); the method's smallest molecules are propane-sized.
    let sane = m.m >= 1.0
        && m.sigma.is_finite()
        && m.sigma > 0.0
        && m.epsilon_k.is_finite()
        && m.epsilon_k > 0.0;
    if !sane {
        return Err(Unsupported::TooSmall);
    }
    let parameters = PcSaftParameters::new_pure(record).map_err(|_| Unsupported::TooSmall)?;
    Ok(PcSaft::new(parameters))
}

/// The estimates for a molecule made of `groups` (as [`groups::assign`] gives them).
pub fn estimate(groups: &[(String, usize)]) -> Result<Properties, Unsupported> {
    if groups.is_empty() {
        return Err(Unsupported::TooSmall);
    }
    let model = eos(groups)?;
    // feos's solvers take the model through anything that dereferences to it.
    let eos = &model;
    let options = SolverOptions::default();

    let critical = State::critical_point(&eos, (), None, None, options)
        .map_err(failure)
        .and_then(|cp| {
            finite(Critical {
                temperature: cp.temperature.convert_into(KELVIN),
                pressure: cp
                    .pressure(feos::core::Contributions::Total)
                    .convert_into(PASCAL),
                density: cp.mass_density().convert_into(KILOGRAM / METER.powi::<3>()),
            })
        });

    let boiling_point = match critical {
        Ok(c) if c.pressure <= ATM.convert_into(PASCAL) => Err(Failure::Supercritical),
        _ => PhaseEquilibrium::pure(&eos, ATM, None, options)
            .map_err(failure)
            .and_then(|vle| finite_value(vle.vapor().temperature.convert_into(KELVIN))),
    };

    let at_room_temperature = match critical {
        Ok(c) if c.temperature <= ROOM_TEMPERATURE => Err(Failure::Supercritical),
        _ => PhaseEquilibrium::pure(&eos, ROOM_TEMPERATURE * KELVIN, None, options)
            .map_err(failure)
            .and_then(|vle| {
                // For a pure fluid at one temperature the ideal-gas parts of the two phases'
                // enthalpies are equal, so the residual ones give the difference exactly.
                let dh =
                    vle.vapor().residual_molar_enthalpy() - vle.liquid().residual_molar_enthalpy();
                finite(Saturation {
                    vapor_pressure: vle
                        .vapor()
                        .pressure(feos::core::Contributions::Total)
                        .convert_into(PASCAL),
                    liquid_density: vle
                        .liquid()
                        .mass_density()
                        .convert_into(KILOGRAM / METER.powi::<3>()),
                    enthalpy_of_vaporization: dh.convert_into(JOULE / MOL),
                })
            }),
    };

    Ok(Properties {
        groups: groups.to_vec(),
        critical,
        boiling_point,
        at_room_temperature,
    })
}

fn failure(error: FeosError) -> Failure {
    match error {
        FeosError::SuperCritical => Failure::Supercritical,
        _ => Failure::NotConverged,
    }
}

fn finite_value(x: f64) -> Result<f64, Failure> {
    if x.is_finite() && x > 0.0 {
        Ok(x)
    } else {
        Err(Failure::NotConverged)
    }
}

/// Values that are all finite and positive, or a failure: a solver that "converged" to
/// nonsense is not shown.
trait Finite: Sized {
    fn values(&self) -> Vec<f64>;
}

impl Finite for Critical {
    fn values(&self) -> Vec<f64> {
        vec![self.temperature, self.pressure, self.density]
    }
}

impl Finite for Saturation {
    fn values(&self) -> Vec<f64> {
        vec![
            self.vapor_pressure,
            self.liquid_density,
            self.enthalpy_of_vaporization,
        ]
    }
}

fn finite<T: Finite>(x: T) -> Result<T, Failure> {
    if x.values().iter().all(|v| v.is_finite() && *v > 0.0) {
        Ok(x)
    } else {
        Err(Failure::NotConverged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups(pairs: &[(&str, usize)]) -> Vec<(String, usize)> {
        pairs.iter().map(|(g, n)| (g.to_string(), *n)).collect()
    }

    fn within(name: &str, value: f64, range: std::ops::RangeInclusive<f64>) {
        assert!(range.contains(&value), "{name} = {value}, not in {range:?}");
    }

    #[test]
    fn n_hexane_is_close_to_experiment() {
        let p = estimate(&groups(&[("CH3", 2), ("CH2", 4)])).unwrap();
        // Experiment: Tb 341.9 K, Tc 507.6 K, pc 3.03 MPa, psat(25 °C) 20.2 kPa,
        // ρL 655 kg/m³, ΔHvap(25 °C) 31.6 kJ/mol.
        within("Tb", p.boiling_point.unwrap(), 335.0..=350.0);
        let c = p.critical.unwrap();
        within("Tc", c.temperature, 505.0..=532.0);
        within("pc", c.pressure, 2.8e6..=3.7e6);
        within("ρc", c.density, 180.0..=300.0);
        let s = p.at_room_temperature.unwrap();
        within("psat", s.vapor_pressure, 15e3..=25e3);
        within("ρL", s.liquid_density, 630.0..=685.0);
        within("ΔHvap", s.enthalpy_of_vaporization, 29e3..=34e3);
    }

    #[test]
    fn boiling_points_of_other_families() {
        let tb = |g: &[(&str, usize)]| estimate(&groups(g)).unwrap().boiling_point.unwrap();
        // Ethanol 351.4 K, toluene 383.8 K, acetone 329.2 K, cyclohexane 353.9 K.
        within(
            "ethanol",
            tb(&[("CH3", 1), ("CH2", 1), ("OH", 1)]),
            338.0..=365.0,
        );
        within(
            "toluene",
            tb(&[("CH3", 1), ("CH_arom", 5), ("C_arom", 1)]),
            372.0..=395.0,
        );
        within("acetone", tb(&[("CH3", 2), (">C=O", 1)]), 318.0..=340.0);
        within("cyclohexane", tb(&[("CH2_hex", 6)]), 343.0..=365.0);
    }

    #[test]
    fn a_gas_at_room_temperature_still_has_a_saturation_row() {
        // Propane: Tc 369.8 K (PC-SAFT puts it a few per cent high), above 25 °C, so there
        // is an equilibrium there.
        let p = estimate(&groups(&[("CH3", 2), ("CH2", 1)])).unwrap();
        within("Tc", p.critical.unwrap().temperature, 365.0..=390.0);
        assert!(p.at_room_temperature.is_ok());
    }

    #[test]
    fn too_small_molecules_are_refused() {
        assert_eq!(estimate(&groups(&[("CH3", 1)])), Err(Unsupported::TooSmall));
        assert_eq!(estimate(&[]), Err(Unsupported::TooSmall));
    }
}
