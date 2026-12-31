//! The drawn structure as an MDL molfile (V2000), the form the 3D builder reads it in.
//!
//! Hydrogens are left implicit: the reader fills each atom's valence, and [`super::generate`]
//! makes them explicit. Abbreviations ("Ph", "OMe", "CO_2Et") are expanded
//! into their atoms first, on a copy, as the editor's `x` does it ([`expanded_drawing`]), with
//! their charges — an abbreviation written into the file as an element would be read as a dummy
//! atom and give a wrong model. A fragment may itself hold abbreviations (a user's fragment drawn
//! with a "Ph" on it): they are expanded in turn. A label that `x` leaves is refused.
//!
//! Brackets with a number (`Me–[CH2–CH2–O]3–Me`, a multiple group `N–[CH3]3`) are written out
//! first ([`expand`]), so the model is of the molecule they stand for. A repeat unit labelled
//! `n` is built as drawn, `n = 1` with its end groups (a bare end carbon is a methyl): the
//! structure the analysis panel's formula and SMILES are of. A multiple group that cannot be
//! written out (its count no number, say) is refused.

use std::collections::HashMap;
use std::fmt::Write as _;

use chembuider_rs::label_chain::{expanded_drawing, resolve_label};
use chembuider_rs::molecule::BracketUsage;
use chembuider_rs::molecule::bracket::expand;
use chembuider_rs::molecule::elements::element_of_label;
use chembuider_rs::widget::rich_text::RichText;
use chembuider_rs::{BondOrder, BondStereo, Config, Molecule};

use super::Error;

/// Molfile ångström per editor unit. The editor draws a bond 1.5 units long, so this makes a
/// drawn bond 1.5 Å — close to a real one, which gives the 2D stereo perception and the
/// 3D builder sensible distances to start from.
pub const ANGSTROM_PER_UNIT: f64 = 1.0;

/// A V2000 count field is three digits wide; beyond it the molfile is written as V3000.
const MAX_COUNT: usize = 999;

/// What 3D generation builds of `mol` (see the module docs): its numbered brackets written
/// out, the brackets left dropped. A multiple group left (its count no number, say) is refused.
pub fn built_structure(mol: &Molecule) -> Result<Molecule, Error> {
    let mut built = expand(mol);
    if built
        .brackets()
        .any(|b| b.usage == BracketUsage::MultipleGroup)
    {
        return Err(Error::MultipleGroup);
    }
    built.objects.clear();
    Ok(built)
}

/// The status bar note for generating `mol` in 3D when its brackets change what is built: a
/// repeat unit labelled `n` is built as `n = 1`, brackets with a number are written out.
pub fn polymer_note(mol: &Molecule) -> Option<&'static str> {
    let built = expand(mol);
    if built
        .brackets()
        .any(|b| b.usage == BracketUsage::MultipleGroup)
    {
        return None;
    }
    if built.brackets().any(|b| b.usage.is_polymer_unit()) {
        Some(t!("three_d.molfile.note_polymer_unit"))
    } else if built.brackets().count() < mol.brackets().count() {
        Some(t!("three_d.molfile.note_written_out"))
    } else {
        None
    }
}

/// What [`to_molfile`] writes of `mol`, atoms in file order: its numbered brackets written
/// out ([`built_structure`]) and its abbreviations expanded ([`expand_labels`]). The atoms of
/// `mol` keep their ids; those the expansion adds get ids none of them has.
fn expanded(mol: &Molecule, config: &Config) -> Result<Molecule, Error> {
    expanded_traced(mol, config).map(|(m, _)| m)
}

/// [`expanded`], and which label each atom the label expansion added came from (see
/// [`expand_labels_traced`]).
fn expanded_traced(
    mol: &Molecule,
    config: &Config,
) -> Result<(Molecule, HashMap<u32, u32>), Error> {
    let resolved = mol.resolve_compounds();
    let mol = &*resolved.molecule;
    stand_for_something(mol)?;
    // A part cut from a drawing (`part::extract`) starts its id allocator afresh: through serde
    // it is set past the part's own ids (as a file read is), so the atoms the expansion adds
    // cannot take the id of one of the part's own, which would join the wrong atoms in the
    // molfile's bond block.
    let fresh = serde_json::to_value(mol)
        .and_then(serde_json::from_value::<Molecule>)
        .unwrap_or_else(|_| mol.clone());
    expand_labels_traced(&built_structure(&fresh)?, config)
}

/// The labelled atom of `mol` (an abbreviation, "Ph", "OMe", "OC_{12}H_{25}") each atom of
/// [`to_molfile`]`(mol)` was expanded from, in file order: the label's own atom (which stands
/// for the atom it is attached by) and every atom its expansion added, those of abbreviations
/// inside it too; `None` for the other atoms (drawn as elements, or added by writing out a
/// bracket).
///
/// [`atom_sources`] cannot tell this: it gives `None` for every atom an expansion added, as it
/// does for a repeat unit's copies. The expansion itself records it.
pub fn label_sources(mol: &Molecule, config: &Config) -> Result<Vec<Option<u32>>, Error> {
    let labelled: std::collections::HashSet<u32> = labelled_atoms(mol, config)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let (expanded, owners) = expanded_traced(mol, config)?;
    Ok(expanded
        .atoms
        .iter()
        .map(|a| {
            let owner = owners.get(&a.id).copied().unwrap_or(a.id);
            labelled.contains(&owner).then_some(owner)
        })
        .collect())
}

/// The atom of `mol` each atom of [`to_molfile`]`(mol)` stands for, in file order: its id, or
/// `None` for an atom the expansion added (an abbreviation's other atoms, a repeat unit's
/// copies). A model generated from the file has the file's atoms first, in this order, and
/// the hydrogens it adds after them, so this is also which drawing atom each of the model's
/// first atoms is. An abbreviation's own atom stands for the atom it is attached by.
pub fn atom_sources(mol: &Molecule, config: &Config) -> Result<Vec<Option<u32>>, Error> {
    let ids: std::collections::HashSet<u32> = mol.atoms.iter().map(|a| a.id).collect();
    Ok(expanded(mol, config)?
        .atoms
        .iter()
        .map(|a| ids.contains(&a.id).then_some(a.id))
        .collect())
}

