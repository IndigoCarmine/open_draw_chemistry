//! Segments of a 3D model: parts of it, as a PDB file's residues are, each with a name, a
//! number and a chain, and with its own colour rule, display style, visibility, size and
//! opacity.
//!
//! A model has none until the user makes some (from the atoms selected, by cutting at a bond,
//! by molecule, or by the 2D drawing's labels), and every setting of a new segment follows the
//! view, so making one changes nothing on screen. Without segments everything is as it was:
//! the view, the pictures, the exports and the saved files.
//!
//! [`Segments`] lives in [`super::Edit3d`] beside the restraints: it is part of the undo
//! history, follows the atoms when some are deleted, and follows the drawing's atoms when the
//! model is generated again from the drawing (see [`super::carry`]). A package saves it in `model3d/meta.json`; PDB and MOL2 exports
//! write it as residues (see [`super::export_with`]), and reading such a file with two
//! residues or more makes them segments again.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use serde::{Deserialize, Deserializer, Serialize};

use super::geom::Graph;

/// The longest name a segment has: a PDB residue name's three columns.
pub const NAME_LEN: usize = 3;
/// The name of a new segment, PDB's name for an unknown ligand.
pub const DEFAULT_NAME: &str = "UNL";
/// The chain of a new segment.
pub const DEFAULT_CHAIN: char = 'A';
/// How much larger or smaller a segment's atoms may be drawn.
pub const SCALE_RANGE: RangeInclusive<f32> = 0.3..=3.0;
/// The numbers a PDB residue's four columns hold.
pub const NUMBER_RANGE: RangeInclusive<i32> = -999..=9999;

/// The colours a segment starts with for when its colour rule is changed to one that uses a
/// colour (it follows the view until then): one after another, by the segment's id.
const PALETTE: [[u8; 3]; 10] = [
    [0x4E, 0x79, 0xA7],
    [0xF2, 0x8E, 0x2B],
    [0xE1, 0x57, 0x59],
    [0x76, 0xB7, 0xB2],
    [0x59, 0xA1, 0x4F],
    [0xED, 0xC9, 0x48],
    [0xB0, 0x7A, 0xA1],
    [0xFF, 0x9D, 0xA7],
    [0x9C, 0x75, 0x5F],
    [0xBA, 0xB0, 0xAC],
];

/// What colours a segment's atoms. One a later version added reads as [`Self::FollowView`]
/// (see [`crate::serde_compat`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub enum SegmentColor {
    /// As the view colours every other atom.
    #[default]
    FollowView,
    /// By element.
    Element,
    /// Every atom in the segment's colour ([`Segment::rgb`]).
    Uniform,
    /// The carbons in the segment's colour, the other atoms by element.
    Carbon,
}
crate::serde_compat::lenient_unit_enum!(SegmentColor);

impl SegmentColor {
    pub const ALL: [Self; 4] = [Self::FollowView, Self::Element, Self::Uniform, Self::Carbon];

    pub fn label(self) -> &'static str {
        match self {
            Self::FollowView => t!("three_d.segments.color_follow_view"),
            Self::Element => t!("three_d.segments.color_element"),
            Self::Uniform => t!("three_d.segments.color_uniform"),
            Self::Carbon => t!("three_d.segments.color_carbon"),
        }
    }

    /// Whether the rule paints with the segment's colour.
    pub fn uses_rgb(self) -> bool {
        matches!(self, Self::Uniform | Self::Carbon)
    }
}

/// How a segment's atoms are drawn. One a later version added reads as [`Self::FollowView`]
/// (see [`crate::serde_compat`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub enum SegmentStyle {
    /// In the view's style.
    #[default]
    FollowView,
    BallAndStick,
    Spheres,
    Wireframe,
}
crate::serde_compat::lenient_unit_enum!(SegmentStyle);

impl SegmentStyle {
    pub const ALL: [Self; 4] = [
        Self::FollowView,
        Self::BallAndStick,
        Self::Spheres,
        Self::Wireframe,
    ];
}

/// One segment: a residue of the PDB file the model is written as, and how its atoms are shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Segment {
    /// What [`Segments::of_atom`] names it by; unique among the model's segments.
    pub id: u32,
    /// The PDB residue name (resName): at most [`NAME_LEN`] printable ASCII characters.
    pub name: String,
    /// The PDB residue number (resSeq), within [`NUMBER_RANGE`].
    pub number: i32,
    /// The PDB chain (chainID).
    pub chain: char,
    pub color: SegmentColor,
    /// The colour [`SegmentColor::Uniform`] and [`SegmentColor::Carbon`] paint with (sRGB).
    /// Kept apart from the rule, so going back to a rule keeps the colour chosen.
    pub rgb: [u8; 3],
    pub style: SegmentStyle,
    pub visible: bool,
    /// The atoms' size against what the style draws, within [`SCALE_RANGE`].
    pub scale: f32,
    /// 0 (clear) to 1 (opaque).
    pub opacity: f32,
}

impl Default for Segment {
    fn default() -> Self {
        Self {
            id: 0,
            name: DEFAULT_NAME.to_owned(),
            number: 1,
            chain: DEFAULT_CHAIN,
            color: SegmentColor::default(),
            rgb: PALETTE[0],
            style: SegmentStyle::default(),
            visible: true,
            scale: 1.0,
            opacity: 1.0,
        }
    }
}

impl Segment {
    /// A new segment `id` numbered `number`, every setting following the view.
    pub fn new(id: u32, number: i32) -> Self {
        Self {
            id,
            number,
            rgb: PALETTE[(id as usize).saturating_sub(1) % PALETTE.len()],
            ..Self::default()
        }
    }

    /// Whether the segment is drawn as the view draws every other atom: shown, in its colours
    /// and style, at its size, opaque.
    pub fn follows_view(&self) -> bool {
        self.visible
            && self.color == SegmentColor::FollowView
            && self.style == SegmentStyle::FollowView
            && self.scale == 1.0
            && self.opacity == 1.0
    }

