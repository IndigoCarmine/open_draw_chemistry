//! Drawing the structure a pasted SMILES says.
//!
//! chembuider-rs reads the string ([`parse`]); what is done here is telling a SMILES from any
//! other text on the clipboard, and drawing it. The atoms are laid out by molecule_optimizer_rs's
//! depictor, as those of a 3D file are ([`crate::three_d::read`]): the reader's own layout relaxes
//! a zigzag line, which leaves fused rings crumpled.
//!
//! A drawing has no place for all a SMILES can say: that is told ([`NotDrawn`]), not dropped.

use std::collections::{HashMap, HashSet};

use chembuider_rs::molecule::cleanup::CleanupSchedule;
use chembuider_rs::molecule::normal_valence;
use chembuider_rs::molecule::smiles::read::{Direction, Parsed, parse};
use chembuider_rs::widget::DEFAULT_BOND_LENGTH;
use chembuider_rs::{Bond, BondOrder, Molecule};
use molecule_optimizer_rs::core::{BondStereo as Geometry, atomic_number};
use molecule_optimizer_rs::{Atom, BondOrder as Order, Molecule as Structure};

/// The longest text looked at, in bytes: a SMILES of [`MAX_ATOMS`] atoms, all with their
/// stereochemistry, is shorter.
const MAX_LEN: usize = 2000;
/// The most atoms and rings drawn, for the time the layout takes: a third of a second for the
/// worst net of so many, and milliseconds for a molecule.
const MAX_ATOMS: usize = 300;
const MAX_RINGS: usize = 60;
/// A bond longer than this, in bond lengths, is the depictor's failing at cages and macrocycles.
const STRETCHED: f32 = 1.25;
/// The most steps of the clean-up that then goes over them, for its time.
const RELAX_STEPS: usize = 20_000;
/// In a ring of fewer atoms no double bond is trans, so nobody writes which it is.
const SMALLEST_TRANS_RING: usize = 8;
/// How far off a double bond's line its substituents are, as the sine of the angle, for the
/// drawing to say on which side.
const OFF_LINE: f32 = 0.2;
/// Between two components, in bond lengths.
const GAP: f32 = 2.0;

/// The structure of a SMILES, laid out.
pub struct Drawn {
    pub mol: Molecule,
    pub not_drawn: Vec<NotDrawn>,
}

/// What a SMILES said that its drawing does not show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotDrawn {
    /// `@` and `@@`.
    Stereo,
    /// A double bond's `/` and `\`, where the drawing has it otherwise or leaves it open.
    DoubleBonds,
    /// Of other atoms than hydrogen, whose are the labels D and T.
    Isotopes,
    AtomMaps,
    /// A radical's or a carbene's: the drawing fills every valence with hydrogen.
    Hydrogens,
}

impl NotDrawn {
    /// Its name, for a list in the status bar.
    pub fn label(self) -> &'static str {
        match self {
            NotDrawn::Stereo => t!("app.status.not_drawn_stereo"),
            NotDrawn::DoubleBonds => t!("app.status.not_drawn_double_bonds"),
            NotDrawn::Isotopes => t!("app.status.not_drawn_isotopes"),
            NotDrawn::AtomMaps => t!("app.status.not_drawn_atom_maps"),
            NotDrawn::Hydrogens => t!("app.status.not_drawn_hydrogens"),
        }
    }
}

/// The structure `text` is the SMILES of, its bonds `bond_length` long. `None` unless the text,
/// less the space around it, is one SMILES and nothing else: no name after it, no second line,
/// no reaction; nor when it is too long or too big ([`MAX_LEN`],
/// [`MAX_ATOMS`], [`MAX_RINGS`]) or only `*`.
pub fn read(text: &str, bond_length: f32) -> Option<Drawn> {
    let text = text.trim();
    if text.len() > MAX_LEN || !well_formed(text) {
        return None;
    }
    crate::io::guarded(|| Ok(drawn(text, bond_length)))
        .ok()
        .flatten()
}

