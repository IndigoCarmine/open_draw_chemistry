//! Between the app's 3D structures and molecule_optimizer_rs's.
//!
//! A [`Model3d`]'s atoms and bonds (an assembly's too) are the structure: there is no other
//! copy of it. What the force fields compute with is made of them here ([`structure`]), and
//! what comes out of the library is taken into them here ([`atoms_of`], [`bonds_of`]), so
//! what an atom or a bond carries has to be added in this file only. A molfile
//! ([`Model3d::molfile`]) is written of them for a file, never kept beside them.

use molecule_optimizer_rs::core::molecule::BondDir;
use molecule_optimizer_rs::{Atom, BondOrder, Molecule, io, perception};

use super::{Atom3d, Bond3d, BondKind, Error, Model3d, ctab};

/// A molfile as a molecule the force fields can type (rings, aromaticity, hybridisation
/// perceived). Hydrogens the molfile leaves implicit stay implicit.
pub(crate) fn read_molfile(molfile: &str) -> Result<Molecule, Error> {
    io::read_molfile(molfile).map_err(|_| Error::Unreadable)
}

/// `atoms` and `bonds` as a molecule the force fields can type, at the atoms' positions.
/// Fails on an element or a bond there cannot be.
pub(crate) fn structure(atoms: &[Atom3d], bonds: &[Bond3d]) -> Result<Molecule, Error> {
    let mut mol = Molecule::new();
    for a in atoms {
        let number = molecule_optimizer_rs::core::atomic_number(&a.element);
        let mut atom = Atom::new(number.ok_or(Error::Unreadable)?);
        atom.formal_charge = a.charge;
        atom.isotope = a.isotope;
        atom.num_radical_electrons = a.radicals;
        mol.add_atom(atom, a.pos);
    }
    for b in bonds {
        if b.begin >= atoms.len() || b.end >= atoms.len() || b.begin == b.end {
            return Err(Error::Unreadable);
        }
        let order = match (b.kind, b.order) {
            (BondKind::Dative, _) => BondOrder::Dative,
            (BondKind::Zero, _) => BondOrder::Zero,
            (_, 2) => BondOrder::Double,
            (_, 3) => BondOrder::Triple,
            (_, 5) => BondOrder::Aromatic,
            _ => BondOrder::Single,
        };
        let added = mol.add_bond(b.begin, b.end, order);
        if b.kind == BondKind::Crossed {
            mol.bond_mut(added).dir = BondDir::Either;
        }
    }
    perception::sanitize(&mut mol).map_err(|_| Error::Unreadable)?;
    Ok(mol)
}

/// `mol` with its chemistry perceived afresh from its elements, charges and bonds alone: for
/// a molecule put together from parts of others, or one whose charges were changed.
pub(crate) fn perceived(mol: &Molecule) -> Result<Molecule, Error> {
    let mut fresh = structure(&atoms_of(mol, &mol.coords), &bonds_of(mol))?;
    fresh.name.clone_from(&mol.name);
    Ok(fresh)
}

/// The atoms of `mol`, at `coords`.
pub(crate) fn atoms_of(mol: &Molecule, coords: &[[f64; 3]]) -> Vec<Atom3d> {
    mol.atoms()
        .iter()
        .zip(coords)
        .map(|(a, &pos)| Atom3d {
            element: a.symbol().to_owned(),
            pos,
            charge: a.formal_charge,
            isotope: a.isotope,
            radicals: a.num_radical_electrons,
        })
        .collect()
}

/// The bonds of `mol`, their orders Kekulé.
pub(crate) fn bonds_of(mol: &Molecule) -> Vec<Bond3d> {
    let kekule = perception::kekulized_copy(mol);
    let mol = kekule.as_ref().unwrap_or(mol);
    mol.bonds()
        .iter()
        .map(|b| Bond3d {
            begin: b.begin,
            end: b.end,
            order: match b.order {
                BondOrder::Double => 2,
                BondOrder::Triple => 3,
                BondOrder::Aromatic => 5,
                BondOrder::Single | BondOrder::Dative | BondOrder::Zero => 1,
            },
            kind: match b.order {
                BondOrder::Dative => BondKind::Dative,
                BondOrder::Zero => BondKind::Zero,
                BondOrder::Double if b.dir == BondDir::Either => BondKind::Crossed,
                _ => BondKind::Plain,
            },
        })
        .collect()
}