/// `mol` as a V2000 molfile (V3000 when it has more atoms or bonds than V2000 holds),
/// abbreviations expanded (see the module docs).
///
/// Coordinates are scaled by [`ANGSTROM_PER_UNIT`] with y flipped (the editor's y points down,
/// a molfile's up), so the drawing keeps its handedness and wedges keep their meaning. Fails
/// on an empty drawing, on labels that are no element and no known abbreviation, and on
/// quadruple bonds, which a molfile has no order for.
pub fn to_molfile(mol: &Molecule, config: &Config) -> Result<String, Error> {
    if mol.atoms.is_empty() {
        return Err(Error::Empty);
    }
    let mol = expanded(mol, config)?;
    if mol.bonds.iter().any(|b| b.order == BondOrder::Quadruple) {
        return Err(Error::QuadrupleBond);
    }

    // Molfile atoms are numbered from 1 in file order.
    let index: HashMap<u32, usize> = mol
        .atoms
        .iter()
        .enumerate()
        .map(|(i, a)| (a.id, i + 1))
        .collect();
    let stereo_flags: Vec<u8> = mol.bonds.iter().map(|b| stereo_flag(&b.stereo)).collect();
    // The chiral flag says the wedges mean the drawn enantiomer, not either one.
    let chiral = u8::from(stereo_flags.iter().any(|&s| s == 1 || s == 6));

    let mut out = String::new();
    // Header: name, program/dimension line, comment.
    let _ = writeln!(out, "{}", mol.name.lines().next().unwrap_or(""));
    let _ = writeln!(out, "  OpenDraw          2D");
    let _ = writeln!(out);
    if mol.atoms.len() > MAX_COUNT || mol.bonds.len() > MAX_COUNT {
        write_v3000(&mut out, &mol, &index, &stereo_flags, chiral);
        return Ok(out);
    }
    let _ = writeln!(
        out,
        "{:>3}{:>3}  0  0{:>3}  0  0  0  0  0999 V2000",
        mol.atoms.len(),
        mol.bonds.len(),
        chiral
    );
    for atom in &mol.atoms {
        let x = f64::from(atom.pos[0]) * ANGSTROM_PER_UNIT;
        let y = -f64::from(atom.pos[1]) * ANGSTROM_PER_UNIT;
        // Charges go in `M  CHG` below, which supersedes the atom block's field.
        let _ = writeln!(
            out,
            "{x:>10.4}{y:>10.4}{:>10.4} {:<3} 0  0  0  0  0  0  0  0  0  0  0  0",
            0.0,
            symbol(&atom.element)
        );
    }
    for (bond, stereo) in mol.bonds.iter().zip(&stereo_flags) {
        let order = bond_type(bond);
        let (begin, end) = bond_ends(&mol, bond);
        let _ = writeln!(
            out,
            "{:>3}{:>3}{:>3}{:>3}  0  0  0",
            index[&begin], index[&end], order, stereo
        );
    }
    let charged: Vec<(usize, i8)> = mol
        .atoms
        .iter()
        .enumerate()
        .filter(|(_, a)| a.charge != 0)
        .map(|(i, a)| (i + 1, a.charge))
        .collect();
    let isotopes: Vec<(usize, u16)> = mol
        .atoms
        .iter()
        .enumerate()
        .filter_map(|(i, a)| Some((i + 1, hydrogen_isotope(&a.element)?)))
        .collect();
    write_property(&mut out, "CHG", &charged);
    write_property(&mut out, "ISO", &isotopes);
    let _ = writeln!(out, "M  END");
    Ok(out)
}

/// The element symbol an atom is written with: a hydrogen isotope is an H, its mass apart.
fn symbol(element: &str) -> &str {
    if hydrogen_isotope(element).is_some() {
        "H"
    } else {
        element
    }
}

/// The V2000 property lines `M  <name>` giving each atom (by number) its value, at most eight a
/// line.
fn write_property<T: std::fmt::Display>(out: &mut String, name: &str, values: &[(usize, T)]) {
    for chunk in values.chunks(8) {
        let _ = write!(out, "M  {name}{:>3}", chunk.len());
        for (atom, value) in chunk {
            let _ = write!(out, " {atom:>3} {value:>3}");
        }
        let _ = writeln!(out);
    }
}

/// The V3000 connection table of `mol` (atoms numbered by `index`, bonds flagged by
/// `stereo_flags` as V2000 would) into `out`, ending with `M  END`.
fn write_v3000(
    out: &mut String,
    mol: &Molecule,
    index: &HashMap<u32, usize>,
    stereo_flags: &[u8],
    chiral: u8,
) {
    let _ = writeln!(out, "  0  0  0     0  0            999 V3000");
    let _ = writeln!(out, "M  V30 BEGIN CTAB");
    let _ = writeln!(
        out,
        "M  V30 COUNTS {} {} 0 0 {chiral}",
        mol.atoms.len(),
        mol.bonds.len()
    );
    let _ = writeln!(out, "M  V30 BEGIN ATOM");
    for (i, atom) in mol.atoms.iter().enumerate() {
        let x = f64::from(atom.pos[0]) * ANGSTROM_PER_UNIT;
        let y = -f64::from(atom.pos[1]) * ANGSTROM_PER_UNIT;
        let _ = write!(
            out,
            "M  V30 {} {} {x:.4} {y:.4} 0 0",
            i + 1,
            symbol(&atom.element)
        );
        if atom.charge != 0 {
            let _ = write!(out, " CHG={}", atom.charge);
        }
        if let Some(mass) = hydrogen_isotope(&atom.element) {
            let _ = write!(out, " MASS={mass}");
        }
        let _ = writeln!(out);
    }
    let _ = writeln!(out, "M  V30 END ATOM");
    let _ = writeln!(out, "M  V30 BEGIN BOND");
    for (i, (bond, stereo)) in mol.bonds.iter().zip(stereo_flags).enumerate() {
        let order = bond_type(bond);
        let (begin, end) = bond_ends(mol, bond);
        let _ = write!(
            out,
            "M  V30 {} {order} {} {}",
            i + 1,
            index[&begin],
            index[&end]
        );
        // V2000's 1 (wedge), 6 (hash) and 4 (either) are V3000's CFG 1, 3 and 2.
        match stereo {
            1 => {
                let _ = write!(out, " CFG=1");
            }
            6 => {
                let _ = write!(out, " CFG=3");
            }
            4 => {
                let _ = write!(out, " CFG=2");
            }
            _ => {}
        }
        let _ = writeln!(out);
    }
    let _ = writeln!(out, "M  V30 END BOND");
    let _ = writeln!(out, "M  V30 END CTAB");
    let _ = writeln!(out, "M  END");
}