fn drawn(text: &str, bond_length: f32) -> Option<Drawn> {
    let mut parsed = parse(&marks_from_the_opening(text)).ok()?;
    let atoms = &parsed.mol.atoms;
    if atoms.len() > MAX_ATOMS {
        return None;
    }
    let rings = parsed.mol.bonds.len() + parsed.mol.structures().len() - atoms.len();
    if rings > MAX_RINGS || atoms.iter().all(|a| a.element == "*") {
        return None;
    }
    let hydrogens = fold_hydrogens(&mut parsed);
    let isotopes = parsed.isotopes.iter().zip(&parsed.atom_ids);
    let isotopes = isotopes
        .filter(|(isotope, _)| isotope.is_some())
        .any(|(_, &id)| {
            let atom = parsed.mol.atom_by_id(id);
            atom.is_some_and(|a| !matches!(a.element.as_str(), "D" | "T"))
        });
    let stereo = parsed.tetrahedral.iter().any(Option::is_some);
    let atom_maps = parsed.map_numbers.iter().any(Option::is_some);
    let (double_bonds, unclear) = double_bonds(&parsed);
    let mut mol = parsed.mol;
    lay_out(&mut mol, &double_bonds)?;
    relax(&mut mol);
    let otherwise = unclear || !double_bonds.iter().all(|d| d.is_drawn(&mol));
    let not_drawn = [
        (NotDrawn::Stereo, stereo),
        (NotDrawn::DoubleBonds, otherwise),
        (NotDrawn::Isotopes, isotopes),
        (NotDrawn::AtomMaps, atom_maps),
        (NotDrawn::Hydrogens, hydrogens),
    ];
    let scale = bond_length / DEFAULT_BOND_LENGTH;
    for atom in &mut mol.atoms {
        atom.pos = atom.pos.map(|x| x * scale);
    }
    let said = not_drawn.into_iter().filter(|(_, said)| *said);
    Some(Drawn {
        mol,
        not_drawn: said.map(|(part, _)| part).collect(),
    })
}

/// Whether `text` is put together as a SMILES is. The reader takes what it can make sense of
/// (`C(`, `CC=`, `C..C`), and numbers of any size, `[CH4000000000]` included.
fn well_formed(text: &str) -> bool {
    #[derive(Clone, Copy)]
    enum Part {
        Start,
        Atom,
        Ring,
        Bond,
        Open,
        Close,
        Dot,
    }
    use Part::*;
    let mut rest = text;
    let mut before = Start;
    let mut depth = 0usize;
    while let Some(c) = rest.chars().next() {
        let mut len = 1;
        let part = match c {
            '[' => {
                let Some(end) = rest.find(']') else {
                    return false;
                };
                if !numbers_are_sane(&rest[1..end]) {
                    return false;
                }
                len = end + 1;
                Atom
            }
            '-' | '=' | '#' | '$' | ':' | '/' | '\\' => Bond,
            '(' => Open,
            ')' => Close,
            '.' => Dot,
            '%' => {
                len = 3;
                Ring
            }
            '0'..='9' => Ring,
            // Which letters are atoms is for the reader to say.
            '*' | 'A'..='Z' | 'a'..='z' => Atom,
            _ => return false,
        };
        let follows = match part {
            Atom => true,
            Ring => matches!(before, Atom | Ring | Close | Bond),
            Bond | Dot => matches!(before, Atom | Ring | Close | Open),
            Open | Close => matches!(before, Atom | Ring | Close),
            Start => false,
        };
        match part {
            Open => depth += 1,
            Close if depth == 0 => return false,
            Close => depth -= 1,
            _ => {}
        }
        let Some(after) = rest.get(len..).filter(|_| follows) else {
            return false;
        };
        (rest, before) = (after, part);
    }
    depth == 0 && matches!(before, Atom | Ring | Close)
}

/// Whether the numbers in a bracket atom are such as atoms have: three digits at most, one for
/// the hydrogens. An atom map may be any.
fn numbers_are_sane(bracket: &str) -> bool {
    let atom = bracket.split(':').next().unwrap_or_default();
    let (mut digits, mut most) = (0, 3);
    atom.bytes().all(|b| {
        if b.is_ascii_digit() {
            digits += 1;
        } else {
            (digits, most) = (0, if b == b'H' { 1 } else { 3 });
        }
        digits <= most
    })
}

