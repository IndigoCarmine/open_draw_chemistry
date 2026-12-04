//! Splits a molecule into the groups of Sauer et al.'s homosegmented GC-PC-SAFT (CH3, CH2,
//! CH_arom, OH, …), the input [`super::estimate`] needs.
//!
//! The groups and their SMARTS are feos's own (`parameters/pcsaft/sauer2014_smarts.json`,
//! copied verbatim into `assets/thermo/`), and the matching is a port of feos's
//! `fragment_molecule` (`py-feos/src/parameter/fragmentation.rs`, v0.11.0), with
//! molecule_optimizer_rs's RDKit-faithful SMARTS engine in place of RDKit:
//!
//! 1. every group's unique matches, cut to its `max` first ones;
//! 2. a one-atom match on an atom that is part of a larger match is dropped (Sauer's ether
//!    groups `OCH3`/`OCH2` overlap the `CH3`/`CH2` ones);
//! 3. every heavy atom must then be in exactly one match.
//!
//! The method's own gaps are kept: ethane, methanol and methylamine (their groups exclude
//! them), secondary and tertiary alcohols and phenols (`OH` is only on a CH2), ring carbonyls,
//! and any element but C, H, O and N have no groups.

use std::collections::{BTreeSet, HashSet};
use std::sync::LazyLock;

use molecule_optimizer_rs::Molecule;
use molecule_optimizer_rs::smarts::Smarts;
use serde::Deserialize;

/// feos's SMARTS for the groups of Sauer et al. 2014.
const SMARTS_JSON: &str = include_str!("../../assets/thermo/sauer2014_smarts.json");

/// One record of [`SMARTS_JSON`].
#[derive(Deserialize)]
struct SmartsRecord {
    group: String,
    smarts: String,
    max: Option<usize>,
}

/// A group and the pattern its atoms match.
struct Group {
    name: String,
    smarts: Smarts,
    max: Option<usize>,
}

/// The groups, in the file's order (which is also the order [`assign`] reports them in).
static GROUPS: LazyLock<Vec<Group>> = LazyLock::new(|| {
    let records: Vec<SmartsRecord> =
        serde_json::from_str(SMARTS_JSON).expect("the embedded SMARTS table is valid JSON");
    records
        .into_iter()
        .map(|r| Group {
            smarts: Smarts::parse(&r.smarts)
                .unwrap_or_else(|e| panic!("the SMARTS of group {} parses: {e}", r.group)),
            name: r.group,
            max: r.max,
        })
        .collect()
});

/// The elements the groups are made of.
const ELEMENTS: [u8; 4] = [1, 6, 7, 8];

/// Why a molecule cannot be split into groups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssignError {
    /// Elements no group has, sorted.
    Elements(Vec<String>),
    /// An atom with a formal charge.
    Charged,
    /// An atom with unpaired electrons.
    Radical,
    /// Heavy atoms that no group covers: their element symbols, sorted, each once.
    Uncovered(Vec<String>),
    /// An atom that two groups claim.
    Overlap,
}