/// The molfile bond stereo flag of a drawn bond: 1 for a solid wedge, 6 for a hashed one and
/// 4 for a wavy (either) bond. Every wedge points from its narrow begin atom, as a molfile's do.
/// A bond's two atoms as the molfile gives them: as drawn, except that a dative bond drawn
/// from a metal to a non-metal (its arrow the wrong way round) goes from the non-metal, the
/// donor. Read as a coordination bond, the begin atom gives the electrons: the other way
/// round, an ammine would lose a hydrogen and the metal its bond count.
fn bond_ends(mol: &Molecule, bond: &chembuider_rs::Bond) -> (u32, u32) {
    let metal = |id: u32| mol.atom_by_id(id).is_some_and(|a| is_metal(&a.element));
    if bond.stereo == BondStereo::Dative && metal(bond.begin) && !metal(bond.end) {
        (bond.end, bond.begin)
    } else {
        (bond.begin, bond.end)
    }
}

/// Whether `element` is a metal (or a metalloid that takes ligands' lone pairs the same way).
fn is_metal(element: &str) -> bool {
    matches!(
        element,
        "Li" | "Be"
            | "Na"
            | "Mg"
            | "Al"
            | "K"
            | "Ca"
            | "Sc"
            | "Ti"
            | "V"
            | "Cr"
            | "Mn"
            | "Fe"
            | "Co"
            | "Ni"
            | "Cu"
            | "Zn"
            | "Ga"
            | "Ge"
            | "Rb"
            | "Sr"
            | "Y"
            | "Zr"
            | "Nb"
            | "Mo"
            | "Tc"
            | "Ru"
            | "Rh"
            | "Pd"
            | "Ag"
            | "Cd"
            | "In"
            | "Sn"
            | "Sb"
            | "Cs"
            | "Ba"
            | "La"
            | "Ce"
            | "Pr"
            | "Nd"
            | "Pm"
            | "Sm"
            | "Eu"
            | "Gd"
            | "Tb"
            | "Dy"
            | "Ho"
            | "Er"
            | "Tm"
            | "Yb"
            | "Lu"
            | "Hf"
            | "Ta"
            | "W"
            | "Re"
            | "Os"
            | "Ir"
            | "Pt"
            | "Au"
            | "Hg"
            | "Tl"
            | "Pb"
            | "Bi"
            | "Po"
            | "Fr"
            | "Ra"
            | "Ac"
            | "Th"
            | "Pa"
            | "U"
            | "Np"
            | "Pu"
            | "Am"
            | "Cm"
            | "Bk"
            | "Cf"
            | "Es"
            | "Fm"
            | "Md"
            | "No"
            | "Lr"
    )
}

/// A bond's molfile type: its order, or 9 (a coordination bond) for a dative bond, written
/// from the donor to the acceptor ([`bond_ends`]). Read so, the donor keeps its valence: the
/// 3D builder adds no hydrogen to a pyridine nitrogen bound to a metal and takes none off an
/// ammine's.
fn bond_type(bond: &chembuider_rs::Bond) -> u8 {
    if bond.stereo == BondStereo::Dative {
        return 9;
    }
    match bond.order {
        BondOrder::Single => 1,
        BondOrder::Double => 2,
        BondOrder::Triple => 3,
        BondOrder::Quadruple => unreachable!("rejected by to_molfile"),
    }
}

fn stereo_flag(stereo: &BondStereo) -> u8 {
    match stereo {
        BondStereo::WedgeUp => 1,
        BondStereo::WedgeDown | BondStereo::Hashed => 6,
        BondStereo::Wavy => 4,
        _ => 0,
    }
}

/// The mass number of a hydrogen isotope drawn by its own symbol, D or T.
fn hydrogen_isotope(label: &str) -> Option<u16> {
    match label {
        "D" => Some(2),
        "T" => Some(3),
        _ => None,
    }
}

/// Whether `label` stands for a single atom: an element, or a hydrogen isotope. D is an
/// abbreviation of the editor's too, one that holds itself, and is none here; but a fragment of
/// the user's that has the name and is more than that atom (thymine as "T") is one.
fn is_atom(label: &str, config: &Config) -> bool {
    let isotope = || {
        hydrogen_isotope(label).is_some()
            && resolve_label(config, label)
                .is_none_or(|f| f.atoms.len() == 1 && f.atoms[0].element == label)
    };
    element_of_label(label).is_some() || isotope()
}

/// The atoms of `mol` labelled with something that is no atom ([`is_atom`]), with their labels.
fn labelled_atoms(mol: &Molecule, config: &Config) -> Vec<(u32, String)> {
    mol.atoms
        .iter()
        .filter(|a| !is_atom(&a.element, config))
        .map(|a| (a.id, a.element.clone()))
        .collect()
}