/// Take out the hydrogens stated in brackets (`[C@H]`, `[nH]`) that the drawing implies anyway:
/// they would write "CH" at every stereocentre. A lone atom's stay, as its label shows no
/// others. Returns whether any atom has another number of hydrogens in the drawing.
fn fold_hydrogens(parsed: &mut Parsed) -> bool {
    let mol = &parsed.mol;
    let atoms: HashMap<u32, &chembuider_rs::Atom> = mol.atoms.iter().map(|a| (a.id, a)).collect();
    // For each atom, the valence its other bonds take up, and its hydrogens from the brackets.
    let mut bonded: HashMap<u32, (i16, Vec<u32>)> = HashMap::new();
    for b in &mol.bonds {
        for (atom, other) in [(b.begin, b.end), (b.end, b.begin)] {
            let (valence, hydrogens) = bonded.entry(atom).or_default();
            if atoms[&other].group_h {
                hydrogens.push(other);
            } else {
                *valence += b.order.valence();
            }
        }
    }
    let mut implied_anyway = HashSet::new();
    let mut differ = false;
    for (id, &said) in parsed.atom_ids.iter().zip(&parsed.total_h) {
        let atom = atoms[id];
        // Where none is implied, those there are stay atoms.
        let Some(valence) = valence(&atom.element, atom.charge) else {
            continue;
        };
        let (taken, hydrogens) = bonded.remove(id).unwrap_or_default();
        let implied = (valence - taken).max(0) as u32;
        differ |= implied != said;
        if taken > 0 && implied >= said {
            implied_anyway.extend(hydrogens);
        }
    }
    let gone = |id: &u32| implied_anyway.contains(id);
    let mol = &mut parsed.mol;
    mol.atoms.retain(|a| !gone(&a.id));
    mol.bonds.retain(|b| !gone(&b.begin) && !gone(&b.end));
    differ
}

/// The valence the editor fills with hydrogens: a charged atom has that of the element with as
/// many electrons. None for hydrogen itself, which gains no other.
fn valence(element: &str, charge: i8) -> Option<i16> {
    let normal = match element {
        "H" => return None,
        _ => i16::from(normal_valence(element)?),
    };
    let electrons = if element == "B" { 3 } else { 8 - normal } - i16::from(charge);
    Some(electrons.min(8 - electrons).max(0))
}

