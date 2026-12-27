//! AM1-BCC partial charges for GAFF and GAFF2, which come without charges of their own.
//!
//! The charges are a molecule's own: each bonded fragment gets its charges alone, so an ion
//! pair's ions keep whole charges and a stack's copies share one calculation. They are worked
//! out on a conformer built from the molecule's bonds alone (always the same one), not on the
//! geometry at hand: the same molecule then has the same charges, and its conformers, scan
//! points and dimers comparable energies, whatever they start from and whenever they are run.
//!
//! The AM1 calculation is slow (a second for 30 atoms, a minute for 90), so the charges are
//! kept for as long as the app runs, and must be asked for off the UI thread. [`check`] is the
//! quick part: whether the method has parameters for the structure.

use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::atomic::AtomicBool;
use std::sync::{LazyLock, Mutex};

use molecule_optimizer_rs::calc::{self, OptimizeOptions};
use molecule_optimizer_rs::mopac::{Am1Builder, am1_bcc_charges, bond_charge_corrections};
use molecule_optimizer_rs::optim::{IterationInfo, MinimizeOptions, MinimizeStatus};
use molecule_optimizer_rs::{BondOrder, Molecule};

use super::engine;

/// The iterations spent on bringing the conformer near its minimum before AM1 takes over,
/// whose every step is far dearer.
const PRE_RELAX_STEPS: u32 = 500;

/// No charges: AM1-BCC has no parameters for the molecule, or its calculation failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Unavailable;

/// A molecule as its charges depend on it: elements and formal charges, and the bonds.
type Key = (Vec<(u8, i8)>, Vec<(usize, usize, u8)>);

/// A molecule's charges (e) in the order of its atoms.
type Charges = Result<Vec<f64>, Unavailable>;

/// The charges worked out so far. The lock is never held during a calculation: that runs on
/// rayon's threads, one of which could come back for the lock.
static KNOWN: LazyLock<Mutex<HashMap<Key, Charges>>> = LazyLock::new(Mutex::default);

/// Whether every molecule of `mol` can have charges, as far as can be told without computing
/// them.
pub(super) fn check(mol: &Molecule) -> Result<(), Unavailable> {
    fragments(mol)?
        .iter()
        .try_for_each(|(_, molecule)| check_one(molecule))
}

/// The charges (e) of `mol`'s atoms, computed if they are not known yet; `None` when `cancel`
/// was raised meanwhile.
pub(super) fn of(
    mol: &Molecule,
    cancel: Option<&AtomicBool>,
) -> Result<Option<Vec<f64>>, Unavailable> {
    let mut charges = vec![0.0; mol.num_atoms()];
    for (atoms, molecule) in fragments(mol)? {
        let Some(own) = of_one(&molecule, cancel)? else {
            return Ok(None);
        };
        for (&atom, charge) in atoms.iter().zip(own) {
            charges[atom] = charge;
        }
    }
    Ok(Some(charges))
}

/// The molecules of `mol`, each with its atoms' indices in `mol`.
fn fragments(mol: &Molecule) -> Result<Vec<(Vec<usize>, Molecule)>, Unavailable> {
    let mut place = vec![(0, 0); mol.num_atoms()];
    let mut parts: Vec<(Vec<usize>, Molecule)> = Vec::new();
    for (f, atoms) in mol.fragments().into_iter().enumerate() {
        let mut part = Molecule::new();
        for (k, &a) in atoms.iter().enumerate() {
            place[a] = (f, k);
            part.add_atom(mol.atom(a).clone(), mol.coords[a]);
        }
        parts.push((atoms, part));
    }
    for b in mol.bonds() {
        let ((f, begin), (_, end)) = (place[b.begin], place[b.end]);
        let added = parts[f].1.add_bond(begin, end, b.order);
        parts[f].1.bond_mut(added).is_aromatic = b.is_aromatic;
    }
    // Read back, so the chemistry is perceived on the molecule alone.
    parts
        .into_iter()
        .map(|(atoms, part)| {
            let part = engine::read(&engine::molblock(&part, &part.coords));
            part.map(|part| (atoms, part)).map_err(|_| Unavailable)
        })
        .collect()
}

/// A lone ion, whose charge needs no calculation (and has no AM1-BCC parameters).
fn lone_ion(mol: &Molecule) -> Option<f64> {
    (mol.num_atoms() == 1 && !mol.has_hidden_hydrogens())
        .then(|| f64::from(mol.atom(0).formal_charge))
}

/// Whether AM1, which is for closed shells here, takes every molecule of `mol`: none has an odd
/// number of electrons, or hydrogens left out.
pub(super) fn closed_shells(mol: &Molecule) -> bool {
    let electrons = |atoms: &[usize]| -> i32 {
        atoms
            .iter()
            .map(|&i| mol.atom(i))
            .map(|a| i32::from(a.atomic_num) - i32::from(a.formal_charge))
            .sum()
    };
    !mol.has_hidden_hydrogens() && mol.fragments().iter().all(|f| electrons(f) % 2 == 0)
}

fn check_one(mol: &Molecule) -> Result<(), Unavailable> {
    if lone_ion(mol).is_some() {
        return Ok(());
    }
    if !closed_shells(mol) {
        return Err(Unavailable);
    }
    bond_charge_corrections(mol)
        .map(|_| ())
        .map_err(|_| Unavailable)
}