    /// The segment with every value within what it may be.
    fn cleaned(mut self) -> Self {
        self.name = clean_name(&self.name);
        self.number = self
            .number
            .clamp(*NUMBER_RANGE.start(), *NUMBER_RANGE.end());
        self.chain = clean_chain(self.chain);
        self.scale = if self.scale.is_finite() {
            self.scale.clamp(*SCALE_RANGE.start(), *SCALE_RANGE.end())
        } else {
            1.0
        };
        self.opacity = if self.opacity.is_finite() {
            self.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self
    }
}

/// `text` as a segment's name: its first [`NAME_LEN`] printable ASCII characters (no spaces),
/// or [`DEFAULT_NAME`] when it has none.
pub fn clean_name(text: &str) -> String {
    let name: String = text
        .chars()
        .filter(char::is_ascii_graphic)
        .take(NAME_LEN)
        .collect();
    if name.is_empty() {
        DEFAULT_NAME.to_owned()
    } else {
        name
    }
}

/// `chain` as a segment's chain: a printable ASCII character or a space, else [`DEFAULT_CHAIN`].
pub fn clean_chain(chain: char) -> char {
    if chain.is_ascii_graphic() || chain == ' ' {
        chain
    } else {
        DEFAULT_CHAIN
    }
}

/// The segments of a model: which one each atom is in, and the segments themselves.
///
/// Every atom is in one segment or in none. A model without segments has an empty
/// [`Segments::of_atom`] and [`Segments::list`] (the default), and every segment in the list
/// has atoms: one left without any is let go.
///
/// Read leniently ([`Segments::from_json`]), wherever it is read (a package's 3D model, an
/// `.odasm` monomer, an embedded model's look): a segment that cannot be read is left out, and
/// segments that cannot be read at all are none, rather than failing what holds them.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Segments {
    /// The segment (by [`Segment::id`]) each atom of the model is in, by index; empty when
    /// there are no segments.
    pub of_atom: Vec<Option<u32>>,
    /// The segments, in the order they are listed and written.
    pub list: Vec<Segment>,
}

/// Why a bond does not cut its segment in two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitError {
    /// No such bond.
    NoBond,
    /// Its atoms are in different segments already.
    Boundary,
    /// It is in a ring: the two sides stay joined.
    InRing,
}

impl std::fmt::Display for SplitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoBond => t!("three_d.segments.split_no_bond"),
            Self::Boundary => t!("three_d.segments.split_boundary"),
            Self::InRing => t!("three_d.segments.split_in_ring"),
        })
    }
}

impl<'de> Deserialize<'de> for Segments {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from_json(serde_json::Value::deserialize(deserializer)?).0)
    }
}

impl Segments {
    /// The segments `value` holds, as [`Segments`] is written, and how many of its segments
    /// were left out. A segment that cannot be read (a later version's, of a shape this one
    /// does not know) is left out, the others kept: its atoms are then in no segment, once
    /// [`Segments::normalized`]. Without an atom list that can be read, or not an object at
    /// all, there are none (and every segment listed is left out). A field left out reads as
    /// empty. Not normalized: whether they fit the model is for [`Segments::normalized`].
    pub fn from_json(value: serde_json::Value) -> (Self, usize) {
        let serde_json::Value::Object(mut fields) = value else {
            return (Self::default(), 0);
        };
        let list = match fields.remove("list") {
            Some(serde_json::Value::Array(values)) => {
                crate::serde_compat::Known::<Segment>::from_values(values)
            }
            _ => crate::serde_compat::Known::default(),
        };
        let of_atom = fields
            .remove("of_atom")
            .map_or(Ok(Vec::new()), serde_json::from_value);
        match of_atom {
            Ok(of_atom) => (
                Self {
                    of_atom,
                    list: list.items,
                },
                list.left_out,
            ),
            Err(_) => (Self::default(), list.items.len() + list.left_out),
        }
    }