/// The groups `mol` is made of, as (group name, count) in the table's order, groups that do
/// not occur left out. `mol` must be sanitized (implicit hydrogens, rings and aromaticity
/// perceived, as `io::read_molfile` leaves it); hydrogens drawn as atoms are allowed.
pub fn assign(mol: &Molecule) -> Result<Vec<(String, usize)>, AssignError> {
    let atoms = mol.atoms();
    let foreign: BTreeSet<String> = atoms
        .iter()
        .filter(|a| !ELEMENTS.contains(&a.atomic_num))
        .map(|a| a.symbol().to_owned())
        .collect();
    if !foreign.is_empty() {
        return Err(AssignError::Elements(foreign.into_iter().collect()));
    }
    // The SMARTS do not look at charges or radicals: refuse them before a CH2• passes as =CH.
    if atoms.iter().any(|a| a.formal_charge != 0) {
        return Err(AssignError::Charged);
    }
    if atoms.iter().any(|a| a.num_radical_electrons > 0) {
        return Err(AssignError::Radical);
    }

    let mut matches: Vec<Vec<Vec<usize>>> = GROUPS
        .iter()
        .map(|g| {
            let mut m = g.smarts.find_matches(mol, true);
            if let Some(max) = g.max {
                m.truncate(max);
            }
            m
        })
        .collect();
    let in_larger: HashSet<usize> = matches
        .iter()
        .flatten()
        .filter(|m| m.len() > 1)
        .flatten()
        .copied()
        .collect();
    for group in &mut matches {
        group.retain(|m| !(m.len() == 1 && in_larger.contains(&m[0])));
    }

    let claimed: Vec<usize> = matches.iter().flatten().flatten().copied().collect();
    let covered: HashSet<usize> = claimed.iter().copied().collect();
    if covered.len() != claimed.len() {
        return Err(AssignError::Overlap);
    }
    let uncovered: BTreeSet<String> = atoms
        .iter()
        .enumerate()
        .filter(|(i, a)| a.atomic_num != 1 && !covered.contains(i))
        .map(|(_, a)| a.symbol().to_owned())
        .collect();
    if !uncovered.is_empty() {
        return Err(AssignError::Uncovered(uncovered.into_iter().collect()));
    }

    Ok(GROUPS
        .iter()
        .zip(&matches)
        .filter(|(_, m)| !m.is_empty())
        .map(|(g, m)| (g.name.clone(), m.len()))
        .collect())
}