/// [`Error::UnknownLabels`] for labels of named structures that have none: whatever they read, they
/// are neither atoms nor abbreviations.
fn stand_for_something(resolved: &Molecule) -> Result<(), Error> {
    let mut nothing: Vec<String> = (resolved.atoms.iter())
        .filter(|a| a.compound.is_some())
        .map(|a| a.element.clone())
        .collect();
    if nothing.is_empty() {
        return Ok(());
    }
    nothing.sort();
    nothing.dedup();
    Err(Error::UnknownLabels(nothing))
}

/// A copy of `mol` with the label of every named structure as that structure, and every
/// abbreviation expanded into its atoms as `x` does it, with its charge, and the abbreviations
/// those bring in expanded in turn (a fragment holding a "Ph", say).
///
/// [`Error::UnknownLabels`] lists the labels that `x` leaves: those that are neither elements nor
/// abbreviations, and those with no room for their bonds or no place for their charge, which
/// say no structure. [`Error::NestedFragments`] those of fragments that hold themselves.
pub fn expand_labels(mol: &Molecule, config: &Config) -> Result<Molecule, Error> {
    expand_labels_traced(mol, config).map(|(m, _)| m)
}

/// [`expand_labels`], and the label each added atom came from: its id to the id of the labelled
/// atom of `mol` whose expansion (or the expansion of a label that one brought in) added it.
fn expand_labels_traced(
    mol: &Molecule,
    config: &Config,
) -> Result<(Molecule, HashMap<u32, u32>), Error> {
    // The labels of named structures first: they are no abbreviations, whatever they read.
    let resolved = mol.resolve_compounds();
    stand_for_something(&resolved.molecule)?;
    let expanded = expanded_drawing(&resolved.molecule, config);
    let listed = |mut labels: Vec<String>| {
        labels.sort();
        labels.dedup();
        labels
    };
    if !expanded.endless.is_empty() {
        return Err(Error::NestedFragments(listed(expanded.endless)));
    }
    if !expanded.left.is_empty() {
        let left = expanded.left.iter().map(|(label, _)| plain_text(label));
        return Err(Error::UnknownLabels(listed(left.collect())));
    }
    Ok((expanded.molecule, expanded.of_label))
}