    /// No segments, for as long as needed.
    pub fn none() -> &'static Segments {
        static NONE: Segments = Segments {
            of_atom: Vec::new(),
            list: Vec::new(),
        };
        &NONE
    }

    /// Whether the model has no segments.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Whether these are segments of a model of `atoms` atoms (none always are).
    pub fn fits(&self, atoms: usize) -> bool {
        self.is_empty() || self.of_atom.len() == atoms
    }

    /// The segment with id `id`.
    pub fn segment(&self, id: u32) -> Option<&Segment> {
        self.list.iter().find(|s| s.id == id)
    }

    pub fn segment_mut(&mut self, id: u32) -> Option<&mut Segment> {
        self.list.iter_mut().find(|s| s.id == id)
    }

    /// The segment `atom` is in.
    pub fn of(&self, atom: usize) -> Option<&Segment> {
        self.of_atom
            .get(atom)
            .copied()
            .flatten()
            .and_then(|id| self.segment(id))
    }

    /// The atoms in segment `id`, ascending.
    pub fn atoms_of(&self, id: u32) -> Vec<usize> {
        self.of_atom
            .iter()
            .enumerate()
            .filter(|(_, s)| **s == Some(id))
            .map(|(i, _)| i)
            .collect()
    }

    /// How many atoms each segment has, by id.
    pub fn counts(&self) -> BTreeMap<u32, usize> {
        let mut counts = BTreeMap::new();
        for id in self.of_atom.iter().flatten() {
            *counts.entry(*id).or_insert(0) += 1;
        }
        counts
    }

    /// Whether any atom is in no segment.
    pub fn has_unsegmented(&self) -> bool {
        self.of_atom.iter().any(Option::is_none)
    }

    /// The number a new segment takes: one past the highest.
    pub fn next_number(&self) -> i32 {
        self.list
            .iter()
            .map(|s| s.number)
            .max()
            .map_or(1, |n| n.saturating_add(1))
            .min(*NUMBER_RANGE.end())
    }

    fn next_id(&self) -> u32 {
        self.list.iter().map(|s| s.id).max().map_or(1, |id| id + 1)
    }

    /// These segments made whole for a model of `atoms` atoms: none when they do not fit it,
    /// atoms naming a segment there is none of in no segment, segments without atoms (and a
    /// second segment of an id) let go, and every value within what it may be. The empty
    /// value when no segment is left.
    pub fn normalized(mut self, atoms: usize) -> Self {
        if self.of_atom.len() != atoms {
            return Self::default();
        }
        let mut seen = std::collections::HashSet::new();
        self.list.retain(|s| seen.insert(s.id));
        let counts = self.counts();
        self.list.retain(|s| counts.contains_key(&s.id));
        for id in &mut self.of_atom {
            if id.is_some_and(|i| !seen.contains(&i)) {
                *id = None;
            }
        }
        if self.list.is_empty() {
            return Self::default();
        }
        self.list = self.list.into_iter().map(Segment::cleaned).collect();
        self
    }

    /// The atom list as it is, or every atom in none for a model without segments.
    fn assignment(&self, atoms: usize) -> Vec<Option<u32>> {
        if self.of_atom.len() == atoms {
            self.of_atom.clone()
        } else {
            vec![None; atoms]
        }
    }

    /// These segments with `atoms` (of a model of `count` atoms) taken into a new segment, out
    /// of those they were in; a segment left without atoms is let go. The new segment's id
    /// with them, or `None` when `atoms` names none of the model's.
    pub fn with_new(&self, atoms: &[usize], count: usize) -> Option<(Self, u32)> {
        let atoms: Vec<usize> = atoms.iter().copied().filter(|&a| a < count).collect();
        if atoms.is_empty() {
            return None;
        }
        let mut next = self.clone();
        next.of_atom = self.assignment(count);
        let id = self.next_id();
        next.list.push(Segment::new(id, self.next_number()));
        for a in atoms {
            next.of_atom[a] = Some(id);
        }
        Some((next.normalized(count), id))
    }

    /// These segments with the part holding the bond `a`–`b` cut there in two (the atoms in no
    /// segment count as one part): the smaller side, the one holding `b` when they are as
    /// large, becomes a new segment, set as the part was (a new one follows the view). Its id
    /// with them; an error when the bond does not cut its part in two.
    pub fn split_at(&self, graph: &Graph, a: usize, b: usize) -> Result<(Self, u32), SplitError> {
        let count = graph.len();
        if !graph.bonded(a, b) {
            return Err(SplitError::NoBond);
        }
        let of = self.assignment(count);
        if of[a] != of[b] {
            return Err(SplitError::Boundary);
        }
        let part = of[a];
        // The side of `from` once the bond is cut, within the part.
        let side = |from: usize, without: usize| {
            let mut found = vec![false; count];
            let mut stack = vec![from];
            found[from] = true;
            while let Some(atom) = stack.pop() {
                for &n in graph.neighbors(atom) {
                    if (atom, n) == (from, without) || found[n] || of[n] != part {
                        continue;
                    }
                    found[n] = true;
                    stack.push(n);
                }
            }
            found
        };
        let side_a = side(a, b);
        if side_a[b] {
            return Err(SplitError::InRing);
        }
        let side_b = side(b, a);
        let size = |s: &[bool]| s.iter().filter(|x| **x).count();
        let smaller = if size(&side_a) < size(&side_b) {
            side_a
        } else {
            side_b
        };
        let id = self.next_id();
        let segment = match part.and_then(|p| self.segment(p)) {
            Some(old) => Segment {
                id,
                number: self.next_number(),
                ..old.clone()
            },
            None => Segment::new(id, self.next_number()),
        };
        let mut next = self.clone();
        next.of_atom = of;
        next.list.push(segment);
        for (atom, inside) in smaller.into_iter().enumerate() {
            if inside {
                next.of_atom[atom] = Some(id);
            }
        }
        Ok((next.normalized(count), id))
    }

    /// One segment for each molecule (atoms joined by bonds) of a model with bond graph
    /// `graph`, numbered from 1 in the order of their first atoms.
    pub fn by_molecule(graph: &Graph) -> Self {
        let count = graph.len();
        let mut of_atom = vec![None; count];
        let mut list = Vec::new();
        for start in 0..count {
            if of_atom[start].is_some() {
                continue;
            }
            let id = list.len() as u32 + 1;
            list.push(Segment::new(id, id as i32));
            let mut stack = vec![start];
            of_atom[start] = Some(id);
            while let Some(atom) = stack.pop() {
                for &n in graph.neighbors(atom) {
                    if of_atom[n].is_none() {
                        of_atom[n] = Some(id);
                        stack.push(n);
                    }
                }
            }
        }
        Self { of_atom, list }.normalized(count)
    }

    /// One segment for each of `groups` (a name and its atoms) of a model of `count` atoms,
    /// numbered from 1 in that order; the other atoms in none. An atom in two groups is in the
    /// later one.
    pub fn by_groups(groups: &[(String, Vec<usize>)], count: usize) -> Self {
        let mut of_atom = vec![None; count];
        let mut list = Vec::new();
        for (name, atoms) in groups {
            let id = list.len() as u32 + 1;
            list.push(Segment {
                name: clean_name(name),
                ..Segment::new(id, id as i32)
            });
            for &a in atoms.iter().filter(|&&a| a < count) {
                of_atom[a] = Some(id);
            }
        }
        Self { of_atom, list }.normalized(count)
    }

    /// These segments without segment `id`: its atoms are in none.
    pub fn released(&self, id: u32) -> Self {
        let mut next = self.clone();
        for s in &mut next.of_atom {
            if *s == Some(id) {
                *s = None;
            }
        }
        let count = next.of_atom.len();
        next.normalized(count)
    }

    /// These segments after the model's atoms are renumbered by `map` (old index → new, `None`
    /// for an atom that is gone) into a model with bond graph `next`: an atom the change added
    /// (a hydrogen closing a cut bond) is in the segment of an atom it is bonded to, and a
    /// segment left without atoms is let go.
    pub fn remapped(&self, map: &[Option<usize>], next: &Graph) -> Self {
        if self.is_empty() {
            return Self::default();
        }
        let count = next.len();
        let mut of_atom = vec![None; count];
        let mut kept = vec![false; count];
        for (old, id) in self.of_atom.iter().enumerate() {
            if let Some(new) = map.get(old).copied().flatten().filter(|&n| n < count) {
                of_atom[new] = *id;
                kept[new] = true;
            }
        }
        for atom in 0..count {
            if !kept[atom] {
                of_atom[atom] = next
                    .neighbors(atom)
                    .iter()
                    .find(|&&n| kept[n])
                    .and_then(|&n| of_atom[n]);
            }
        }
        Self {
            of_atom,
            list: self.list.clone(),
        }
        .normalized(count)
    }

    /// The residue `atom` is written as: its segment's name, number and chain.
    pub fn residue_of(&self, atom: usize) -> Option<(&str, i32, char)> {
        self.of(atom).map(|s| (s.name.as_str(), s.number, s.chain))
    }

    /// The segments of a model of `count` atoms read from a file whose atoms are in the
    /// residues `residues` (each atom's name, number and chain, `None` for one the file puts in
    /// none): one segment for each residue, in the order of their first atoms, when there are
    /// two or more; none otherwise.
    pub fn from_residues(residues: &[Option<(String, i32, char)>]) -> Self {
        let count = residues.len();
        let mut keys: Vec<&(String, i32, char)> = Vec::new();
        let mut of_atom = Vec::with_capacity(count);
        for residue in residues {
            of_atom.push(residue.as_ref().map(|r| {
                let index = keys.iter().position(|k| *k == r).unwrap_or_else(|| {
                    keys.push(r);
                    keys.len() - 1
                });
                index as u32 + 1
            }));
        }
        if keys.len() < 2 {
            return Self::default();
        }
        let list = keys
            .iter()
            .enumerate()
            .map(|(i, (name, number, chain))| Segment {
                name: clean_name(name),
                chain: *chain,
                ..Segment::new(i as u32 + 1, *number)
            })
            .collect();
        Self { of_atom, list }.normalized(count)
    }
}