fn key(mol: &Molecule) -> Key {
    let atoms = mol
        .atoms()
        .iter()
        .map(|a| (a.atomic_num, a.formal_charge))
        .collect();
    let mut bonds: Vec<_> = mol
        .bonds()
        .iter()
        .map(|b| {
            let order = match b.order {
                BondOrder::Single => 1,
                BondOrder::Double => 2,
                BondOrder::Triple => 3,
                BondOrder::Aromatic => 4,
                _ => 0,
            };
            (b.begin.min(b.end), b.begin.max(b.end), order)
        })
        .collect();
    bonds.sort_unstable();
    (atoms, bonds)
}

fn of_one(mol: &Molecule, cancel: Option<&AtomicBool>) -> Result<Option<Vec<f64>>, Unavailable> {
    if let Some(charge) = lone_ion(mol) {
        return Ok(Some(vec![charge]));
    }
    let key = key(mol);
    let known = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(charges) = known().get(&key).cloned() {
        return charges.map(Some);
    }
    check_one(mol)?;
    let conformer = own_conformer(mol, cancel);
    if engine::raised(cancel) {
        return Ok(None);
    }
    let charges = match compute(&conformer, cancel) {
        // The conformer built may be one AM1 cannot take; the geometry at hand is another.
        Err(Unavailable) => compute(mol, cancel),
        done => done,
    };
    let charges = match charges {
        Ok(None) => return Ok(None),
        Ok(Some(charges)) => Ok(charges),
        Err(e) => Err(e),
    };
    known().insert(key, charges.clone());
    charges.map(Some)
}

/// `mol` in a conformer that depends on its atoms and bonds only, or as it is when none can be
/// built (or `cancel` was raised, which leaves it anywhere).
fn own_conformer(mol: &Molecule, cancel: Option<&AtomicBool>) -> Molecule {
    let Some(mut built) =
        engine::embed(mol, engine::SEEDS[0], cancel).filter(|b| b.num_atoms() == mol.num_atoms())
    else {
        return mol.clone();
    };
    if let Some(coords) = engine::relax_roughly(&built, &built.coords, &[], PRE_RELAX_STEPS, cancel)
    {
        built.coords = coords;
    }
    let mut placed = mol.clone();
    placed.coords = built.coords;
    placed
}

/// The AM1-BCC charges of `mol` optimised with AM1 from its coordinates.
fn compute(mol: &Molecule, cancel: Option<&AtomicBool>) -> Result<Option<Vec<f64>>, Unavailable> {
    let am1 = Am1Builder::default();
    let mut watch = |_: &IterationInfo<'_>| {
        if engine::raised(cancel) {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    // The library's charges optimise too, but cannot be cancelled: started from this minimum
    // they have next to nothing left to do.
    let options = OptimizeOptions {
        minimize: MinimizeOptions::mopac(),
        ..OptimizeOptions::default()
    };
    let done = calc::optimize::optimize_coords(mol, &mol.coords, &am1, &options, &mut watch)
        .map_err(|_| Unavailable)?;
    match done.status {
        MinimizeStatus::Cancelled => return Ok(None),
        MinimizeStatus::Converged => {}
        _ => return Err(Unavailable),
    }
    let mut placed = mol.clone();
    placed.coords = done.coords;
    let charges = am1_bcc_charges(&placed, &am1).map_err(|_| Unavailable)?;
    if charges.iter().all(|q| q.is_finite()) {
        Ok(Some(charges))
    } else {
        Err(Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str) -> Molecule {
        let path = format!("{}/tests/data/optimize/{name}", env!("CARGO_MANIFEST_DIR"));
        engine::read(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn a_salt_s_ions_keep_whole_charges() {
        let mol = read("sodium_acetate_mmff94.mol");
        check(&mol).unwrap();
        let charges = of(&mol, None).unwrap().unwrap();
        for atoms in mol.fragments() {
            let formal: i32 = atoms
                .iter()
                .map(|&i| i32::from(mol.atom(i).formal_charge))
                .sum();
            let sum: f64 = atoms.iter().map(|&i| charges[i]).sum();
            assert_ne!(formal, 0);
            assert!((sum - f64::from(formal)).abs() < 1e-6, "{sum} for {formal}");
        }
    }

    /// The charges do not depend on the geometry they are asked for at.
    #[test]
    fn a_molecule_s_charges_are_its_own() {
        let mol = read("acetamide_mmff94.mol");
        let from = |mol: &Molecule| compute(&own_conformer(mol, None), None).unwrap().unwrap();
        let mut bent = mol.clone();
        for (i, p) in bent.coords.iter_mut().enumerate() {
            p[i % 3] += 0.2;
        }
        assert_eq!(from(&mol), from(&bent));
        assert!(from(&mol).iter().any(|q| q.abs() > 0.3));
    }

    #[test]
    fn a_cancelled_calculation_gives_nothing_and_is_not_kept() {
        let mut mol = read("butane_mmff94.mol");
        // Its atoms renumbered, so no other test's charges are found.
        let last = mol.num_atoms() - 1;
        let order: Vec<usize> = (0..=last).rev().collect();
        let mut other = Molecule::new();
        for &i in &order {
            other.add_atom(mol.atom(i).clone(), mol.coords[i]);
        }
        for b in mol.bonds() {
            other.add_bond(last - b.begin, last - b.end, b.order);
        }
        mol = engine::read(&engine::molblock(&other, &other.coords)).unwrap();
        assert_eq!(of(&mol, Some(&AtomicBool::new(true))), Ok(None));
        assert!(of(&mol, None).unwrap().is_some());
    }
}