/// `atoms` and `bonds` as a 3D molfile called `name`.
fn molfile(name: &str, atoms: &[Atom3d], bonds: &[Bond3d]) -> String {
    ctab::Table {
        name,
        flat: false,
        chiral: false,
        atoms: atoms
            .iter()
            .map(|a| ctab::Atom {
                symbol: &a.element,
                pos: a.pos,
                charge: a.charge,
                isotope: a.isotope,
                radicals: a.radicals,
            })
            .collect(),
        bonds: bonds
            .iter()
            .map(|b| ctab::Bond {
                begin: b.begin,
                end: b.end,
                kind: match (b.kind, b.order) {
                    (BondKind::Dative, _) => 9,
                    (BondKind::Zero, _) => 0,
                    (_, 5) => 4,
                    (_, order) => order.clamp(1, 3),
                },
                stereo: if b.kind == BondKind::Crossed { 3 } else { 0 },
            })
            .collect(),
    }
    .write()
}

/// `mol` at `coords` as a 3D molfile.
pub(crate) fn molblock(mol: &Molecule, coords: &[[f64; 3]]) -> String {
    molfile(&mol.name, &atoms_of(mol, coords), &bonds_of(mol))
}

/// An SD file record of `mol` at `coords` with `extra` data fields.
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

impl Model3d {
    /// The model as the force fields read it.
    pub(crate) fn structure(&self) -> Result<Molecule, Error> {
        let mut mol = structure(&self.atoms, &self.bonds)?;
        mol.name.clone_from(&self.name);
        Ok(mol)
    }

    /// The model as a 3D MDL molfile, for a file: its coordinates are rounded to 4 decimals.
    pub fn molfile(&self) -> String {
        molfile(&self.name, &self.atoms, &self.bonds)
    }

    /// Take from `molfile`, the model's as a file holds it beside the atoms and bonds, what
    /// those of earlier versions leave out: its name, and what is not an element, a position
    /// or a bond order (charges, dative bonds, …). Nothing changes when it cannot be read or
    /// is of other atoms.
    pub(crate) fn complete_from(&mut self, molfile: &str) {
        let Ok(mol) = read_molfile(molfile) else {
            return;
        };
        let atoms = atoms_of(&mol, &mol.coords);
        let same = atoms.len() == self.atoms.len()
            && (atoms.iter().zip(&self.atoms)).all(|(a, b)| a.element == b.element);
        if !same {
            return;
        }
        for (atom, read) in self.atoms.iter_mut().zip(atoms) {
            *atom = Atom3d {
                element: std::mem::take(&mut atom.element),
                pos: atom.pos,
                ..read
            };
        }
        let kinds: std::collections::HashMap<(usize, usize), BondKind> = bonds_of(&mol)
            .iter()
            .map(|b| ((b.begin, b.end), b.kind))
            .collect();
        for bond in &mut self.bonds {
            bond.kind = kinds
                .get(&(bond.begin, bond.end))
                .copied()
                .unwrap_or_default();
        }
        self.name = mol.name;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything an atom and a bond carry goes through a molfile and back, V2000 and V3000, and
    /// through the library's molecule.
    #[test]
    fn nothing_an_atom_or_a_bond_carries_is_lost() {
        let atom = |element: &str, x: f64| Atom3d {
            element: element.to_owned(),
            pos: [x, 0.5, -0.25],
            ..Default::default()
        };
        // CH3–CD=CH(•)… with a charged, dative and unbonded partner each.
        let one = [
            Atom3d {
                charge: 2,
                ..atom("Fe", 0.0)
            },
            atom("N", 2.0),
            Atom3d {
                isotope: 2,
                ..atom("H", 3.0)
            },
            atom("C", 4.0),
            Atom3d {
                radicals: 1,
                ..atom("C", 5.3)
            },
            Atom3d {
                charge: -1,
                ..atom("Cl", 9.0)
            },
        ];
        let bond = |begin, end, order, kind| Bond3d {
            begin,
            end,
            order,
            kind,
        };
        let bonds = [
            bond(1, 0, 1, BondKind::Dative),
            bond(1, 2, 1, BondKind::Plain),
            bond(1, 3, 1, BondKind::Plain),
            bond(3, 4, 2, BondKind::Crossed),
            bond(4, 5, 1, BondKind::Zero),
        ];
        for copies in [1, 200] {
            let n = one.len();
            let atoms: Vec<Atom3d> = (0..copies).flat_map(|_| one.clone()).collect();
            let bonds: Vec<Bond3d> = (0..copies)
                .flat_map(|k| {
                    bonds.map(|b| Bond3d {
                        begin: b.begin + k * n,
                        end: b.end + k * n,
                        ..b
                    })
                })
                .collect();
            let text = molfile("a name", &atoms, &bonds);
            assert_eq!(text.contains("V3000"), copies > 1);
            for mol in [
                read_molfile(&text).unwrap(),
                structure(&atoms, &bonds).unwrap(),
                perceived(&read_molfile(&text).unwrap()).unwrap(),
            ] {
                assert_eq!(atoms_of(&mol, &mol.coords), atoms);
                assert_eq!(bonds_of(&mol), bonds);
            }
            assert_eq!(read_molfile(&text).unwrap().name, "a name");
        }
    }
}