/// What can be done to a model's segments, each one undoable step (see
/// [`super::Job::act_on_segments`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// A new segment of the atoms selected (Ctrl+click, Ctrl+drag).
    FromSelection,
    /// Cut the part holding this bond (its two atoms) in two there.
    Split(usize, usize),
    /// One segment for each molecule.
    ByMolecule,
    /// One segment for each label of the drawing (Ph, OMe, OC₁₂H₂₅) written out into atoms.
    ByLabel,
    /// Put the atoms of segment `id` in none.
    Release(u32),
    /// Leave the model without segments.
    ReleaseAll,
}

/// A label's text as a segment's name: its first [`NAME_LEN`] letters and digits, without the
/// label's markup (`OC_{12}H_{25}` → `OC1`).
pub fn name_from_label(label: &str) -> String {
    clean_name(
        &super::molfile::plain_text(label)
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>(),
    )
}

/// `pdb`, a model as molecule_optimizer_rs writes it (an `ATOM` or `HETATM` line for each
/// atom, in order), with each atom in a segment written in its segment's residue: its name,
/// number and chain in their columns (18–20, 22 and 23–26). The other atoms' lines are left as
/// they are.
pub(crate) fn pdb_with_residues(pdb: &str, segments: &Segments) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(pdb.len());
    let mut atom = 0;
    for line in pdb.split_inclusive('\n') {
        if !(line.starts_with("HETATM") || line.starts_with("ATOM  ")) {
            out.push_str(line);
            continue;
        }
        match segments.residue_of(atom) {
            Some((name, number, chain)) if line.len() > 26 && line.is_char_boundary(26) => {
                out.push_str(&line[..17]);
                let _ = write!(out, "{name:>3} {chain}{number:>4}");
                out.push_str(&line[26..]);
            }
            _ => out.push_str(line),
        }
        atom += 1;
    }
    out
}

/// One substructure of a MOL2 file: its name (`subst_name`), the residue name it is of
/// (`sub_type`), its chain and its atoms.
struct Substructure {
    name: String,
    residue: String,
    chain: String,
    atoms: Vec<usize>,
}

/// The substructures segments make: the atoms in no segment first (named `UNL`, as a file
/// without segments names every atom), then each segment, named by its residue name and
/// number (`LIG2`).
fn substructures(segments: &Segments) -> Vec<Substructure> {
    let mut subs = Vec::new();
    let unsegmented: Vec<usize> = (0..segments.of_atom.len())
        .filter(|&a| segments.of_atom[a].is_none())
        .collect();
    if !unsegmented.is_empty() {
        subs.push(Substructure {
            name: DEFAULT_NAME.to_owned(),
            residue: DEFAULT_NAME.to_owned(),
            chain: "****".to_owned(),
            atoms: unsegmented,
        });
    }
    for s in &segments.list {
        subs.push(Substructure {
            name: format!("{}{}", s.name, s.number),
            residue: s.name.clone(),
            chain: if s.chain == ' ' {
                "****".to_owned()
            } else {
                s.chain.to_string()
            },
            atoms: segments.atoms_of(s.id),
        });
    }
    subs
}