/// `text` with the `/` or `\` of each ring closure where the reader takes it as said of the
/// bond from the opening atom to the closing one: it does not tell a mark written at the
/// closing digit, which is said from the other end.
fn marks_from_the_opening(text: &str) -> String {
    /// In place of a mark the opening digit has too.
    const SAID: u8 = 0;
    let mut out = text.as_bytes().to_vec();
    // Whether each open ring was opened with a mark.
    let mut open: HashMap<&str, bool> = HashMap::new();
    let mut i = 0;
    while i < text.len() {
        let len = match out[i] {
            b'[' => text[i..].find(']').map_or(1, |end| end + 1),
            b'%' => 3,
            _ => 1,
        };
        let number = text.get(i..i + len).unwrap_or_default();
        if number.starts_with(|c: char| c == '%' || c.is_ascii_digit()) {
            let before = i.checked_sub(1).map(|k| &mut out[k]);
            let mark = before.filter(|b| matches!(**b, b'/' | b'\\'));
            let number = number.trim_start_matches(['%', '0']);
            match (open.remove(number), mark) {
                (None, mark) => {
                    open.insert(number, mark.is_some());
                }
                (Some(true), Some(mark)) => *mark = SAID,
                (Some(false), Some(mark)) => *mark = if *mark == b'/' { b'\\' } else { b'/' },
                (Some(_), None) => {}
            }
        }
        i += len;
    }
    out.retain(|&b| b != SAID);
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// What a SMILES says of a double bond: whether two atoms, one at either end, are on the same
/// side of it.
struct DoubleBond {
    ends: [u32; 2],
    /// A neighbour of each end.
    beside: [u32; 2],
    same_side: bool,
}

impl DoubleBond {
    /// Whether the drawing shows it so. One whose atoms are in a line, or which has both
    /// substituents of an end on one side, shows nothing.
    fn is_drawn(&self, mol: &Molecule) -> bool {
        let pos = |id: u32| mol.atom_by_id(id).map_or([0.0; 2], |a| a.pos);
        let [p, q] = self.ends.map(pos);
        let axis = [q[0] - p[0], q[1] - p[1]];
        // On which side of the bond `atom` is, seen from `end`.
        let side = |end: u32, atom: u32| {
            let (e, a) = (pos(end), pos(atom));
            let to = [a[0] - e[0], a[1] - e[1]];
            let sine =
                (axis[0] * to[1] - axis[1] * to[0]) / (axis[0].hypot(axis[1]) * to[0].hypot(to[1]));
            (sine.abs() > OFF_LINE).then_some(sine > 0.0)
        };
        let sides = [0, 1].map(|k| {
            let (end, beside) = (self.ends[k], self.beside[k]);
            let this = side(end, beside)?;
            let mut others =
                neighbours(mol, end).filter(|n| *n != beside && *n != self.ends[1 - k]);
            others
                .all(|other| side(end, other) == Some(!this))
                .then_some(this)
        });
        matches!(sides, [Some(a), Some(b)] if (a == b) == self.same_side)
    }
}

fn neighbours(mol: &Molecule, atom: u32) -> impl Iterator<Item = u32> {
    mol.bonds.iter().filter_map(move |b| match atom {
        a if a == b.begin => Some(b.end),
        a if a == b.end => Some(b.begin),
        _ => None,
    })
}

/// The double bonds whose geometry the SMILES gives, at both ends; and whether it says something
/// of others that is not understood: marks that contradict each other, or a cumulene's.
fn double_bonds(parsed: &Parsed) -> (Vec<DoubleBond>, bool) {
    let mol = &parsed.mol;
    // For each atom, its marked neighbours, and whether they are above it.
    let mut marked: HashMap<u32, Vec<(u32, bool)>> = HashMap::new();
    for d in &parsed.directions {
        let (from, to) = (parsed.atom_ids[d.from], parsed.atom_ids[d.to]);
        let up = d.direction == Direction::Up;
        marked.entry(from).or_default().push((to, up));
        marked.entry(to).or_default().push((from, !up));
    }
    let atoms = parsed.atom_ids.iter().zip(&parsed.aromatic);
    let aromatic: HashSet<u32> = atoms
        .filter_map(|(&id, &aromatic)| aromatic.then_some(id))
        .collect();
    let double = |b: &&Bond| b.order == BondOrder::Double;
    let doubles = |atom: u32| {
        let of = move |b: &&Bond| b.begin == atom || b.end == atom;
        mol.bonds.iter().filter(double).filter(of).count()
    };
    let (mut told, mut unclear) = (Vec::new(), false);
    for b in mol.bonds.iter().filter(double) {
        let ends = [b.begin, b.end];
        if ends.iter().all(|end| aromatic.contains(end)) {
            continue;
        }
        let (first, second) = match ends.map(|end| marked.get(&end)) {
            [Some(first), Some(second)] => (first, second),
            [Some(_), None] => {
                unclear |= doubles(b.end) > 1;
                continue;
            }
            [None, Some(_)] => {
                unclear |= doubles(b.begin) > 1;
                continue;
            }
            [None, None] => continue,
        };
        let beside = [first[0].0, second[0].0];
        // In a small ring the marks are those of the double bonds next to it.
        if beside.iter().any(|&atom| doubles(atom) > 0)
            && ring_size(mol, ends).is_some_and(|n| n < SMALLEST_TRANS_RING)
        {
            continue;
        }
        let both_on_one_side = |m: &[(u32, bool)]| m.len() > 1 && m.iter().all(|x| x.1 == m[0].1);
        if both_on_one_side(first) || both_on_one_side(second) {
            unclear = true;
            continue;
        }
        told.push(DoubleBond {
            ends,
            beside,
            same_side: first[0].1 == second[0].1,
        });
    }
    (told, unclear)
}

/// The atoms in the smallest ring the bond between `ends` is in.
fn ring_size(mol: &Molecule, [from, to]: [u32; 2]) -> Option<usize> {
    let mut seen = HashSet::from([from]);
    let mut shell = vec![from];
    let mut size = 1;
    while !shell.is_empty() {
        size += 1;
        let next = shell
            .iter()
            .flat_map(|&a| neighbours(mol, a).map(move |n| (a, n)));
        let next: Vec<u32> = next
            .filter(|&bond| bond != (from, to))
            .map(|(_, n)| n)
            .filter(|&n| seen.insert(n))
            .collect();
        if next.contains(&to) {
            return Some(size);
        }
        shell = next;
    }
    None
}

/// Lay the atoms out, each component on its own, side by side. `None` when that fails.
fn lay_out(mol: &mut Molecule, double_bonds: &[DoubleBond]) -> Option<()> {
    let mut left: Vec<u32> = mol.atoms.iter().map(|a| a.id).collect();
    let mut edge = 0.0;
    while let Some(&first) = left.first() {
        let component: HashSet<u32> = mol.connected_atoms(first).into_iter().collect();
        let (ids, others) = left.into_iter().partition(|id| component.contains(id));
        left = others;
        let points = depicted(mol, &ids, double_bonds)?;
        let range = |k: usize| {
            points.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
                (lo.min(p[k]), hi.max(p[k]))
            })
        };
        let ((x0, x1), (y0, y1)) = (range(0), range(1));
        let place: HashMap<u32, [f32; 2]> = ids.into_iter().zip(points).collect();
        for atom in &mut mol.atoms {
            if let Some(p) = place.get(&atom.id) {
                atom.pos = [p[0] - x0 + edge, p[1] - (y0 + y1) / 2.0];
            }
        }
        edge += x1 - x0 + GAP * DEFAULT_BOND_LENGTH;
    }
    Some(())
}