/// The names of all groups, in the table's order.
#[cfg(test)]
pub(crate) fn names() -> Vec<&'static str> {
    GROUPS.iter().map(|g| g.name.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use molecule_optimizer_rs::io::read_molfile;

    /// `mol` read from SMILES-like hand-made molfile atoms and bonds: (element) and
    /// (begin, end, order) with 1-based atom numbers, as the app's molfile writer gives them.
    fn molecule(atoms: &[&str], bonds: &[(usize, usize, u8)]) -> Molecule {
        let mut text = String::from("\n  test\n\n");
        text.push_str(&format!(
            "{:>3}{:>3}  0  0  0  0  0  0  0  0999 V2000\n",
            atoms.len(),
            bonds.len()
        ));
        for (i, element) in atoms.iter().enumerate() {
            text.push_str(&format!(
                "{:>10.4}{:>10.4}{:>10.4} {:<3} 0  0  0  0  0  0  0  0  0  0  0  0\n",
                i as f64 * 1.5,
                0.0,
                0.0,
                element
            ));
        }
        for (a, b, order) in bonds {
            text.push_str(&format!("{a:>3}{b:>3}{order:>3}  0\n"));
        }
        text.push_str("M  END\n");
        read_molfile(&text).unwrap()
    }

    fn chain(elements: &[&str]) -> Molecule {
        let bonds: Vec<_> = (1..elements.len()).map(|i| (i, i + 1, 1)).collect();
        molecule(elements, &bonds)
    }

    fn groups(pairs: &[(&str, usize)]) -> Vec<(String, usize)> {
        let mut out: Vec<(String, usize)> =
            pairs.iter().map(|(g, n)| (g.to_string(), *n)).collect();
        let order = names();
        out.sort_by_key(|(g, _)| order.iter().position(|n| n == g));
        out
    }

    #[test]
    fn every_group_parses_and_has_parameters() {
        let names = names();
        assert_eq!(names.len(), 22);
        let parameters: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../../assets/thermo/sauer2014_homo.json")).unwrap();
        let ids: Vec<&str> = parameters
            .iter()
            .map(|p| p["identifier"].as_str().unwrap())
            .collect();
        for name in names {
            assert!(ids.contains(&name), "{name} has no parameters");
        }
    }

    #[test]
    fn alkanes() {
        let hexane = chain(&["C"; 6]);
        assert_eq!(assign(&hexane), Ok(groups(&[("CH3", 2), ("CH2", 4)])));
        // Isobutane: a CH.
        let isobutane = molecule(&["C", "C", "C", "C"], &[(1, 2, 1), (2, 3, 1), (2, 4, 1)]);
        assert_eq!(assign(&isobutane), Ok(groups(&[("CH3", 3), (">CH", 1)])));
    }

    #[test]
    fn rings() {
        let ring: Vec<_> = (1..=6).map(|i| (i, i % 6 + 1, 1)).collect();
        let cyclohexane = molecule(&["C"; 6], &ring);
        assert_eq!(assign(&cyclohexane), Ok(groups(&[("CH2_hex", 6)])));

        // Toluene, drawn in Kekulé form as the editor stores it.
        let toluene = molecule(
            &["C", "C", "C", "C", "C", "C", "C"],
            &[
                (1, 2, 2),
                (2, 3, 1),
                (3, 4, 2),
                (4, 5, 1),
                (5, 6, 2),
                (6, 1, 1),
                (1, 7, 1),
            ],
        );
        assert_eq!(
            assign(&toluene),
            Ok(groups(&[("CH3", 1), ("CH_arom", 5), ("C_arom", 1)]))
        );
    }

    #[test]
    fn oxygen_groups() {
        let ethanol = chain(&["C", "C", "O"]);
        assert_eq!(
            assign(&ethanol),
            Ok(groups(&[("CH3", 1), ("CH2", 1), ("OH", 1)]))
        );

        let acetone = molecule(&["C", "C", "C", "O"], &[(1, 2, 1), (2, 3, 1), (2, 4, 2)]);
        assert_eq!(assign(&acetone), Ok(groups(&[("CH3", 2), (">C=O", 1)])));

        // Diethyl ether: OCH2 takes one CH2 (its `max` breaks the symmetry), CH2 the other.
        let ether = chain(&["C", "C", "O", "C", "C"]);
        assert_eq!(
            assign(&ether),
            Ok(groups(&[("CH3", 2), ("CH2", 1), ("OCH2", 1)]))
        );

        // Methyl acetate: CH3–C(=O)–O–CH3.
        let ester = molecule(
            &["C", "C", "O", "O", "C"],
            &[(1, 2, 1), (2, 3, 2), (2, 4, 1), (4, 5, 1)],
        );
        assert_eq!(assign(&ester), Ok(groups(&[("CH3", 2), ("COO", 1)])));
    }

    #[test]
    fn drawn_hydrogens_are_allowed() {
        // Propane with every hydrogen of the middle carbon drawn.
        let propane = molecule(
            &["C", "C", "C", "H", "H"],
            &[(1, 2, 1), (2, 3, 1), (2, 4, 1), (2, 5, 1)],
        );
        assert_eq!(assign(&propane), Ok(groups(&[("CH3", 2), ("CH2", 1)])));
    }

    #[test]
    fn what_the_groups_do_not_cover_is_refused() {
        // Ethane and methanol are excluded by the CH3 group on purpose.
        assert_eq!(
            assign(&chain(&["C", "C"])),
            Err(AssignError::Uncovered(vec!["C".into()]))
        );
        // A secondary alcohol: OH is only on a CH2.
        let propan2ol = molecule(&["C", "C", "C", "O"], &[(1, 2, 1), (2, 3, 1), (2, 4, 1)]);
        assert_eq!(
            assign(&propan2ol),
            Err(AssignError::Uncovered(vec!["O".into()]))
        );
        assert_eq!(
            assign(&chain(&["C", "C", "Cl"])),
            Err(AssignError::Elements(vec!["Cl".into()]))
        );
    }

    #[test]
    fn charges_are_refused() {
        let mut text = String::from("\n  test\n\n  3  2  0  0  0  0  0  0  0  0999 V2000\n");
        for (i, e) in ["C", "C", "O"].iter().enumerate() {
            text.push_str(&format!(
                "{:>10.4}{:>10.4}{:>10.4} {:<3} 0  0  0  0  0  0  0  0  0  0  0  0\n",
                i as f64 * 1.5,
                0.0,
                0.0,
                e
            ));
        }
        text.push_str("  1  2  1  0\n  2  3  1  0\nM  CHG  1   3  -1\nM  END\n");
        let ethoxide = read_molfile(&text).unwrap();
        assert_eq!(assign(&ethoxide), Err(AssignError::Charged));
    }
}