/// `mol2`, a model as molecule_optimizer_rs writes it (one molecule, its atoms in order, every
/// one in the substructure `1 UNL`), with each segment a substructure of its own: the atoms'
/// `subst_id` and `subst_name`, the count in the molecule record and a `@<TRIPOS>SUBSTRUCTURE`
/// section after the bonds. `bonds` are the model's (atom index pairs), for the bonds that
/// leave each substructure. Without segments it is returned as it is.
pub(crate) fn mol2_with_residues(
    mol2: &str,
    segments: &Segments,
    bonds: &[(usize, usize)],
) -> String {
    use molecule_optimizer_rs::io::mol2::Mol2AtomRecord;
    if segments.is_empty() {
        return mol2.to_owned();
    }
    let subs = substructures(segments);
    let mut subst_of = vec![0; segments.of_atom.len()];
    for (k, sub) in subs.iter().enumerate() {
        for &a in &sub.atoms {
            subst_of[a] = k;
        }
    }
    let mut out = String::with_capacity(mol2.len() + 64 * subs.len());
    let mut section = "";
    let mut molecule_line = 0;
    let mut atom = 0;
    for line in mol2.lines() {
        if line.starts_with("@<TRIPOS>") {
            if section == "@<TRIPOS>BOND" {
                write_substructures(&mut out, &subs, &subst_of, bonds);
            }
            section = line.trim_end();
            molecule_line = 0;
            out.push_str(line);
            out.push('\n');
            continue;
        }
        match section {
            "@<TRIPOS>MOLECULE" => {
                molecule_line += 1;
                // The second line counts atoms, bonds and substructures.
                let fields: Vec<&str> = line.split_whitespace().collect();
                if molecule_line == 2 && fields.len() >= 3 {
                    let mut counts = fields.clone();
                    let n = subs.len().to_string();
                    counts[2] = &n;
                    out.push_str(&counts.join(" "));
                    out.push('\n');
                    continue;
                }
            }
            "@<TRIPOS>ATOM" => {
                if let (Some(mut record), Some(&k)) =
                    (Mol2AtomRecord::from_line(line), subst_of.get(atom))
                {
                    record.subst_id = k as i32 + 1;
                    record.subst_name = subs[k].name.clone();
                    out.push_str(&record.to_line());
                    out.push('\n');
                    atom += 1;
                    continue;
                }
            }
            _ => {}
        }
        out.push_str(line);
        out.push('\n');
    }
    if section == "@<TRIPOS>BOND" {
        write_substructures(&mut out, &subs, &subst_of, bonds);
    }
    out
}

/// The `@<TRIPOS>SUBSTRUCTURE` section for `subs`: each one's id, name and first atom, as a
/// residue, with its chain, residue name and the bonds that leave it.
fn write_substructures(
    out: &mut String,
    subs: &[Substructure],
    subst_of: &[usize],
    bonds: &[(usize, usize)],
) {
    use std::fmt::Write as _;
    let _ = writeln!(out, "@<TRIPOS>SUBSTRUCTURE");
    for (k, sub) in subs.iter().enumerate() {
        let root = sub.atoms.first().map_or(1, |a| a + 1);
        let leaving = bonds
            .iter()
            .filter(|&&(a, b)| {
                let (x, y) = (subst_of.get(a), subst_of.get(b));
                x != y && (x == Some(&k) || y == Some(&k))
            })
            .count();
        let _ = writeln!(
            out,
            "{:>6} {:<11} {:>5} RESIDUE {:>11} {:<5} {:<7} {}",
            k + 1,
            sub.name,
            root,
            1,
            sub.chain,
            sub.residue,
            leaving
        );
    }
}