/// Clean up the components with a [`STRETCHED`] bond, as the canvas's Clean up does. The others
/// are better as the depictor has them.
fn relax(mol: &mut Molecule) {
    let place: HashMap<u32, [f32; 2]> = mol.atoms.iter().map(|a| (a.id, a.pos)).collect();
    let length = |b: &Bond| {
        let (p, q) = (place[&b.begin], place[&b.end]);
        (p[0] - q[0]).hypot(p[1] - q[1])
    };
    let stretched = mol
        .bonds
        .iter()
        .filter(|b| length(b) > STRETCHED * DEFAULT_BOND_LENGTH);
    let stretched: HashSet<u32> = stretched
        .flat_map(|b| mol.connected_atoms(b.begin))
        .collect();
    if stretched.is_empty() {
        return;
    }
    const CHUNK: usize = 500;
    let mut cleanup = CleanupSchedule::new_partial(mol, &stretched);
    for _ in 0..RELAX_STEPS / CHUNK {
        if cleanup.advance(CHUNK) {
            break;
        }
    }
    cleanup.cancel();
    cleanup.apply(mol);
}

/// Where the depictor puts the atoms `ids`, one component: y down, and the bonds
/// [`DEFAULT_BOND_LENGTH`] long, as the depictor's own. It heeds `double_bonds`, in
/// rings too.
fn depicted(mol: &Molecule, ids: &[u32], double_bonds: &[DoubleBond]) -> Option<Vec<[f32; 2]>> {
    let index: HashMap<u32, usize> = ids.iter().enumerate().map(|(k, &id)| (id, k)).collect();
    let mut structure = Structure::new();
    for &id in ids {
        let atom = mol.atom_by_id(id)?;
        // A label that is no element (`*`) is laid out as a carbon.
        let number = atomic_number(&atom.element).unwrap_or(6);
        let mut to = Atom::new(number);
        to.formal_charge = atom.charge;
        structure.add_atom(to, [0.0; 3]);
    }
    for b in &mol.bonds {
        if let (Some(&begin), Some(&end)) = (index.get(&b.begin), index.get(&b.end)) {
            let order = match b.order {
                BondOrder::Single => Order::Single,
                BondOrder::Double => Order::Double,
                BondOrder::Triple | BondOrder::Quadruple => Order::Triple,
            };
            let added = structure.add_bond(begin, end, order);
            let said = double_bonds.iter().find(|d| d.ends == [b.begin, b.end]);
            if let Some(DoubleBond {
                beside: [p, q],
                same_side,
                ..
            }) = said
            {
                let bond = structure.bond_mut(added);
                bond.stereo = if *same_side {
                    Geometry::Cis
                } else {
                    Geometry::Trans
                };
                bond.stereo_atoms = Some((*index.get(p)?, *index.get(q)?));
            }
        }
    }
    let points = crate::three_d::read::layout(structure)?;
    let place = |p: &[f64; 2]| [p[0] as f32, -p[1] as f32];
    Some(points.iter().map(place).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chembuider_rs::molecule::canonical::is_isomorphic;
    use chembuider_rs::molecule::smiles::to_smiles;

    const CHOLESTEROL: &str =
        "C[C@H](CCCC(C)C)[C@H]1CC[C@@H]2[C@@]1(CC[C@H]3[C@H]2CC=C4[C@@]3(CC[C@@H](C4)O)C)C";
    /// Chlorophyll a, its magnesium an ion.
    const CHLOROPHYLL: &str = "CCC1=C(C)C2=NC1=CC1=C(C)C3=C([N-]1)C(=C1N=C([C@@H](CCC(=O)OC/C=C(\\C)CCC[C@H](C)CCC[C@H](C)CCCC(C)C)[C@@H]1C)C=C1[N-]C(=C2)C(C=C)=C1C)[C@@H](C(=O)OC)C3=O.[Mg+2]";

    fn of(text: &str) -> Drawn {
        read(text, DEFAULT_BOND_LENGTH).unwrap_or_else(|| panic!("{text:?} is a SMILES"))
    }

    fn apart(a: &chembuider_rs::Atom, b: &chembuider_rs::Atom) -> f32 {
        (a.pos[0] - b.pos[0]).hypot(a.pos[1] - b.pos[1])
    }

    /// The shortest and the longest bond, and the two nearest atoms.
    fn distances(mol: &Molecule) -> (f32, f32, f32) {
        let atom = |id| mol.atom_by_id(id).unwrap();
        let bonds = mol.bonds.iter().map(|b| apart(atom(b.begin), atom(b.end)));
        let (short, long) = bonds.fold((f32::MAX, 0.0f32), |(s, l), d| (s.min(d), l.max(d)));
        let atoms = &mol.atoms;
        let pairs = (0..atoms.len()).flat_map(|i| (0..i).map(move |j| (i, j)));
        let nearest = pairs.map(|(i, j)| apart(&atoms[i], &atoms[j]));
        (short, long, nearest.fold(f32::MAX, f32::min))
    }

    fn count(mol: &Molecule, element: &str) -> usize {
        mol.atoms.iter().filter(|a| a.element == element).count()
    }

    #[test]
    fn structures_come_out_as_said_with_even_bonds() {
        // The carbons, nitrogens and oxygens, and the double bonds.
        for (text, [c, n, o], double) in [
            ("Nc1ccccc1C(=O)O", [7, 1, 2], 4),
            ("NC(N)=O", [1, 2, 1], 1),
            ("O=C1NC(=O)c2ccccc2N1", [8, 2, 2], 5),
            ("c1cc[nH]c1", [4, 1, 0], 2),
            (CHOLESTEROL, [27, 0, 1], 1),
        ] {
            let Drawn { mol, .. } = of(text);
            let counts = ["C", "N", "O"].map(|e| count(&mol, e));
            assert_eq!(counts, [c, n, o], "{text}");
            assert_eq!(
                mol.atoms.len(),
                c + n + o,
                "{text}: hydrogens in the labels"
            );
            let doubles = mol.bonds.iter().filter(|b| b.order == BondOrder::Double);
            assert_eq!(doubles.count(), double, "{text}");
            let (short, long, nearest) = distances(&mol);
            assert!(short > 1.49 && long < 1.51, "{text}: {short}..{long}");
            assert!(nearest > 1.49, "{text}: {nearest}");
            let again = of(&to_smiles(&mol)).mol;
            assert!(is_isomorphic(&mol, &again), "{text}");
        }
    }

    /// The depictor stretches a bond of the macrocycle to 2.6; no bond is left so.
    #[test]
    fn a_macrocycle_is_relaxed() {
        let Drawn { mol, not_drawn } = of(CHLOROPHYLL);
        let counts = ["C", "N", "O", "Mg"].map(|e| count(&mol, e));
        assert_eq!(counts, [55, 4, 5, 1]);
        assert_eq!(not_drawn, [NotDrawn::Stereo]);
        let (short, long, nearest) = distances(&mol);
        assert!(short > 1.1 && long < 1.9, "{short}..{long}");
        assert!(nearest > 0.75, "{nearest}");
    }

    #[test]
    fn what_is_not_drawn_is_told() {
        use NotDrawn::*;
        for (text, told) in [
            ("CCO", vec![]),
            ("C[C@H](O)N", vec![Stereo]),
            ("F/C=C/F", vec![]),
            ("F/C=C/[C@H](O)Cl", vec![Stereo]),
            ("[13CH4]", vec![Isotopes]),
            ("[2H]C", vec![]),
            ("[CH3:1]O", vec![AtomMaps]),
            ("[13C@H:2](F)(Cl)Br", vec![Stereo, Isotopes, AtomMaps]),
            ("C[CH]C", vec![Hydrogens]),
            ("C[N+](C)(C)C.[OH-]", vec![]),
            ("CS(=O)(=O)[O-].[Na+]", vec![]),
        ] {
            assert_eq!(of(text).not_drawn, told, "{text}");
        }
        assert_eq!(count(&of("[2H]C").mol, "D"), 1);
        // A lone ion's label has no hydrogens but those it is given.
        assert_eq!(count(&of("[NH4+]").mol, "H"), 4);
    }

    /// Whether the atoms `[a, b, c, d]` of the drawing, counted as written, have `a` and `d`
    /// trans about the double bond `b=c`: by how far apart they are, against where `d` would be
    /// on the other side.
    fn is_trans(mol: &Molecule, atoms: [usize; 4]) -> bool {
        let [a, b, c, d] = atoms.map(|k| mol.atoms[k].pos);
        let bond = mol.bonds.iter().find(|x| {
            let ends = [mol.atoms[atoms[1]].id, mol.atoms[atoms[2]].id];
            ends.contains(&x.begin) && ends.contains(&x.end)
        });
        assert_eq!(bond.unwrap().order, BondOrder::Double);
        let angle = (c[1] - b[1]).atan2(c[0] - b[0]);
        // The bond along x, `b` at the origin.
        let turned = |p: [f32; 2]| {
            let (x, y) = (p[0] - b[0], p[1] - b[1]);
            [
                x * angle.cos() + y * angle.sin(),
                y * angle.cos() - x * angle.sin(),
            ]
        };
        let (a, d) = (turned(a), turned(d));
        let drawn = (a[0] - d[0]).hypot(a[1] - d[1]);
        let mirrored = (a[0] - d[0]).hypot(a[1] + d[1]);
        assert!((drawn - mirrored).abs() > 0.3, "{atoms:?} in a line");
        drawn > mirrored
    }

    #[test]
    fn double_bonds_are_drawn_as_written() {
        const TRANS: bool = true;
        const CIS: bool = false;
        for (text, said) in [
            ("C/C=C/C", vec![([0, 1, 2, 3], TRANS)]),
            ("C\\C=C\\C", vec![([0, 1, 2, 3], TRANS)]),
            ("C/C=C\\C", vec![([0, 1, 2, 3], CIS)]),
            ("C(\\F)=C/F", vec![([1, 0, 2, 3], TRANS)]),
            ("C(/F)=C/F", vec![([1, 0, 2, 3], CIS)]),
            ("C/C=N/O", vec![([0, 1, 2, 3], TRANS)]),
            ("c1ccccc1/N=N\\c1ccccc1", vec![([5, 6, 7, 8], CIS)]),
            // Two of the hexadienes.
            (
                "C/C=C/C=C\\C",
                vec![([0, 1, 2, 3], TRANS), ([2, 3, 4, 5], CIS)],
            ),
            (
                "C/C=C\\C=C\\C",
                vec![([0, 1, 2, 3], CIS), ([2, 3, 4, 5], TRANS)],
            ),
            // Tamoxifen (Z): the ethyl across from the ring with the ether.
            (
                "CC/C(=C(\\c1ccccc1)/c1ccc(OCCN(C)C)cc1)/c1ccccc1",
                vec![([1, 2, 3, 4], CIS), ([1, 2, 3, 10], TRANS)],
            ),
            // A mark at a ring's opening, at its closing, and at both.
            ("C/C=C/1CCCC(C)C1", vec![([0, 1, 2, 8], TRANS)]),
            ("C/C=C1CCCC(C)C/1", vec![([0, 1, 2, 8], CIS)]),
            ("C/C=C1CCCC(C)C\\1", vec![([0, 1, 2, 8], TRANS)]),
            ("C/C=C\\1CCCC(C)C/1", vec![([0, 1, 2, 8], CIS)]),
            ("C/C=C\\%12CCCC(C)C%12", vec![([0, 1, 2, 8], CIS)]),
            // In a ring.
            ("C1CCC/C=C\\CC1", vec![([3, 4, 5, 6], CIS)]),
            ("C1CC/C=C\\C1", vec![([2, 3, 4, 5], CIS)]),
            ("C1CCC/C=C/CC1", vec![([3, 4, 5, 6], TRANS)]),
            ("C1CCCCC/C=C/CCCC1", vec![([5, 6, 7, 8], TRANS)]),
        ] {
            let Drawn { mol, not_drawn } = of(text);
            for (atoms, trans) in said {
                assert_eq!(is_trans(&mol, atoms), trans, "{text} {atoms:?}");
            }
            assert_eq!(not_drawn, [], "{text}");
        }
        let longer = read("C/C=C\\C", 3.0).unwrap().mol;
        assert!(!is_trans(&longer, [0, 1, 2, 3]));
        // Chlorophyll's phytyl, on the ring system that is cleaned up.
        let start = CHLOROPHYLL.find("C/C=C(").unwrap();
        let before = CHLOROPHYLL[..start].chars();
        let k = before.filter(|c| "CNO".contains(*c)).count();
        assert!(is_trans(&of(CHLOROPHYLL).mol, [k, k + 1, k + 2, k + 4]));
    }

    /// What the drawing cannot show, or what makes no sense, is told; what the string leaves
    /// open is not.
    #[test]
    fn a_double_bond_drawn_otherwise_is_told() {
        use NotDrawn::DoubleBonds;
        for (text, told) in [
            // Both on one side.
            ("F/C(\\Cl)=C/F", true),
            ("C/C=C=C=C/C", true),
            ("CC=CC", false),
            ("C/C=CC", false),
            ("F/C=C", false),
            // Beside a ring's own double bond, a Kekulé one or not.
            ("F/C=C/C1=C(/C=C/F)C=CC=C1", false),
            ("F/C=C/c1ccccc1/C=C/F", false),
        ] {
            let not_drawn = of(text).not_drawn;
            assert_eq!(not_drawn == [DoubleBonds], told, "{text}: {not_drawn:?}");
            assert!(told || not_drawn.is_empty(), "{text}: {not_drawn:?}");
        }
    }

    /// The check goes by the drawing, not by what the depictor was asked for.
    #[test]
    fn a_wrong_or_a_straight_double_bond_is_seen() {
        let mut mol = of("C/C=C/C").mol;
        let ids: Vec<u32> = mol.atoms.iter().map(|a| a.id).collect();
        let said = |same_side| DoubleBond {
            ends: [ids[1], ids[2]],
            beside: [ids[0], ids[3]],
            same_side,
        };
        assert!(said(false).is_drawn(&mol));
        assert!(!said(true).is_drawn(&mol));
        for (k, atom) in mol.atoms.iter_mut().enumerate() {
            atom.pos = [k as f32 * 1.5, 0.0];
        }
        assert!(!said(false).is_drawn(&mol));
        assert!(!said(true).is_drawn(&mol));
    }

    #[test]
    fn components_lie_side_by_side() {
        let mol = of("[Na+].CC(=O)[O-].c1ccccc1.O").mol;
        let mut parts = mol.structures();
        assert_eq!(parts.len(), 4);
        let xs = |part: &Vec<u32>| {
            let xs = part.iter().map(|&id| mol.atom_by_id(id).unwrap().pos[0]);
            xs.fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)))
        };
        parts.sort_by(|a, b| xs(a).0.total_cmp(&xs(b).0));
        for pair in parts.windows(2) {
            let gap = xs(&pair[1]).0 - xs(&pair[0]).1;
            assert!((gap - 2.0 * DEFAULT_BOND_LENGTH).abs() < 1e-3, "{gap}");
        }
        assert_eq!(count(&mol, "Na"), 1);
    }

    #[test]
    fn a_word_that_is_a_smiles_is_one() {
        assert_eq!(of("NO").mol.atoms.len(), 2);
        assert_eq!(of("\n  COC\t").mol.atoms.len(), 3);
    }

    /// Whatever text is on the clipboard: nothing is read into it, and nothing hangs or panics.
    #[test]
    fn other_text_is_no_smiles() {
        let long = "C".repeat(MAX_LEN + 1);
        let huge = "C".repeat(10_000_000);
        let many = "C".repeat(MAX_ATOMS + 1);
        let rings = |n: usize| "C1CC1".repeat(n);
        let deep = format!("C{}C", "(C".repeat(900));
        for text in [
            "",
            " \n ",
            "hello",
            "Hello, world",
            "日本語",
            "C日",
            "[日]",
            "[",
            "[]",
            "]",
            "C]",
            "%",
            "C%",
            "C%1",
            "C%é1",
            "0",
            "42",
            "3.14",
            "-",
            "=",
            ".",
            "*",
            "**",
            "()",
            "(C)",
            "C()",
            "C(",
            "C)",
            "C((C))",
            "C=",
            "=C",
            "C==C",
            "C(=)C",
            "C.",
            ".C",
            "C..C",
            "C1CC",
            "C11",
            "c1cccc1",
            "Co",
            "CCO ethanol",
            "CCO\tethanol",
            "CCO\nCCC",
            "CCO\r\nCCC",
            "CC>>CO",
            "CC>O>CO",
            "[Xx]",
            "[CH4000000000]",
            "[99999C]",
            "[C+99999999999]",
            "https://example.com/C",
            "C:\\C",
            "10.1021/ja",
            "CC(=O)OC1=CC=CC=C1C(=O)O; aspirin",
            "chembuilder-mol:{}",
            &long,
            &huge,
            &many,
            &deep,
            &rings(MAX_RINGS + 1),
        ] {
            let read = read(text, DEFAULT_BOND_LENGTH);
            let start: String = text.chars().take(40).collect();
            assert!(read.is_none(), "{start:?}");
        }
        assert!(super::read(&"C".repeat(MAX_ATOMS), 1.5).is_some());
        assert!(super::read(&rings(MAX_RINGS), 1.5).is_some());
    }
}