/// A label's text without its rich-text markup (sub/superscripts, bold, escapes).
pub fn plain_text(label: &str) -> String {
    RichText::parse(label)
        .spans
        .into_iter()
        .map(|s| s.text)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chembuider_rs::molecule::PageObject;

    /// The atom and bond lines of a molfile, split into fields.
    fn blocks(molfile: &str) -> (Vec<Vec<String>>, Vec<Vec<String>>) {
        let lines: Vec<&str> = molfile.lines().collect();
        let counts = lines[3];
        let atoms: usize = counts[0..3].trim().parse().unwrap();
        let bonds: usize = counts[3..6].trim().parse().unwrap();
        let split = |l: &&str| l.split_whitespace().map(str::to_owned).collect();
        (
            lines[4..4 + atoms].iter().map(split).collect(),
            lines[4 + atoms..4 + atoms + bonds]
                .iter()
                .map(split)
                .collect(),
        )
    }

    fn ethanol() -> Molecule {
        let mut mol = Molecule::default();
        let c1 = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let c2 = mol.add_atom("C".to_owned(), [1.3, 0.75], 0);
        let o = mol.add_atom("O".to_owned(), [2.6, 0.0], 0);
        mol.add_bond(c1, c2, BondOrder::Single);
        mol.add_bond(c2, o, BondOrder::Single);
        mol
    }

    /// Set the label of the bracket `id` of `mol`.
    fn label(mol: &mut Molecule, id: u32, label: &str) {
        if let Some(PageObject::Bracket(b)) = mol.object_by_id_mut(id) {
            b.label = label.to_owned();
        }
    }

    /// Me–[CH2–CH2–O]label–Me, the end carbons bare.
    fn glyme(count: &str) -> Molecule {
        let mut mol = Molecule::default();
        let ids: Vec<u32> = ["C", "C", "C", "O", "C"]
            .iter()
            .enumerate()
            .map(|(k, e)| {
                let y = if k % 2 == 0 { 0.0 } else { -0.75 };
                mol.add_atom((*e).to_owned(), [k as f32 * 1.3, y], 0)
            })
            .collect();
        for w in ids.windows(2) {
            mol.add_bond(w[0], w[1], BondOrder::Single);
        }
        let id = mol
            .add_bracket(&[ids[1], ids[2], ids[3]].into(), BracketUsage::Sru)
            .unwrap();
        label(&mut mol, id, count);
        mol
    }

    /// The elements of a molfile's atoms, sorted.
    fn elements(molfile: &str) -> Vec<String> {
        let (atoms, _) = blocks(molfile);
        let mut elements: Vec<String> = atoms.into_iter().map(|a| a[3].clone()).collect();
        elements.sort_unstable();
        elements
    }

    /// The formula of a molfile, its implicit hydrogens filled in as
    /// [`super::super::generate`] does.
    fn formula(molfile: &str) -> String {
        let mut mol = molecule_optimizer_rs::io::read_molfile(molfile).unwrap();
        molecule_optimizer_rs::perception::hydrogens::add_hydrogens(&mut mol);
        let atoms: Vec<super::super::Atom3d> = mol
            .atoms()
            .iter()
            .map(|a| super::super::Atom3d {
                element: a.symbol().to_owned(),
                pos: [0.0; 3],
                ..Default::default()
            })
            .collect();
        super::super::engine::formula(&atoms)
    }

    #[test]
    fn a_numbered_repeat_unit_is_written_out() {
        let mol = glyme("3");
        let text = to_molfile(&mol, &Config::default()).unwrap();
        let elements = elements(&text);
        assert_eq!(elements.iter().filter(|e| *e == "C").count(), 8);
        assert_eq!(elements.iter().filter(|e| *e == "O").count(), 3);
        assert_eq!(formula(&text), "C8H18O3", "CH3(CH2CH2O)3CH3");
        assert_eq!(
            polymer_note(&mol),
            Some(t!("three_d.molfile.note_written_out"))
        );
    }

    #[test]
    fn a_repeat_unit_labelled_n_is_built_as_n_1_with_its_end_groups() {
        let mol = glyme("n");
        let text = to_molfile(&mol, &Config::default()).unwrap();
        assert_eq!(elements(&text), ["C", "C", "C", "C", "O"]);
        assert_eq!(formula(&text), "C4H10O", "the panel's n = 1 formula");
        assert_eq!(
            polymer_note(&mol),
            Some(t!("three_d.molfile.note_polymer_unit"))
        );
        assert!(polymer_note(&ethanol()).is_none());
    }

    #[test]
    fn a_numbered_multiple_group_is_written_out() {
        // C–[C]2–O crossed by one bond: both copies on the middle carbon, propan-2-ol.
        let mut mol = ethanol();
        let first = mol.atoms[0].id;
        mol.add_bracket(&[first].into(), BracketUsage::MultipleGroup);
        let text = to_molfile(&mol, &Config::default()).unwrap();
        assert_eq!(elements(&text), ["C", "C", "C", "O"]);
        assert_eq!(formula(&text), "C3H8O");
        assert!(polymer_note(&mol).is_some());
    }

    #[test]
    fn a_multiple_group_without_a_number_is_refused() {
        let mut mol = ethanol();
        let first = mol.atoms[0].id;
        let id = mol
            .add_bracket(&[first].into(), BracketUsage::MultipleGroup)
            .unwrap();
        label(&mut mol, id, "n");
        assert!(matches!(
            to_molfile(&mol, &Config::default()),
            Err(Error::MultipleGroup)
        ));
        assert!(polymer_note(&mol).is_none());
    }

    #[test]
    fn counts_elements_and_bonds_are_written() {
        let text = to_molfile(&ethanol(), &Config::default()).unwrap();
        assert!(text.lines().nth(3).unwrap().ends_with("V2000"));
        assert!(text.trim_end().ends_with("M  END"));
        let (atoms, bonds) = blocks(&text);
        assert_eq!(atoms.len(), 3);
        assert_eq!(bonds.len(), 2);
        assert_eq!(atoms[2][3], "O");
        assert_eq!(bonds[1][..4], ["2", "3", "1", "0"]);
    }

    /// A structure beyond V2000's three-digit counts is written as V3000, every atom, bond
    /// and charge kept, and reads back whole.
    #[test]
    fn a_large_structure_is_written_as_v3000() {
        let mut mol = Molecule::default();
        let mut prev = None;
        for k in 0..1200 {
            let charge = if k == 7 { 1 } else { 0 };
            let id = mol.add_atom(
                "C".to_owned(),
                [k as f32 * 1.3, (k % 2) as f32 * 0.75],
                charge,
            );
            if let Some(p) = prev {
                mol.add_bond(p, id, BondOrder::Single);
            }
            prev = Some(id);
        }
        let text = to_molfile(&mol, &Config::default()).unwrap();
        assert!(text.lines().nth(3).unwrap().ends_with("V3000"));
        assert!(text.contains("M  V30 COUNTS 1200 1199 0 0 0"));
        assert!(
            text.contains("M  V30 8 C 9.1000 -0.7500 0 0 CHG=1"),
            "{}",
            &text[..600]
        );
        let read = crate::three_d::read_molfile(&text).expect("reads back");
        assert_eq!((read.num_atoms(), read.num_bonds()), (1200, 1199));
    }

    #[test]
    fn y_is_flipped_and_the_scale_kept() {
        let text = to_molfile(&ethanol(), &Config::default()).unwrap();
        let (atoms, _) = blocks(&text);
        let coord = |i: usize, j: usize| atoms[i][j].parse::<f64>().unwrap();
        assert_eq!(coord(1, 0), 1.3);
        assert_eq!(coord(1, 1), -0.75, "the editor's y points down");
        assert_eq!(coord(1, 2), 0.0);
    }

    #[test]
    fn charges_go_into_m_chg() {
        let mut mol = Molecule::default();
        let n = mol.add_atom("N".to_owned(), [0.0, 0.0], 1);
        let o = mol.add_atom("O".to_owned(), [1.5, 0.0], -1);
        mol.add_bond(n, o, BondOrder::Single);
        let text = to_molfile(&mol, &Config::default()).unwrap();
        let chg = text.lines().find(|l| l.starts_with("M  CHG")).unwrap();
        let fields: Vec<&str> = chg.split_whitespace().collect();
        assert_eq!(fields[2..], ["2", "1", "1", "2", "-1"]);
    }

    #[test]
    fn wedges_become_bond_stereo_flags() {
        let mut mol = ethanol();
        let ids: Vec<u32> = mol.atoms.iter().map(|a| a.id).collect();
        let f = mol.add_atom("F".to_owned(), [1.3, 2.25], 0);
        let cl = mol.add_atom("Cl".to_owned(), [1.3, -0.75], 0);
        let wedge = mol.add_bond(ids[1], f, BondOrder::Single);
        let hash = mol.add_bond(ids[1], cl, BondOrder::Single);
        for b in &mut mol.bonds {
            if b.id == wedge {
                b.stereo = BondStereo::WedgeUp;
            } else if b.id == hash {
                b.stereo = BondStereo::WedgeDown;
            }
        }
        let text = to_molfile(&mol, &Config::default()).unwrap();
        let (_, bonds) = blocks(&text);
        assert_eq!(bonds[2][..4], ["2", "4", "1", "1"]);
        assert_eq!(bonds[3][..4], ["2", "5", "1", "6"]);
        assert_eq!(&text.lines().nth(3).unwrap()[12..15], "  1", "chiral flag");
    }

    #[test]
    fn abbreviations_are_expanded() {
        let mut mol = Molecule::default();
        let c = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let ome = mol.add_atom("OMe".to_owned(), [1.5, 0.0], 0);
        mol.add_bond(c, ome, BondOrder::Single);
        let text = to_molfile(&mol, &Config::default()).unwrap();
        let (atoms, bonds) = blocks(&text);
        let elements: Vec<&str> = atoms.iter().map(|a| a[3].as_str()).collect();
        assert_eq!(elements, ["C", "O", "C"], "C–O–CH3");
        assert_eq!(bonds.len(), 2);
    }

    #[test]
    fn formatted_abbreviations_are_expanded() {
        let mut mol = Molecule::default();
        let c = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let ester = mol.add_atom("CO_2Me".to_owned(), [1.5, 0.0], 0);
        mol.add_bond(c, ester, BondOrder::Single);
        let expanded = expand_labels(&mol, &Config::default()).unwrap();
        let mut elements: Vec<&str> = expanded.atoms.iter().map(|a| a.element.as_str()).collect();
        elements.sort_unstable();
        assert_eq!(elements, ["C", "C", "C", "O", "O"]);
    }

    /// Each atom written out of a label is of that label — those of labels a fragment brings
    /// in too — while the drawing's own atoms are of none: what [`atom_sources`] cannot tell
    /// (it names only a label's own atom, and gives `None` for the rest as for any atom added).
    #[test]
    fn the_atoms_written_out_of_a_label_are_traced_to_it() {
        let mut config = Config::default();
        config.fragments.push(fragment("Yy", &["C", "OMe"]));
        let mut mol = Molecule::default();
        let c = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let ome = mol.add_atom("OMe".to_owned(), [1.5, 0.0], 0);
        let y = mol.add_atom("Yy".to_owned(), [-1.5, 0.0], 0);
        mol.add_bond(c, ome, BondOrder::Single);
        mol.add_bond(c, y, BondOrder::Single);
        let sources = atom_sources(&mol, &config).unwrap();
        let labels = label_sources(&mol, &config).unwrap();
        assert_eq!(labels.len(), sources.len());
        // C; OMe's O and C; Yy's C and its OMe's O and C.
        assert_eq!(labels.len(), 6);
        assert_eq!(labels[0], None, "the drawing's own carbon");
        assert_eq!(labels.iter().filter(|l| **l == Some(ome)).count(), 2);
        assert_eq!(labels.iter().filter(|l| **l == Some(y)).count(), 3);
        // The label's own atom is the one atom_sources names; the others it does not.
        for (label, source) in labels.iter().zip(&sources) {
            if source.is_none() {
                assert!(label.is_some(), "every atom added here came from a label");
            }
        }
        assert_eq!(plain_text("OC_{12}H_{25}"), "OC12H25");
    }

    /// A fragment of the user's own (no atom of it known to the library).
    fn fragment(name: &str, atoms: &[&str]) -> chembuider_rs::config::FragmentDef {
        use chembuider_rs::config::{FragAtomDef, FragBondDef, FragmentDef};
        FragmentDef {
            name: name.to_owned(),
            atoms: atoms
                .iter()
                .enumerate()
                .map(|(i, element)| FragAtomDef {
                    element: (*element).to_owned(),
                    pos: [1.5 * i as f32, 0.0],
                    charge: 0,
                })
                .collect(),
            bonds: (1..atoms.len())
                .map(|i| FragBondDef {
                    begin: i - 1,
                    end: i,
                    order: BondOrder::Single,
                })
                .collect(),
            attach_idx: 0,
            next_attach_idx: None,
        }
    }

    fn elements_of(mol: &Molecule) -> Vec<String> {
        let mut elements: Vec<String> = mol.atoms.iter().map(|a| a.element.clone()).collect();
        elements.sort_unstable();
        elements
    }

    /// Fragments holding abbreviations, themselves in a fragment, are expanded all the way
    /// down: Zz = C–Yy, Yy = C–OMe.
    #[test]
    fn fragments_in_fragments_are_expanded_in_turn() {
        let mut config = Config::default();
        config.fragments.push(fragment("Yy", &["C", "OMe"]));
        config.fragments.push(fragment("Zz", &["C", "Yy"]));
        let mut mol = Molecule::default();
        let c = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let z = mol.add_atom("Zz".to_owned(), [1.5, 0.0], 0);
        mol.add_bond(c, z, BondOrder::Single);
        let expanded = expand_labels(&mol, &config).unwrap();
        // C–C–C–O–C (the Zz carbon, the Yy carbon, and OMe).
        assert_eq!(elements_of(&expanded), ["C", "C", "C", "C", "O"]);
        assert_eq!(expanded.bonds.len(), 4);
        // And the molfile, which the 3D build reads.
        let (atoms, _) = blocks(&to_molfile(&mol, &config).unwrap());
        assert_eq!(atoms.len(), 5);
    }

    /// A fragment that holds itself, directly or through another, is refused rather than
    /// expanded for ever; a label with no reading inside a fragment is reported as unknown.
    #[test]
    fn fragments_that_hold_themselves_are_refused() {
        let mut config = Config::default();
        config.fragments.push(fragment("Aa", &["C", "Bb"]));
        config.fragments.push(fragment("Bb", &["C", "Aa"]));
        config.fragments.push(fragment("Ww", &["C", "Qx"]));
        let mut mol = Molecule::default();
        let c = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let a = mol.add_atom("Aa".to_owned(), [1.5, 0.0], 0);
        mol.add_bond(c, a, BondOrder::Single);
        match expand_labels(&mol, &config) {
            Err(Error::NestedFragments(labels)) => {
                assert!(labels == ["Aa"] || labels == ["Bb"], "{labels:?}")
            }
            other => panic!("expected the loop to be refused, got {other:?}"),
        }
        let mut mol = Molecule::default();
        let c = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let w = mol.add_atom("Ww".to_owned(), [1.5, 0.0], 0);
        mol.add_bond(c, w, BondOrder::Single);
        assert_eq!(
            expand_labels(&mol, &config),
            Err(Error::UnknownLabels(vec!["Qx".to_owned()]))
        );
    }

    /// `c1`, then one `label` on it.
    fn ethane_with(label: &str) -> Molecule {
        let mut mol = Molecule::default();
        let a = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let b = mol.add_atom("C".to_owned(), [1.5, 0.0], 0);
        let x = mol.add_atom(label.to_owned(), [2.25, 1.3], 0);
        mol.add_bond(a, b, BondOrder::Single);
        mol.add_bond(b, x, BondOrder::Single);
        mol
    }

    /// D is one of the editor's fragments, which holds a D: it is an atom all the same.
    #[test]
    fn deuterium_and_tritium_are_hydrogens_with_a_mass() {
        let config = Config::default();
        for (label, mass) in [("D", 2), ("T", 3)] {
            let mol = ethane_with(label);
            assert_eq!(expand_labels(&mol, &config).unwrap(), mol);
            assert_eq!(label_sources(&mol, &config).unwrap(), [None; 3]);
            let text = to_molfile(&mol, &config).unwrap();
            assert_eq!(elements(&text), ["C", "C", "H"]);
            assert!(
                text.contains(&format!("\nM  ISO  1   3   {mass}\n")),
                "{text}"
            );
            let read = crate::three_d::engine::read(&text).unwrap();
            assert_eq!(read.atom(2).isotope, mass);
            let mut v3000 = String::new();
            let index = mol.atoms.iter().zip(1..).map(|(a, i)| (a.id, i)).collect();
            write_v3000(&mut v3000, &mol, &index, &[0, 0], 0);
            assert!(v3000.contains(&format!("0 0 MASS={mass}\n")), "{v3000}");
        }
    }

    #[test]
    fn a_deuterated_molecule_is_built_in_3d() {
        let model = crate::three_d::generate(
            &ethane_with("D"),
            &Config::default(),
            crate::three_d::ForceField::Mmff94,
            Default::default(),
        )
        .unwrap();
        assert_eq!(model.formula, "C2H6");
        assert_eq!(model.atoms[2].element, "H");
        let length = model.distance(1, 2);
        assert!((1.05..1.15).contains(&length), "{length}");
    }

    /// A fragment of the user's named T comes before tritium.
    #[test]
    fn a_users_fragment_named_like_an_isotope_is_expanded() {
        let mut config = Config::default();
        config.fragments.push(fragment("T", &["C", "O"]));
        let expanded = expand_labels(&ethane_with("T"), &config).unwrap();
        assert_eq!(elements_of(&expanded), ["C", "C", "C", "O"]);
    }

    /// `label` with `charge` on carbons, a bond for each digit of `orders`; far enough apart that what
    /// a label brings in lands on none, or `near` as they are drawn.
    fn on_carbons(label: &str, charge: i8, orders: &str, near: bool) -> Molecule {
        let mut mol = Molecule::default();
        let x = mol.add_atom(label.to_owned(), [0.0, 0.0], charge);
        let away = if near { 1.5 } else { 60.0 };
        for (k, order) in orders.chars().enumerate() {
            let (sin, cos) = (k as f32 * 2.094).sin_cos();
            let c = mol.add_atom("C".to_owned(), [away * cos, away * sin], 0);
            let order = match order {
                '1' => BondOrder::Single,
                _ => BondOrder::Double,
            };
            mol.add_bond(x, c, order);
        }
        mol
    }

    /// The SMILES, the molecule that 3D is made of and the name are those of the drawing after `x` was
    /// used on it, with its formula and its charge; where `x` leaves the label, they refuse it.
    #[test]
    fn labels_are_read_everywhere_as_x_expands_them() {
        use chembuider_rs::naming::{NameResult, iupac_name_with_config};
        use chembuider_rs::reaction::MolecularFormula;
        let config = Config {
            fragments: crate::fragments::FragmentStore::at("/no-such-dir").fragments(),
            ..Config::embedded()
        };
        let mut labels: Vec<String> = config.fragments.iter().map(|f| f.name.clone()).collect();
        let more = "CH2 CH CH3 NH NHMe NMe NMe2 NMe3 NEt3 PPh3 SMe SMe2 SO2 SO CO CO2 SO3 COOH CN \
                    CHO CONH2 NHBoc OAc OTf OTBS OEt OPh CPh3 SiMe3 BF3 BF4 NMe4 B(OH)2 CH_3 CO_2Et \
                    MeOPh EtPh HOOC OC_{12}H_{25} boc R Qq";
        labels.extend(more.split_whitespace().map(str::to_owned));
        labels.retain(|l| !is_atom(l, &config));
        let name = |mol: &Molecule| match iupac_name_with_config(mol, &config) {
            NameResult::Ok(name) => Ok(name),
            NameResult::Unsupported(why) => Err(why),
        };
        let net = |mol: &Molecule| mol.atoms.iter().map(|a| i32::from(a.charge)).sum::<i32>();
        let (mut wrong, mut read, mut charged) = (Vec::new(), 0, 0);
        for label in &labels {
            for (orders, near) in [
                ("1", false),
                ("1", true),
                ("11", false),
                ("2", false),
                ("", false),
            ] {
                for charge in [0, 1, -1] {
                    let mol = on_carbons(label, charge, orders, near);
                    let mut editor = chembuider_rs::ChemStructEditor::default();
                    editor.config = config.clone();
                    editor.molecule = mol.clone();
                    // The labels in fragments too, until nothing more is done.
                    let left = loop {
                        let atoms = editor.molecule.atoms.len();
                        let left = editor.expand_all_labels();
                        if editor.molecule.atoms.len() == atoms {
                            break left;
                        }
                    };
                    let drawn = &editor.molecule;
                    let mut is = |what: &str, right: bool| {
                        if !right {
                            wrong.push(format!("{label} {charge:+} {orders:?}: {what}"));
                        }
                    };
                    let smiles = crate::smiles::compute(&mol, &config);
                    let molfile = to_molfile(&mol, &config);
                    if !left.is_empty() {
                        let unknown = vec![plain_text(label)];
                        is("3D", molfile == Err(Error::UnknownLabels(unknown)));
                        is("SMILES", smiles.is_err());
                        is(
                            "name",
                            name(&mol).is_err_and(|e| e.starts_with("unknown label")),
                        );
                        continue;
                    }
                    read += 1;
                    charged += usize::from(net(drawn) != 0);
                    is("charge", net(drawn) == i32::from(charge));
                    let of = MolecularFormula::of(drawn).plain();
                    let molfile = molfile.unwrap();
                    // (An atom alone shows no hydrogens in the editor, nor does a metal: 3D gives
                    // them theirs, labels or not.)
                    if !(orders.is_empty() && charge == 0) && label != "MgBr" {
                        is("3D formula", formula(&molfile) == of);
                    }
                    let chg = molfile.lines().filter(|l| l.starts_with("M  CHG"));
                    let values = chg.flat_map(|l| l.split_whitespace().skip(4).step_by(2));
                    let sum: i32 = values.map(|v| v.parse::<i32>().unwrap()).sum();
                    is("3D charge", sum == i32::from(charge));
                    is("SMILES", smiles == crate::smiles::compute(drawn, &config));
                    is("name", name(&mol) == name(drawn));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "{} of them: {:#?}",
            wrong.len(),
            &wrong[..wrong.len().min(40)]
        );
        assert!(
            read > 500 && charged > 60,
            "{read} read, {charged} with a charge"
        );
    }

    /// The examples of the report: they were neutral, or not read.
    #[test]
    fn the_charge_of_a_label_is_in_the_smiles_and_in_the_model() {
        let config = Config::default();
        for (label, charge, orders, smiles, formula) in [
            ("NH2", 1, "11", "C[NH2+]C", "C2H8N"),
            ("NMe2", 1, "11", "C[N+](C)(C)C", "C4H12N"),
            ("OH", 1, "11", "C[OH+]C", "C2H7O"),
            ("NMe3", 1, "1", "C[N+](C)(C)C", "C4H12N"),
            ("BF3", -1, "1", "C[B-](F)(F)F", "CH3BF3"),
            ("OAc", -1, "", "CC(=O)[O-]", "C2H3O2"),
            ("NO2", 0, "1", "C[N+](=O)[O-]", "CH3NO2"),
        ] {
            let mol = on_carbons(label, charge, orders, true);
            assert_eq!(
                crate::smiles::compute(&mol, &config).as_deref(),
                Ok(smiles),
                "{label}"
            );
            let model = crate::three_d::generate(
                &mol,
                &config,
                crate::three_d::ForceField::Mmff94,
                Default::default(),
            )
            .unwrap();
            assert_eq!(model.formula, formula, "{label}");
            assert_eq!(
                model.molfile.contains("M  CHG"),
                label == "NO2" || charge != 0
            );
        }
        // Not neutral without a word: they have no structure.
        for (label, charge, orders) in [
            ("CO2", -1, "1"),
            ("SO3", -1, "1"),
            ("Ph", 1, "1"),
            ("Ph", 0, "11"),
        ] {
            let mol = on_carbons(label, charge, orders, true);
            assert!(crate::smiles::compute(&mol, &config).is_err(), "{label}");
            assert_eq!(
                to_molfile(&mol, &config),
                Err(Error::UnknownLabels(vec![label.to_owned()]))
            );
        }
    }

    /// The rings of a label are its own, though they come to lie on one that is drawn: triphenylmethyl
    /// on a phenyl ring lost atoms to it.
    #[test]
    fn a_label_beside_a_ring_is_not_fused_to_it() {
        for (label, meant) in [
            ("Tr", "C25H20"),
            ("TBDPS", "C22H24Si"),
            ("TES", "C12H20Si"),
            ("Ph", "C12H10"),
        ] {
            let mut mol = Molecule::default();
            let ring: Vec<u32> = (0..6)
                .map(|i| {
                    let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_3).sin_cos();
                    mol.add_atom("C".to_owned(), [1.5 * cos, 1.5 * sin], 0)
                })
                .collect();
            for i in 0..6 {
                let order = if i % 2 == 0 {
                    BondOrder::Double
                } else {
                    BondOrder::Single
                };
                mol.add_bond(ring[i], ring[(i + 1) % 6], order);
            }
            let x = mol.add_atom(label.to_owned(), [3.0, 0.0], 0);
            mol.add_bond(ring[0], x, BondOrder::Single);
            let text = to_molfile(&mol, &Config::default()).unwrap();
            assert_eq!(formula(&text), meant, "{label}");
        }
    }

    #[test]
    fn unknown_labels_are_refused() {
        let mut mol = ethanol();
        mol.add_atom("Xq".to_owned(), [5.0, 0.0], 0);
        mol.add_atom("R1".to_owned(), [6.0, 0.0], 0);
        match to_molfile(&mol, &Config::default()) {
            Err(Error::UnknownLabels(labels)) => assert_eq!(labels, ["R1", "Xq"]),
            other => panic!("expected the labels to be refused, got {other:?}"),
        }
    }

    #[test]
    fn empty_drawings_and_quadruple_bonds_are_refused() {
        assert_eq!(
            to_molfile(&Molecule::default(), &Config::default()),
            Err(Error::Empty)
        );
        let mut mol = Molecule::default();
        let a = mol.add_atom("Mo".to_owned(), [0.0, 0.0], 0);
        let b = mol.add_atom("Mo".to_owned(), [1.5, 0.0], 0);
        mol.add_bond(a, b, BondOrder::Quadruple);
        assert_eq!(
            to_molfile(&mol, &Config::default()),
            Err(Error::QuadrupleBond)
        );
    }
}