/// The residue (name, number, chain) of each atom of the first molecule of `mol2`, read from
/// its atoms' `subst_id` and `subst_name` and its `@<TRIPOS>SUBSTRUCTURE` section: the name and
/// number from the substructure's name (`LIG2`: `LIG`, 2; one without a number keeps its id),
/// the chain from the section (none when it gives none). `subst` gives each atom's `subst_id`
/// and `subst_name` as the file's reader took them.
pub(crate) fn mol2_residues(
    mol2: &str,
    subst: &[(i32, String)],
) -> Vec<Option<(String, i32, char)>> {
    // subst_id → (sub_type, chain) of the first molecule's substructure section.
    let mut table: std::collections::HashMap<i32, (Option<String>, char)> =
        std::collections::HashMap::new();
    let mut molecules = 0;
    let mut in_section = false;
    for line in mol2.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("@<TRIPOS>") {
            if trimmed.eq_ignore_ascii_case("@<TRIPOS>MOLECULE") {
                molecules += 1;
            }
            in_section = molecules == 1 && trimmed.eq_ignore_ascii_case("@<TRIPOS>SUBSTRUCTURE");
            continue;
        }
        if !in_section {
            continue;
        }
        let fields: Vec<&str> = trimmed.split_whitespace().collect();
        let Some(id) = fields.first().and_then(|f| f.parse::<i32>().ok()) else {
            continue;
        };
        let chain = fields
            .get(5)
            .and_then(|c| {
                let mut chars = c.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Some(c),
                    _ => None,
                }
            })
            .unwrap_or(' ');
        let residue = fields.get(6).map(|s| (*s).to_owned());
        table.insert(id, (residue, chain));
    }
    subst
        .iter()
        .map(|(id, name)| {
            let (residue, chain) = table.get(id).cloned().unwrap_or((None, ' '));
            let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            let (prefix, number) = name.split_at(name.len() - digits);
            let (name, number) = match (number.parse::<i32>(), residue) {
                (Ok(n), Some(r)) if prefix == r => (r, n),
                (Ok(n), _) if !prefix.is_empty() => (prefix.to_owned(), n),
                _ => (name.clone(), *id),
            };
            Some((name, number, chain))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Propane C0–C1–C2 with a hydrogen on each end (H3 on C0, H4 on C2), and a separate water
    /// O5–H6.
    fn graph() -> Graph {
        Graph::new(7, [(0, 1), (1, 2), (0, 3), (2, 4), (5, 6)])
    }

    #[test]
    fn a_new_segment_takes_the_atoms_from_the_ones_they_were_in() {
        let none = Segments::default();
        assert!(none.is_empty() && none.fits(7) && none.fits(3));
        let (one, first) = none.with_new(&[0, 3], 7).unwrap();
        assert_eq!(one.atoms_of(first), [0, 3]);
        let s = one.segment(first).unwrap();
        assert_eq!((s.name.as_str(), s.number, s.chain), ("UNL", 1, 'A'));
        assert!(s.follows_view(), "a new segment changes nothing shown");
        let (two, second) = one.with_new(&[3, 1], 7).unwrap();
        assert_eq!(two.atoms_of(first), [0]);
        assert_eq!(two.atoms_of(second), [1, 3]);
        assert_eq!(two.segment(second).unwrap().number, 2);
        // Taking the last atom of the first lets it go.
        let (three, third) = two.with_new(&[0], 7).unwrap();
        assert!(three.segment(first).is_none());
        assert_eq!(three.list.len(), 2);
        assert_eq!(three.segment(third).unwrap().number, 3);
        assert!(one.with_new(&[], 7).is_none());
        assert!(one.with_new(&[9], 7).is_none());
    }

    #[test]
    fn a_bond_cuts_its_part_and_the_smaller_side_becomes_a_segment() {
        let g = graph();
        // C0–C1 in the atoms of no segment: H3 and C0 are the smaller side of propane.
        let (cut, id) = Segments::default().split_at(&g, 1, 0).unwrap();
        assert_eq!(cut.atoms_of(id), [0, 3]);
        assert!(cut.segment(id).unwrap().follows_view());
        // Within a segment the new one is set as it was.
        let (mut one, first) = Segments::default().with_new(&[0, 1, 2, 3, 4], 7).unwrap();
        one.segment_mut(first).unwrap().color = SegmentColor::Uniform;
        one.segment_mut(first).unwrap().name = "PRP".into();
        let (cut, id) = one.split_at(&g, 1, 2).unwrap();
        assert_eq!(cut.atoms_of(id), [2, 4]);
        assert_eq!(cut.atoms_of(first), [0, 1, 3]);
        let new = cut.segment(id).unwrap();
        assert_eq!(
            (new.name.as_str(), new.color),
            ("PRP", SegmentColor::Uniform)
        );
        assert_eq!(new.number, 2);
        // A bond between two segments is not cut again.
        assert_eq!(cut.split_at(&g, 1, 2), Err(SplitError::Boundary));
        assert_eq!(cut.split_at(&g, 0, 2), Err(SplitError::NoBond));
    }

    #[test]
    fn a_bond_in_a_ring_does_not_cut() {
        // Cyclopropane with a methyl: C0–C1–C2–C0, C2–C3.
        let g = Graph::new(4, [(0, 1), (1, 2), (2, 0), (2, 3)]);
        assert_eq!(
            Segments::default().split_at(&g, 0, 1),
            Err(SplitError::InRing)
        );
        // The ring's bond out of it does.
        let (cut, id) = Segments::default().split_at(&g, 2, 3).unwrap();
        assert_eq!(cut.atoms_of(id), [3]);
        // Within a segment that holds only part of the ring, the ring does not join the sides.
        let (part, _) = Segments::default().with_new(&[0, 1], 4).unwrap();
        assert!(part.split_at(&g, 0, 1).is_ok());
    }

    #[test]
    fn molecules_and_groups_make_numbered_segments() {
        let by = Segments::by_molecule(&graph());
        assert_eq!(by.list.len(), 2);
        assert_eq!(by.atoms_of(1), [0, 1, 2, 3, 4]);
        assert_eq!(by.atoms_of(2), [5, 6]);
        assert_eq!((by.list[0].number, by.list[1].number), (1, 2));
        assert!(!by.has_unsegmented());

        let groups = vec![
            ("OC_{12}".to_owned(), vec![0, 3]),
            ("Ph".to_owned(), vec![5]),
        ];
        let by = Segments::by_groups(&groups, 7);
        assert_eq!(by.list[0].name, "OC_");
        assert_eq!(by.list[1].name, "Ph");
        assert_eq!(
            by.of_atom,
            [Some(1), None, None, Some(1), None, Some(2), None]
        );
        assert!(Segments::by_groups(&[], 7).is_empty());
    }

    #[test]
    fn releasing_puts_the_atoms_in_none() {
        let by = Segments::by_molecule(&graph());
        let one = by.released(1);
        assert_eq!(one.list.len(), 1);
        assert_eq!(one.atoms_of(2), [5, 6]);
        assert!(one.of_atom[..5].iter().all(Option::is_none));
        assert_eq!(
            one.released(2),
            Segments::default(),
            "none left: the empty value"
        );
    }

    #[test]
    fn segments_follow_a_deletion() {
        let (one, first) = Segments::default().with_new(&[0, 1, 3], 7).unwrap();
        let (two, second) = one.with_new(&[5, 6], 7).unwrap();
        // C0 and H3 go, and a hydrogen (index 5 of the new model) caps C1; water moves down.
        let map = [None, Some(0), Some(1), None, Some(2), Some(3), Some(4)];
        let next = Graph::new(6, [(0, 1), (1, 2), (3, 4), (0, 5)]);
        let after = two.remapped(&map, &next);
        assert_eq!(after.atoms_of(first), [0, 5]);
        assert_eq!(after.atoms_of(second), [3, 4]);
        // A segment whose atoms all go is let go.
        let map = [Some(0), Some(1), Some(2), Some(3), Some(4), None, None];
        let after = two.remapped(&map, &Graph::new(5, [(0, 1), (1, 2), (0, 3), (2, 4)]));
        assert!(after.segment(second).is_none());
        assert_eq!(after.list.len(), 1);
    }

    #[test]
    fn values_out_of_range_are_brought_in() {
        let segments = Segments {
            of_atom: vec![Some(4), Some(9), None],
            list: vec![
                Segment {
                    id: 4,
                    name: " lig and".into(),
                    number: 123_456,
                    chain: 'あ',
                    scale: 50.0,
                    opacity: f32::NAN,
                    ..Segment::default()
                },
                Segment {
                    id: 4,
                    ..Segment::default()
                },
            ],
        }
        .normalized(3);
        assert_eq!(segments.of_atom, [Some(4), None, None]);
        assert_eq!(segments.list.len(), 1);
        let s = &segments.list[0];
        assert_eq!(s.name, "lig");
        assert_eq!(s.number, 9999);
        assert_eq!(s.chain, 'A');
        assert_eq!((s.scale, s.opacity), (3.0, 1.0));
        assert!(segments.clone().normalized(4).is_empty(), "another model");
    }

    #[test]
    fn residues_read_make_segments_when_there_are_two() {
        let r = |n: &str, i, c| Some((n.to_owned(), i, c));
        let read = Segments::from_residues(&[r("LIG", 1, 'A'), r("LIG", 1, 'A'), r("SOL", 2, 'B')]);
        assert_eq!(read.list.len(), 2);
        assert_eq!(read.of_atom, [Some(1), Some(1), Some(2)]);
        assert_eq!(read.list[1].name, "SOL");
        assert_eq!(read.list[1].chain, 'B');
        assert_eq!(read.list[1].number, 2);
        assert!(read.list.iter().all(Segment::follows_view));
        assert!(Segments::from_residues(&[r("UNL", 1, ' '), r("UNL", 1, ' ')]).is_empty());
        assert!(Segments::from_residues(&[None, None]).is_empty());
    }

    /// Ethanol C0–C1–O2 with its hydrogens (3–8), and a water O9 H10 H11 apart.
    fn ethanol_and_water() -> crate::three_d::Model3d {
        use crate::three_d::{Atom3d, Bond3d, ForceField, Solvation};
        let atoms: Vec<Atom3d> = [
            ("C", [0.0, 0.0, 0.0]),
            ("C", [1.52, 0.0, 0.0]),
            ("O", [2.0, 1.35, 0.0]),
            ("H", [-0.4, 1.0, 0.0]),
            ("H", [-0.4, -0.5, 0.9]),
            ("H", [-0.4, -0.5, -0.9]),
            ("H", [1.9, -0.5, 0.9]),
            ("H", [1.9, -0.5, -0.9]),
            ("H", [2.95, 1.3, 0.0]),
            ("O", [6.0, 0.0, 0.0]),
            ("H", [6.96, 0.0, 0.0]),
            ("H", [5.76, 0.93, 0.0]),
        ]
        .into_iter()
        .map(|(element, pos)| Atom3d {
            element: element.to_owned(),
            pos,
            ..Default::default()
        })
        .collect();
        let bonds: Vec<Bond3d> = [
            (0, 1),
            (1, 2),
            (0, 3),
            (0, 4),
            (0, 5),
            (1, 6),
            (1, 7),
            (2, 8),
            (9, 10),
            (9, 11),
        ]
        .into_iter()
        .map(|(begin, end)| Bond3d {
            begin,
            end,
            order: 1,
            ..Default::default()
        })
        .collect();
        let mol = crate::three_d::structure(&atoms, &bonds).expect("molfile");
        crate::three_d::assemble(
            &mol,
            &mol.coords,
            ForceField::Uff,
            Solvation::default(),
            1.0,
        )
    }

    /// The ethanol as segment 7 `ETH` of chain B, the water in none.
    fn ethanol_segment(atoms: usize) -> Segments {
        let (mut s, id) = Segments::default()
            .with_new(&[0, 1, 2, 3, 4, 5, 6, 7, 8], atoms)
            .unwrap();
        let segment = s.segment_mut(id).unwrap();
        segment.name = "ETH".into();
        segment.number = 7;
        segment.chain = 'B';
        s
    }

    /// Without segments every format is written as before there were any; with them, the
    /// formats without residues still are.
    #[test]
    fn exports_without_segments_are_as_they_were() {
        use crate::three_d::{StructureFormat, export, export_with};
        let model = ethanol_and_water();
        let segments = ethanol_segment(model.atoms.len());
        for format in StructureFormat::MODEL {
            let before = export(&model, format).unwrap();
            assert_eq!(
                export_with(&model, format, &Segments::default()).unwrap(),
                before
            );
            let other_model = Segments::by_molecule(&Graph::new(3, [(0, 1)]));
            assert_eq!(export_with(&model, format, &other_model).unwrap(), before);
            if matches!(
                format,
                StructureFormat::Mol | StructureFormat::Sdf | StructureFormat::Xyz
            ) {
                assert_eq!(export_with(&model, format, &segments).unwrap(), before);
            }
        }
        // The MOL2 rewriting changes nothing but what the segments say.
        let mol2 = export(&model, StructureFormat::Mol2).unwrap();
        let one = Segments::by_molecule(&crate::three_d::edit::graph(&model));
        let rewritten = mol2_with_residues(&mol2, &one, &[]);
        let atom_lines = |text: &str| -> Vec<String> {
            text.lines()
                .skip_while(|l| !l.starts_with("@<TRIPOS>ATOM"))
                .skip(1)
                .take_while(|l| !l.starts_with("@<TRIPOS>"))
                .map(|l| l.split_whitespace().take(6).collect::<Vec<_>>().join(" "))
                .collect()
        };
        assert_eq!(atom_lines(&rewritten), atom_lines(&mol2));
    }

    /// A PDB file writes each segment's atoms in its residue and the others as before, and
    /// reading it back makes the residues segments again.
    #[test]
    fn a_pdb_file_has_the_segments_as_residues() {
        use crate::three_d::read::read;
        use crate::three_d::{StructureFormat, export, export_with};
        let model = ethanol_and_water();
        let segments = ethanol_segment(model.atoms.len());
        let before = export(&model, StructureFormat::Pdb).unwrap();
        let pdb = export_with(&model, StructureFormat::Pdb, &segments).unwrap();
        let atoms = |text: &str| -> Vec<String> {
            text.lines()
                .filter(|l| l.starts_with("HETATM") || l.starts_with("ATOM"))
                .map(str::to_owned)
                .collect()
        };
        let (old, new) = (atoms(&before), atoms(&pdb));
        assert_eq!(new.len(), 12);
        for (i, (old, new)) in old.iter().zip(&new).enumerate() {
            assert_eq!(old.len(), new.len());
            if i < 9 {
                assert_eq!(&new[17..26], "ETH B   7", "{new}");
                assert_eq!(old[..17], new[..17]);
                assert_eq!(old[26..], new[26..]);
            } else {
                assert_eq!(old, new, "the water as before");
            }
        }
        let not_atoms = |t: &str| -> Vec<String> {
            t.lines()
                .filter(|l| !(l.starts_with("HETATM") || l.starts_with("ATOM")))
                .map(str::to_owned)
                .collect()
        };
        assert_eq!(not_atoms(&before), not_atoms(&pdb));

        let opened = read(StructureFormat::Pdb, &pdb).unwrap();
        let back = opened.segments;
        assert_eq!(back.list.len(), 2, "the ethanol and the water's residue");
        let eth = back.list.iter().find(|s| s.name == "ETH").unwrap();
        assert_eq!((eth.number, eth.chain), (7, 'B'));
        assert_eq!(back.atoms_of(eth.id), (0..9).collect::<Vec<_>>());
        assert!(back.list.iter().all(Segment::follows_view));
        // A file of one residue (as written without segments) makes none.
        assert!(
            read(StructureFormat::Pdb, &before)
                .unwrap()
                .segments
                .is_empty()
        );
    }

    /// A MOL2 file has each segment as a substructure (the other atoms in one of their own,
    /// `UNL`), counted and listed, and reading it back makes them segments again.
    #[test]
    fn a_mol2_file_has_the_segments_as_substructures() {
        use crate::three_d::read::read;
        use crate::three_d::{StructureFormat, export, export_with};
        let model = ethanol_and_water();
        let segments = ethanol_segment(model.atoms.len());
        let before = export(&model, StructureFormat::Mol2).unwrap();
        assert!(!before.contains("SUBSTRUCTURE"));
        let mol2 = export_with(&model, StructureFormat::Mol2, &segments).unwrap();
        let lines: Vec<&str> = mol2.lines().collect();
        let counts = lines[2].split_whitespace().collect::<Vec<_>>();
        assert_eq!(counts[..3], ["12", "10", "2"]);
        let section = lines
            .iter()
            .position(|l| *l == "@<TRIPOS>SUBSTRUCTURE")
            .expect("the section");
        let sub = |k: usize| lines[section + k].split_whitespace().collect::<Vec<_>>();
        assert_eq!(sub(1)[..3], ["1", "UNL", "10"]);
        assert_eq!(sub(2)[..3], ["2", "ETH7", "1"]);
        assert_eq!(sub(2)[5..7], ["B", "ETH"]);
        let atom = |i: usize| {
            let start = lines.iter().position(|l| *l == "@<TRIPOS>ATOM").unwrap();
            lines[start + 1 + i]
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(atom(0)[6..8], ["2", "ETH7"]);
        assert_eq!(atom(9)[6..8], ["1", "UNL"]);

        let back = read(StructureFormat::Mol2, &mol2).unwrap().segments;
        assert_eq!(back.list.len(), 2);
        let eth = back.list.iter().find(|s| s.name == "ETH").unwrap();
        assert_eq!((eth.number, eth.chain), (7, 'B'));
        assert_eq!(back.atoms_of(eth.id).len(), 9);
        let unl = back.list.iter().find(|s| s.name == "UNL").unwrap();
        assert_eq!((unl.number, unl.chain), (1, ' '));
        assert!(
            read(StructureFormat::Mol2, &before)
                .unwrap()
                .segments
                .is_empty()
        );
    }

    #[test]
    fn a_label_names_a_segment_by_its_first_letters_and_digits() {
        assert_eq!(name_from_label("OC_{12}H_{25}"), "OC1");
        assert_eq!(name_from_label("Ph"), "Ph");
        assert_eq!(name_from_label("CO_2Me"), "CO2");
        assert_eq!(name_from_label("{@Times New Roman,12:OMe}"), "OMe");
        assert_eq!(name_from_label("()"), "UNL");
    }

    /// A saved segment reads back, and kinds of colour or style a later version added read as
    /// following the view.
    #[test]
    fn segments_read_back_and_unknown_kinds_follow_the_view() {
        let (mut s, id) = Segments::default().with_new(&[1], 2).unwrap();
        let seg = s.segment_mut(id).unwrap();
        seg.color = SegmentColor::Carbon;
        seg.style = SegmentStyle::Spheres;
        seg.scale = 1.5;
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Segments>(&json).unwrap(), s);
        let later = json
            .replace("\"Carbon\"", "\"Rainbow\"")
            .replace("\"Spheres\"", "\"Cartoon\"");
        let back: Segments = serde_json::from_str(&later).unwrap();
        let seg = &back.list[0];
        assert_eq!(seg.color, SegmentColor::FollowView);
        assert_eq!(seg.style, SegmentStyle::FollowView);
        assert_eq!(seg.scale, 1.5);
        // A field left out takes its default; one added later is ignored.
        let sparse: Segments =
            serde_json::from_str(r#"{"of_atom":[1,null],"list":[{"id":1,"glow":true}]}"#).unwrap();
        assert_eq!(sparse.list[0].name, "UNL");
        assert!(sparse.list[0].visible);
    }
}
