//! The extended CDX and CDXML: a standard ChemDraw file that also carries the document as this
//! app holds it, so reopening it here loses nothing.
//!
//! The ChemDraw object tree cannot say everything a [`Molecule`] holds (the ids of its atoms,
//! bonds and objects, a group's hydrogens, label fonts, the stacking of objects, colour alpha,
//! positions off the page, …). So beside it, directly in
//! the document object, goes one persistent object tag, [`TAG`], whose value is JSON:
//!
//! ```json
//! {"v":1,"fingerprint":"<SHA-256, lower-case hex>","outline":{…},"shapes":"<SHA-256>","molecule":{…the Molecule's serde JSON…}}
//! ```
//!
//! ChemDraw keeps the tag when it saves the file again and shows nothing of it. Beside the
//! molecule the tag says what the standard reader ([`read_cdx`] / [`read_cdxml`]) got from the
//! file as written, and on reading the tag's molecule is used only when the standard reader
//! still gets that; anything else — the structures, arrows or texts edited in ChemDraw, an
//! unknown `v`, broken JSON, a molecule whose references do not hold — falls back to the
//! standard read, losing what a plain file loses. A file edited in ChemDraw only in objects the
//! editor does not show keeps the tag's molecule, as it should: those objects are kept apart
//! ([`super::Loaded::original`]).
//!
//! The page's shapes (rectangles, symbols, other arrows, …) are checked by themselves (`shapes`,
//! [`shapes_print`]): one changed in ChemDraw is taken from the file, the rest from the tag.
//!
//! What the standard reader got is said twice:
//!
//! - `outline` ([`Outline`]), from 1.0 on: the drawing in outline (its atoms, bonds, arrows,
//!   texts, tables, brackets, …, their positions to a thousandth of a unit), as this module
//!   defines it. It is checked first.
//! - `fingerprint` ([`fingerprint`]), as 0.14 to 0.16 wrote it: the SHA-256 of the serde JSON of
//!   the whole molecule the reader got, its numbers rounded to a thousandth. It is checked only
//!   when there is no `outline` (a file of 0.14 to 0.16), and still written so that those
//!   versions use the extended data of a file written now.
//!
//! The fingerprint alone could not last through 1.x: it is of chembuider-rs's serialisation of
//! everything its reader makes of the file, so a later chembuider-rs that adds a field to a
//! molecule, or reads a property it used to pass over, gives every file written before it
//! another fingerprint, and the file would open as changed outside the app. The outline is of a
//! few things any reader must still make of the file the same way, and what they are is written
//! here, not in chembuider-rs.
//!
//! Falling back is not silent: what became of the tag is in [`super::Loaded::extended`]
//! ([`Extended`]), and the status bar says when a file had one that was not used.
//!
//! Neither check is of the file's bytes because ChemDraw's object tree does not come back
//! byte for byte through CDXML (the order of style properties, text written twice, ids given to
//! objects written without one); what the reader makes of it does.

use std::collections::{BTreeMap, HashMap};

use chembuider_rs::molecule::cdx::{
    cdxml_of_document, document_tag, read_cdx, read_cdxml, remove_document_tag, set_document_tag,
};
use chembuider_rs::molecule::cdx_codec::{self, CdxObject};
use chembuider_rs::molecule::{CurlyEnd, PageObject};
use chembuider_rs::{BondOrder, BondStereo, Molecule, RichText};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::Format;

/// The name of the document's object tag that holds the molecule.
pub(super) const TAG: &str = "ODC/Molecule";

/// The version of the tag's JSON this app writes and reads (its `v`).
const VERSION: u64 = 1;

/// No more atoms or bonds than the standard reader takes (chembuider-rs's `MAX_READ_ATOMS` and
/// `MAX_READ_BONDS`).
const MAX_ATOMS: usize = 100_000;
const MAX_BONDS: usize = 100_000;

/// The bytes of `doc` in `format` (CDX or CDXML), with the tag holding `mol`. A tag `doc` already has (from the
/// file it was merged into) is replaced. When `mol` cannot be written as the tag (it does not
/// serialize, or the standard reader cannot read the file), the file goes without one: a
/// standard file, read as one.
pub(super) fn write_tagged(format: Format, doc: &mut CdxObject, mol: &Molecule) -> Vec<u8> {
    remove_document_tag(doc, TAG);
    let mut bytes = write(format, doc);
    let Ok(molecule) = serde_json::to_string(mol) else {
        return bytes;
    };
    // The outline and fingerprint are of what the reader gets from the bytes being returned, so
    // they are checked against the tagged bytes rather than assumed: the tag sits outside the
    // pages, which is all the reader looks at, so the first check holds. Should it not, the tag
    // is written again with what the reader got.
    let mut tagged = None;
    for _ in 0..3 {
        let Some(read) = standard_read(format, &bytes) else {
            break;
        };
        let (Some(fingerprint), Ok(outline), Some(shapes), Some(inside)) = (
            fingerprint(&read),
            serde_json::to_string(&Outline::of(&read)),
            shapes_print(&read),
            inside_prints(&read),
        ) else {
            break;
        };
        // Said only of a drawing that has any.
        let inside = match serde_json::to_string(&inside) {
            Ok(json) if !inside.is_empty() => format!(r#""inside":{json},"#),
            _ => String::new(),
        };
        let check = (fingerprint, outline, shapes, inside);
        if tagged.as_ref() == Some(&check) {
            return bytes;
        }
        let (fingerprint, outline, shapes, inside) = &check;
        let value = format!(
            r#"{{"v":{VERSION},"fingerprint":"{fingerprint}","outline":{outline},"shapes":"{shapes}",{inside}"molecule":{molecule}}}"#
        );
        set_document_tag(doc, TAG, &value);
        bytes = write(format, doc);
        tagged = Some(check);
    }
    remove_document_tag(doc, TAG);
    write(format, doc)
}

/// What became of the extended data, the [`TAG`], of a CDX or CDXML file that was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Extended {
    /// The file has no tag: ChemDraw's own, another program's, or one written before the tag
    /// existed. It was read as a standard file, as it always was.
    #[default]
    Absent,
    /// The tag's molecule is the document: the drawing is exactly what was saved here.
    Used,
    /// The file was changed after it was written here (edited in ChemDraw, say): the tag is
    /// out of date, so the file was read as a standard file and what only the tag held (the
    /// ids, a group's hydrogens, fonts, alpha, …) is lost.
    Changed,
    /// The tag cannot be used, and why (of another version, which a later app may write, not
    /// JSON, a molecule whose references do not hold): read as a standard file, as for
    /// [`Extended::Changed`].
    Unreadable(&'static str),
}

impl Extended {
    /// What to add to the status bar's "Opened …" when the file had extended data that was not
    /// used; empty otherwise.
    pub fn note(self) -> &'static str {
        match self {
            Extended::Absent | Extended::Used => "",
            Extended::Changed => t!("io.summary.extended_changed"),
            Extended::Unreadable(_) => t!("io.summary.extended_unreadable"),
        }
    }
}

/// The molecule the tag of `doc` holds, when it is still the document: `standard` (the standard
/// reader's molecule of the same file) is what the reader got when the tag was written. `None`
/// when there is no tag, or it is stale, of another version or not readable; the second value
/// says which. Beside the molecule, whether its page shapes are still those of the file
/// ([`shapes_print`]).
pub(super) fn tagged_molecule(
    doc: &CdxObject,
    standard: &Molecule,
) -> (Option<(Molecule, bool)>, Extended) {
    let Some(value) = document_tag(doc, TAG) else {
        return (None, Extended::Absent);
    };
    match parse(&value, standard) {
        Ok(mol) => (Some(mol), Extended::Used),
        Err(why) => {
            #[cfg(debug_assertions)]
            eprintln!("debug: the {TAG} tag is not used ({why:?}); read as a standard file");
            (None, why)
        }
    }
}

/// The tag's molecule, or why it is not to be used ([`Extended::Changed`] or
/// [`Extended::Unreadable`]).
fn parse(value: &str, standard: &Molecule) -> Result<(Molecule, bool), Extended> {
    let mut json: serde_json::Value =
        serde_json::from_str(value).map_err(|_| Extended::Unreadable("not JSON"))?;
    if json.get("v").and_then(serde_json::Value::as_u64) != Some(VERSION) {
        return Err(Extended::Unreadable("another version"));
    }
    // The outline when there is one (written from 1.0 on); the fingerprint of 0.14 to 0.16
    // otherwise. An outline that does not read as one is passed over for the fingerprint, as
    // when there is none: it is no use, but the fingerprint beside it may be.
    let outline = json
        .get("outline")
        .and_then(|o| Outline::deserialize(o).ok());
    let unchanged = match outline {
        Some(written) => written.matches(&Outline::of(standard)),
        None => {
            let Some(written) = json.get("fingerprint").and_then(serde_json::Value::as_str) else {
                return Err(Extended::Unreadable("no fingerprint"));
            };
            Some(written) == fingerprint(standard).as_deref()
        }
    };
    if !unchanged {
        return Err(Extended::Changed);
    }
    let shapes = json.get("shapes").and_then(serde_json::Value::as_str);
    let shapes_hold = shapes.is_some_and(|s| Some(s) == shapes_print(standard).as_deref());
    let mut mol: Molecule = serde_json::from_value(json["molecule"].take())
        .map_err(|_| Extended::Unreadable("not a molecule"))?;
    if !consistent(&mol) {
        return Err(Extended::Unreadable(
            "the molecule's references do not hold",
        ));
    }
    // What was changed inside a label alone, which the outline does not say.
    let now = inside_prints(standard).unwrap_or_default();
    for (key, print) in &now {
        let written = json["inside"].get(key).and_then(serde_json::Value::as_str);
        let there = standard.compounds().iter().find(|c| c.key == *key);
        if written != Some(print)
            && let Some(structure) = there.and_then(|c| c.snapshot.clone())
        {
            mol.set_last_structure(key, structure);
        }
    }
    Ok((mol, shapes_hold))
}

/// `doc` written in `format`, one of [`Format::CHEMDRAW`].
fn write(format: Format, doc: &CdxObject) -> Vec<u8> {
    match format {
        Format::Cdx => cdx_codec::write(doc),
        Format::Cdxml => cdxml_of_document(doc).into_bytes(),
        Format::Package => unreachable!("a package is written by package::encode"),
    }
}

/// The molecule the standard reader gets from `bytes` in `format`.
fn standard_read(format: Format, bytes: &[u8]) -> Option<Molecule> {
    match format {
        Format::Cdx => read_cdx(bytes),
        Format::Cdxml => read_cdxml(std::str::from_utf8(bytes).ok()?),
        Format::Package => None,
    }
    .map(|import| import.molecule)
}

/// How many steps a unit of the molecule's numbers is rounded to in the fingerprint and the
/// outline: 1/1000. Both are in files already written, so it cannot change.
///
/// The standard reader computes some of what it returns (a group's hydrogen, the control points
/// of a curly arrow) with `sin`, `cos` and `atan2`, whose last bits differ between the maths
/// libraries of operating systems. So a file written on one could fail its fingerprint on
/// another, and quietly be read as a standard file, were the numbers hashed as they are.
/// A thousandth of the editor's unit (whose 1.5-unit bond is 14.4 pt) is 0.0096 pt, about
/// 3 µm on paper: well below any edit that changes the drawing, yet over a hundred times the
/// spacing of `f32` (the type of the positions) a hundred units (960 pt, more than a page) from
/// the origin, and far over that of the `f64` the noise starts in. (A number that falls within
/// that noise of a half step could still round apart; with noise this small, rarely.)
const STEPS_PER_UNIT: f64 = 1000.0;

/// The SHA-256, in lower-case hex, of `mol`'s serde JSON written canonically: every
/// non-integer number rounded to [`STEPS_PER_UNIT`] (and written as the integer count of
/// steps), the keys of every object in sorted order. The same molecule gives the same
/// JSON (its collections are lists), and a molecule read on another system, whose numbers
/// differ in the last bits, the same rounded numbers.
///
/// The check of 0.14 to 0.16, read only from a tag with no [`Outline`] and written beside it
/// for them. It is of whatever chembuider-rs's serde makes of the molecule, so it holds only
/// while chembuider-rs reads and serialises a file as it did when the file was written: it is
/// not to be relied on in 1.x, nor changed (the files of 0.14 to 0.16 have it as it is).
///
/// The page's shapes are left out: the readers of those versions made nothing of them.
fn fingerprint(mol: &Molecule) -> Option<String> {
    let mut json = serde_json::to_value(mol).ok()?;
    json.as_object_mut()?.remove("shapes");
    Some(hash(&json))
}

/// The same for the shapes on the page (rectangles, symbols, other arrows, …): the tag's
/// `shapes`, from 0.21 on. The rest of the tag holds whatever became of them, as it did when they
/// could not be edited; where this does not hold, or is not there, the shapes are read from the
/// file, which has all there is of them but their ids.
fn shapes_print(mol: &Molecule) -> Option<String> {
    let shapes: Vec<_> = mol
        .page_shapes()
        .map(|s| {
            let mut json = serde_json::to_value(s).ok()?;
            json.as_object_mut()?.remove("id");
            Some(json)
        })
        .collect::<Option<_>>()?;
    Some(hash(&serde_json::Value::Array(shapes)))
}

/// What the labels hold whose structures are not on the page (`chembuider_rs::molecule::compound`),
/// by the key of each: the hash of the structure in [`Outline`]. It is the tag's `inside`, there only
/// when there is such a label. The outline of the drawing has the label's text alone, so that this
/// is how an edit inside one is told: its structure is then taken from the file. Of a label whose
/// structure is on the page that is what counts, whatever it has inside.
fn inside_prints(mol: &Molecule) -> Option<BTreeMap<String, String>> {
    let unlinked = mol.compounds().iter().filter(|c| c.source.is_empty());
    unlinked
        .filter_map(|c| Some((c, c.snapshot.as_ref()?)))
        .map(|(c, structure)| {
            let json = serde_json::to_value(Outline::of(structure)).ok()?;
            Some((c.key.clone(), hash(&json)))
        })
        .collect()
}

/// The SHA-256 of `json` written canonically ([`write_canonical`]), in lower-case hex.
fn hash(json: &serde_json::Value) -> String {
    let mut canonical = Vec::new();
    write_canonical(json, &mut canonical);
    Sha256::digest(&canonical)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `value` as JSON into `out`, as [`fingerprint`] hashes it. The keys are sorted here rather
/// than left to `serde_json::Map`, whose order depends on a cargo feature any crate in the build
/// may turn on.
fn write_canonical(value: &serde_json::Value, out: &mut Vec<u8>) {
    use serde_json::Value;
    match value {
        Value::Number(n) if n.is_f64() => {
            let steps = n
                .as_f64()
                .map_or(0, |x| (x * STEPS_PER_UNIT).round() as i64);
            out.extend_from_slice(steps.to_string().as_bytes());
        }
        Value::Array(items) => {
            out.push(b'[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_canonical(item, out);
            }
            out.push(b']');
        }
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
            out.push(b'{');
            for (i, (key, item)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_canonical(&Value::String(key.clone()), out);
                out.push(b':');
                write_canonical(item, out);
            }
            out.push(b'}');
        }
        // Null, booleans, integers and strings: as serde_json writes them, which is exact.
        other => out.extend_from_slice(other.to_string().as_bytes()),
    }
}

/// A position in the outline: x and y in steps of [`STEPS_PER_UNIT`], rounded.
type Steps = [i64; 2];

/// The drawing the standard reader got from a file, in outline: what the tag's `outline` says,
/// to tell whether the file was changed outside the app since it was written.
///
/// **This definition is frozen for all of 1.x.** Files written by 1.0 carry it, and every
/// later 1.x must make the same outline of them, or it opens them as changed outside the app
/// and loses what only the tag holds (ids, fonts, alpha, …), which 1.0 promises it does not.
/// So what goes in, in what order and written how, must not change; and when chembuider-rs
/// changes what its reader returns, [`Outline::of`] is to be changed to make the same outline of
/// the same file again (a new kind of page object is left out, a field renamed is taken from
/// its new name), never the other way round. The JSON is written from the structs here, not from
/// chembuider-rs's types, so that it is defined in this repository alone.
///
/// What it holds is what a reader of any later version must still make of the file the same
/// way and what an edit in ChemDraw changes: the atoms (their label's characters, position and
/// charge) and the bonds (the atoms they join, order and stereo) in the order the file lists
/// them, how many ring fills, and the arrows, texts (their characters), reaction tables,
/// brackets and curly arrows on the page. What a later reader may well read better is left out:
/// how anything looks (colours, widths, fonts, a label's markup, the side of a double bond, the
/// kind of an arrow), and what the reader works out rather than reads (which atoms a curly
/// arrow's ends or a ring fill stand on, the ids it gives). A file changed in ChemDraw only in
/// those keeps the tag's molecule, and with it what it had when saved here.
///
/// Positions are compared to within a step, not for equality ([`Outline::matches`]): the
/// reader works some of them out with `sin` and `cos` (a group's hydrogens), whose last bits
/// differ between systems, and a number that close to the middle of a step may round either
/// way. The fingerprint, which hashes them, could only hope that it does not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Outline {
    atoms: Vec<OutlineAtom>,
    bonds: Vec<OutlineBond>,
    ring_fills: usize,
    objects: Vec<OutlineObject>,
}

/// An atom: the characters of its label (`"C"`, `"OMe"` of `"{@Times New Roman,12:OMe}"`), its position
/// and its charge. Written as a JSON array.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct OutlineAtom(String, Steps, i32);

/// A bond: the indices in [`Outline::atoms`] of its two atoms (`null` for one the molecule does
/// not have), its order (`"1"` to `"4"`) and its stereo ([`stereo_name`]). Written as a JSON
/// array.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct OutlineBond(Option<usize>, Option<usize>, String, String);

/// An object on the page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum OutlineObject {
    /// Its tail and head.
    Arrow(Steps, Steps),
    /// Its anchor and characters, lines apart by `\n`.
    Text(Steps, String),
    /// Its top-left corner.
    Table(Steps),
    /// The indices in [`Outline::atoms`] of the atoms it encloses, in order.
    Bracket(Vec<usize>),
    /// That it is there: where it ends is worked out by the reader.
    Curly,
}

impl Outline {
    /// The outline of `mol`, the standard reader's molecule of a file.
    fn of(mol: &Molecule) -> Outline {
        let at = |p: [f32; 2]| p.map(|x| (f64::from(x) * STEPS_PER_UNIT).round() as i64);
        let index: HashMap<u32, usize> = mol
            .atoms
            .iter()
            .enumerate()
            .map(|(i, a)| (a.id, i))
            .collect();
        let atoms = mol
            .atoms
            .iter()
            .map(|a| OutlineAtom(characters(&a.element), at(a.pos), i32::from(a.charge)))
            .collect();
        let bonds = mol
            .bonds
            .iter()
            .map(|b| {
                OutlineBond(
                    index.get(&b.begin).copied(),
                    index.get(&b.end).copied(),
                    order_name(&b.order).to_owned(),
                    stereo_name(&b.stereo).to_owned(),
                )
            })
            .collect();
        let objects = mol
            .objects
            .iter()
            .filter_map(|o| {
                Some(match o {
                    PageObject::Arrow(a) => OutlineObject::Arrow(at(a.tail), at(a.head)),
                    PageObject::Text(t) => {
                        let lines: Vec<String> = t.lines().iter().map(rich_characters).collect();
                        OutlineObject::Text(at(t.pos), lines.join("\n"))
                    }
                    PageObject::Table(t) => OutlineObject::Table(at(t.pos)),
                    PageObject::Bracket(b) => OutlineObject::Bracket(
                        b.atoms
                            .iter()
                            .filter_map(|a| index.get(a).copied())
                            .collect(),
                    ),
                    PageObject::Curly(_) => OutlineObject::Curly,
                    // Not made anything of when this was defined ([`shapes_print`] is of them).
                    PageObject::Shape(_) => return None,
                })
            })
            .collect();
        Outline {
            atoms,
            bonds,
            ring_fills: mol.ring_fills.len(),
            objects,
        }
    }

    /// Whether `self`, the outline written in a file, is still `now`, the outline of what the
    /// reader gets from it: the same in everything, but for positions, which may be a step apart
    /// (see [`Outline`]).
    fn matches(&self, now: &Outline) -> bool {
        let near = |a: &Steps, b: &Steps| a.iter().zip(b).all(|(x, y)| x.abs_diff(*y) <= 1);
        let atoms = self.atoms.len() == now.atoms.len()
            && self
                .atoms
                .iter()
                .zip(&now.atoms)
                .all(|(a, b)| a.0 == b.0 && near(&a.1, &b.1) && a.2 == b.2);
        let objects = self.objects.len() == now.objects.len()
            && self
                .objects
                .iter()
                .zip(&now.objects)
                .all(|pair| match pair {
                    (OutlineObject::Arrow(t, h), OutlineObject::Arrow(t2, h2)) => {
                        near(t, t2) && near(h, h2)
                    }
                    (OutlineObject::Text(p, s), OutlineObject::Text(p2, s2)) => {
                        near(p, p2) && s == s2
                    }
                    (OutlineObject::Table(p), OutlineObject::Table(p2)) => near(p, p2),
                    (a, b) => a == b,
                });
        atoms && self.bonds == now.bonds && self.ring_fills == now.ring_fills && objects
    }
}

/// The characters of `markup` (an atom's label), as drawn: `"CO2Et"` of `"CO_2Et"`.
fn characters(markup: &str) -> String {
    rich_characters(&RichText::parse(markup))
}

fn rich_characters(text: &RichText) -> String {
    text.spans.iter().map(|s| s.text.as_str()).collect()
}

/// A bond order's name in the [`Outline`]. A new order in chembuider-rs needs a new name here,
/// which the orders already named keep.
fn order_name(order: &BondOrder) -> &'static str {
    match order {
        BondOrder::Single => "1",
        BondOrder::Double => "2",
        BondOrder::Triple => "3",
        BondOrder::Quadruple => "4",
    }
}

/// A bond stereo's name in the [`Outline`], as [`order_name`] names orders.
fn stereo_name(stereo: &BondStereo) -> &'static str {
    match stereo {
        BondStereo::None => "none",
        BondStereo::WedgeUp => "wedge",
        BondStereo::WedgeDown => "hashed wedge",
        BondStereo::Bold => "bold",
        BondStereo::Dashed => "dashed",
        BondStereo::Wavy => "wavy",
        BondStereo::Hashed => "hashed",
        BondStereo::HollowWedge => "hollow wedge",
        BondStereo::Dative => "dative",
    }
}

/// Whether `mol`'s references hold, as the editor keeps them: its ids name one thing each, its
/// bonds join two of its atoms, and its ring fills, brackets and curly arrows name atoms and
/// bonds it has. The tag is data from a file, which anyone can write, and the editor looks
/// these up expecting to find them. No larger than the standard reader allows, either.
fn consistent(mol: &Molecule) -> bool {
    use std::collections::HashSet;
    if mol.atoms.len() > MAX_ATOMS || mol.bonds.len() > MAX_BONDS {
        return false;
    }
    let atoms: HashSet<u32> = mol.atoms.iter().map(|a| a.id).collect();
    let bonds: HashSet<u32> = mol.bonds.iter().map(|b| b.id).collect();
    let mut ids = HashSet::new();
    let unique = mol
        .atoms
        .iter()
        .map(|a| a.id)
        .chain(mol.bonds.iter().map(|b| b.id))
        .chain(mol.objects.iter().map(PageObject::id))
        .chain(mol.layouts.iter().map(|f| f.id))
        .chain(mol.compounds().iter().map(|c| c.id))
        .all(|id| ids.insert(id));
    let bonds_hold = mol
        .bonds
        .iter()
        .all(|b| b.begin != b.end && atoms.contains(&b.begin) && atoms.contains(&b.end));
    let fills_hold = mol
        .ring_fills
        .iter()
        .all(|f| f.atoms.iter().all(|a| atoms.contains(a)));
    let end_holds = |end: &CurlyEnd| match *end {
        CurlyEnd::Atom(a) => atoms.contains(&a),
        CurlyEnd::Bond { bond, onto } => bonds.contains(&bond) && atoms.contains(&onto),
        CurlyEnd::Between(a, b) => atoms.contains(&a) && atoms.contains(&b),
        CurlyEnd::Point(_) => true,
    };
    let objects_hold = mol.objects.iter().all(|o| match o {
        PageObject::Bracket(b) => b.atoms.iter().all(|a| atoms.contains(a)),
        PageObject::Curly(c) => end_holds(&c.from) && end_holds(&c.to),
        _ => true,
    });
    let objects: HashSet<u32> = mol.objects.iter().map(PageObject::id).collect();
    let layouts_hold = mol.layouts.iter().flat_map(|f| &f.cells).all(|c| {
        c.atoms.iter().all(|a| atoms.contains(a)) && c.objects.iter().all(|o| objects.contains(o))
    });
    let insides = mol.compounds().iter().filter_map(|c| c.snapshot.as_ref());
    let insides_hold = insides.into_iter().all(|m| consistent(m));
    unique && bonds_hold && fills_hold && objects_hold && layouts_hold && insides_hold
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use chembuider_rs::DoublePosition;
    use chembuider_rs::molecule::cdx::{
        cdx_bytes_to_molecule, cdxml_document, merge_into_cdx, molecule_to_cdx_bytes,
        molecule_to_cdx_document, molecule_to_cdxml,
    };
    use chembuider_rs::molecule::reaction_table::{TableState, new_table};
    use chembuider_rs::molecule::{
        ArrowKind, Bracket, BracketUsage, PageText, ReactionTable, TableEntry, TextAlign,
    };

    use super::super::{Format, decode, encode};
    use super::*;

    const OBJ_PAGE: u16 = 0x8001;
    const OBJ_FRAGMENT: u16 = 0x8003;
    const OBJ_NODE: u16 = 0x8004;
    const OBJ_TEXT: u16 = 0x8006;
    const PROP_2D_POSITION: u16 = 0x0200;

    /// Add to `mol` what a ChemDraw file cannot say: ids with a gap, a group's hydrogen on a
    /// bonded atom, a label and a text in a font of their own, colours with alpha, a reaction
    /// table that belongs to the arrow farther from it, objects stacked out of the order a
    /// file writes them, a name, and positions off the page.
    fn decorate(mol: &mut Molecule) {
        mol.name = "Lossless test, 日本語".to_owned();
        let c1 = mol.add_atom("C".to_owned(), [-12.0, -7.5], 0);
        let gone = mol.add_atom("N".to_owned(), [-11.0, -7.0], 0);
        let c2 = mol.add_atom("C".to_owned(), [-10.7, -6.75], 0);
        let o = mol.add_atom("O".to_owned(), [-9.4, -7.5], 0);
        let h = mol.add_atom("H".to_owned(), [-8.4, -7.5], 0);
        let ome = mol.add_atom("{@Times New Roman,12:OMe}".to_owned(), [-10.7, -5.25], 0);
        mol.remove_atom(gone);
        mol.add_bond(c1, c2, BondOrder::Single);
        mol.add_bond(c2, o, BondOrder::Single);
        mol.add_bond(o, h, BondOrder::Single);
        mol.add_bond(c2, ome, BondOrder::Single);
        mol.atom_by_id_mut(h).unwrap().group_h = true;
        mol.atom_by_id_mut(o).unwrap().color = Some([200, 0, 0, 96]);
        // Stacked text first, then the arrows, the table last but tied to the far arrow.
        mol.push_object(PageObject::Text(PageText {
            id: 0,
            pos: [-6.0, -9.0],
            text: "{@Georgia,14:cat.} H_2O\nr.t.".to_owned(),
            align: TextAlign::Center,
            source: None,
            color: Some([0, 0, 255, 40]),
        }));
        let _near = mol.add_arrow([-7.0, -7.0], [-3.0, -7.0], ArrowKind::Reaction);
        let far = mol.add_arrow([30.0, 20.0], [34.0, 20.0], ArrowKind::Reaction);
        mol.push_object(PageObject::Table(ReactionTable {
            id: 0,
            pos: [-7.0, -4.0],
            arrow: Some(far),
            reactants: vec![TableEntry {
                atom: Some(c1),
                limiting: true,
                equivalents: Some(1.25),
                ..TableEntry::default()
            }],
            products: Vec::new(),
            written: None,
            source: None,
        }));
    }

    fn lossless_drawing() -> Molecule {
        let mut mol = Molecule::default();
        decorate(&mut mol);
        mol
    }

    /// Layout frames come back from every format of ours, and a tag whose frames name what is
    /// not there is not used. ChemDraw's part of the file is as without them.
    #[test]
    fn layout_frames_come_back() {
        let (editor, _) =
            crate::ui::layout_panel::tests::framed(4, chembuider_rs::molecule::LayoutKind::Grid);
        let mol = editor.molecule;
        assert_eq!(mol.layouts[0].cells.len(), 4);
        // As it is, and with a blank slot.
        let mut blank = mol.clone();
        blank.layouts[0].cells[1] = Default::default();
        for (mol, format) in [&mol, &blank]
            .into_iter()
            .flat_map(|m| [Format::Cdx, Format::Cdxml, Format::Package].map(|f| (m, f)))
        {
            let bytes = encode(format, mol, None).unwrap();
            assert_eq!(decode(format, &bytes).unwrap().molecule, *mol, "{format:?}");
        }
        let mut without = mol.clone();
        without.layouts.clear();
        assert_eq!(molecule_to_cdxml(&mol), molecule_to_cdxml(&without));

        assert!(consistent(&mol));
        let mut wrong = mol.clone();
        wrong.layouts[0].cells[0].atoms.push(9999);
        assert!(!consistent(&wrong));
        let mut wrong = mol;
        wrong.layouts[0].id = wrong.atoms[0].id;
        assert!(!consistent(&wrong));
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data")
            .join(name)
    }

    /// The CDX and CDXML files in `tests/data`.
    fn fixtures() -> Vec<(PathBuf, Format)> {
        let mut out: Vec<_> = std::fs::read_dir(fixture(""))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter_map(|p| Format::from_path(&p).map(|f| (p, f)))
            .filter(|(_, f)| Format::CHEMDRAW.contains(f))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        assert!(out.len() >= 4, "{out:?}");
        out
    }

    /// The file as the standard reader reads it: what [`decode`] gave before the tag existed.
    fn standard(format: Format, bytes: &[u8]) -> (Molecule, usize) {
        let import = match format {
            Format::Cdx => read_cdx(bytes),
            Format::Cdxml => read_cdxml(std::str::from_utf8(bytes).unwrap()),
            Format::Package => unreachable!("not a ChemDraw file"),
        }
        .unwrap();
        (import.molecule, import.other_objects)
    }

    fn tree(format: Format, bytes: &[u8]) -> CdxObject {
        match format {
            Format::Cdx => cdx_codec::parse(bytes),
            Format::Cdxml => cdxml_document(std::str::from_utf8(bytes).unwrap()),
            Format::Package => unreachable!("not a ChemDraw file"),
        }
        .unwrap()
    }

    fn tags_in(bytes: &[u8]) -> usize {
        bytes
            .windows(TAG.len())
            .filter(|w| *w == TAG.as_bytes())
            .count()
    }

    #[test]
    fn a_new_drawing_comes_back_exactly() {
        let mol = lossless_drawing();
        for format in Format::CHEMDRAW {
            let bytes = encode(format, &mol, None).unwrap();
            assert_eq!(tags_in(&bytes), 1, "{format:?}");
            let (plain, _) = standard(format, &bytes);
            // What the standard read alone loses, of what [`decorate`] adds.
            assert_ne!(plain.name, mol.name, "{format:?}");
            assert!(!plain.atoms.iter().any(|a| a.group_h), "{format:?}");
            assert!(plain.atoms.iter().all(|a| !a.element.contains("Times")));
            // But a table keeps its own arrow, though another is nearer.
            let arrows = plain.objects.iter().filter_map(PageObject::as_arrow);
            let far = arrows
                .max_by(|a, b| a.tail[0].total_cmp(&b.tail[0]))
                .unwrap()
                .id;
            let tables = plain.objects.iter().filter_map(PageObject::as_table);
            let named: Vec<_> = tables.map(|t| t.arrow).collect();
            assert_eq!(named, [Some(far)], "{format:?}");
            assert_ne!(plain, mol, "{format:?}");
            let back = decode(format, &bytes).unwrap();
            assert_eq!(back.molecule, mol, "{format:?}");
            assert_eq!(back.extended, Extended::Used, "{format:?}");
            assert_eq!(back.note(), "", "{format:?}: nothing to say");
            assert_eq!(
                back.other_objects, 0,
                "{format:?}: the tag is no hidden object"
            );
        }
    }

    #[test]
    fn a_drawing_merged_into_a_chemdraw_file_comes_back_exactly() {
        for (path, format) in fixtures() {
            let loaded = super::super::load(&path).unwrap();
            let mut mol = loaded.molecule.clone();
            decorate(&mut mol);
            for out in Format::CHEMDRAW {
                let bytes = encode(out, &mol, Some(&loaded.original)).unwrap();
                let back = decode(out, &bytes).unwrap();
                assert_eq!(back.molecule, mol, "{path:?} ({format:?}) as {out:?}");
                assert_eq!(
                    back.other_objects, loaded.other_objects,
                    "{path:?} ({format:?}) as {out:?}"
                );
            }
        }
    }

    /// The tag is added beside the file, which is otherwise what was written before it existed.
    #[test]
    fn the_standard_part_is_unchanged() {
        let mol = lossless_drawing();
        let without_tag = |format, bytes: &[u8]| {
            let mut doc = tree(format, bytes);
            assert!(remove_document_tag(&mut doc, TAG).is_some());
            cdx_codec::write(&doc)
        };
        let new = encode(Format::Cdx, &mol, None).unwrap();
        assert_eq!(
            without_tag(Format::Cdx, &new),
            molecule_to_cdx_document(&mol)
        );
        let new = encode(Format::Cdxml, &mol, None).unwrap();
        assert_eq!(
            without_tag(Format::Cdxml, &new),
            cdx_codec::write(&tree(Format::Cdxml, molecule_to_cdxml(&mol).as_bytes()))
        );
        let original = std::fs::read(fixture("Reaction.cdx")).unwrap();
        let merged = encode(Format::Cdx, &mol, Some(&original)).unwrap();
        assert_eq!(
            without_tag(Format::Cdx, &merged),
            merge_into_cdx(&original, &mol)
        );
    }

    /// Open a file saved here, edit, save again: one tag, holding the edited drawing.
    #[test]
    fn saving_a_tagged_file_again_keeps_one_tag() {
        for format in Format::CHEMDRAW {
            let first = encode(format, &lossless_drawing(), None).unwrap();
            let opened = decode(format, &first).unwrap();
            let mut edited = opened.molecule.clone();
            let id = edited.atoms[0].id;
            edited.atom_by_id_mut(id).unwrap().pos = [-20.0, -20.0];
            edited.add_text([1.0, 1.0], "second save");
            for out in Format::CHEMDRAW {
                let second = encode(out, &edited, Some(&opened.original)).unwrap();
                assert_eq!(tags_in(&second), 1, "{format:?} → {out:?}");
                let back = decode(out, &second).unwrap();
                assert_eq!(back.molecule, edited, "{format:?} → {out:?}");
                assert_eq!(back.other_objects, 0, "{format:?} → {out:?}");
                // And once more, from what was just opened.
                let third = encode(out, &back.molecule, Some(&back.original)).unwrap();
                assert_eq!(tags_in(&third), 1, "{format:?} → {out:?}");
                assert_eq!(decode(out, &third).unwrap().molecule, edited);
            }
        }
    }

    /// The first atom of the first structure on the first page.
    fn first_node(doc: &mut CdxObject) -> &mut CdxObject {
        let page = doc.children.iter_mut().find(|c| c.tag == OBJ_PAGE).unwrap();
        let fragment = page
            .children
            .iter_mut()
            .find(|c| c.tag == OBJ_FRAGMENT)
            .unwrap();
        fragment
            .children
            .iter_mut()
            .find(|c| c.tag == OBJ_NODE)
            .unwrap()
    }

    /// Move the first atom 20 pt to the right, as ChemDraw would.
    fn move_first_node(doc: &mut CdxObject) {
        let node = first_node(doc);
        let mut pos = node.prop(PROP_2D_POSITION).unwrap().to_vec();
        let x = i32::from_le_bytes(pos[4..8].try_into().unwrap()) + 20 * 65536;
        pos[4..8].copy_from_slice(&x.to_le_bytes());
        node.set(PROP_2D_POSITION, pos);
    }

    /// The file written in `format` after `change` to its tree, the tag left as it was.
    fn changed(format: Format, bytes: &[u8], change: impl FnOnce(&mut CdxObject)) -> Vec<u8> {
        let mut doc = tree(format, bytes);
        change(&mut doc);
        assert!(document_tag(&doc, TAG).is_some());
        write(format, &doc)
    }

    /// Edited elsewhere (ChemDraw moved an atom, deleted a text), the file is read as a standard
    /// file: the tag's drawing is out of date, and the status bar is to say so.
    #[test]
    fn a_file_changed_elsewhere_is_read_as_a_standard_file() {
        let mol = lossless_drawing();
        for format in Format::CHEMDRAW {
            let bytes = encode(format, &mol, None).unwrap();
            let moved = changed(format, &bytes, move_first_node);
            let without_text = changed(format, &bytes, |doc| {
                let page = doc.children.iter_mut().find(|c| c.tag == OBJ_PAGE).unwrap();
                let at = page
                    .children
                    .iter()
                    .position(|c| c.tag == OBJ_TEXT)
                    .unwrap();
                page.children.remove(at);
            });
            for edited in [moved, without_text] {
                let back = decode(format, &edited).unwrap();
                let (plain, others) = standard(format, &edited);
                assert_ne!(back.molecule, mol, "{format:?}");
                assert_eq!(back.molecule, plain, "{format:?}");
                assert_eq!(back.other_objects, others, "{format:?}");
                assert_eq!(back.extended, Extended::Changed, "{format:?}");
                assert_eq!(back.note(), t!("io.summary.extended_changed"));
                assert!(back.note().contains("changed outside"), "{}", back.note());
            }
        }
    }

    /// A tag of another version, one that is not JSON, one with neither check, and one whose
    /// molecule does not hold together (even with the right outline) are all passed over, saying
    /// so: one whose outline is not the file's as a file changed elsewhere, the others as data
    /// that cannot be read.
    #[test]
    fn a_tag_that_cannot_be_used_is_passed_over() {
        let mol = lossless_drawing();
        for format in Format::CHEMDRAW {
            let bytes = encode(format, &mol, None).unwrap();
            let value = document_tag(&tree(format, &bytes), TAG).unwrap();
            assert!(
                value.starts_with(r#"{"v":1,"fingerprint":""#),
                "{value:.40}"
            );
            let mut broken: serde_json::Value = serde_json::from_str(&value).unwrap();
            broken["molecule"]["bonds"][0]["end"] = 9999.into();
            let mut stale: serde_json::Value = serde_json::from_str(&value).unwrap();
            stale["outline"]["atoms"][0][1][0] = 99_999.into();
            let mut without_either: serde_json::Value = serde_json::from_str(&value).unwrap();
            let json = without_either.as_object_mut().unwrap();
            json.remove("outline");
            json.remove("fingerprint");
            let unreadable = Extended::Unreadable;
            let others = [
                (
                    value.replacen(r#""v":1"#, r#""v":2"#, 1),
                    unreadable("another version"),
                ),
                (value[..value.len() / 2].to_owned(), unreadable("not JSON")),
                ("garbage".to_owned(), unreadable("not JSON")),
                (stale.to_string(), Extended::Changed),
                (without_either.to_string(), unreadable("no fingerprint")),
                (
                    broken.to_string(),
                    unreadable("the molecule's references do not hold"),
                ),
            ];
            for (other, why) in others {
                let file = changed(format, &bytes, |doc| set_document_tag(doc, TAG, &other));
                let back = decode(format, &file).unwrap();
                assert_eq!(
                    back.molecule,
                    standard(format, &file).0,
                    "{format:?}: {other:.60}"
                );
                assert_ne!(back.molecule, mol, "{format:?}: {other:.60}");
                assert_eq!(back.extended, why, "{format:?}: {other:.60}");
                assert!(!back.note().is_empty(), "{format:?}: {other:.60}");
            }
        }
    }

    /// Two reactions, one under the other, and under both the table of the upper one.
    fn two_reactions() -> Molecule {
        let mut mol = Molecule::default();
        let mut chain = |at: [f32; 2], elements: &[&str]| {
            let mut last = None;
            for (i, e) in elements.iter().enumerate() {
                let atom = mol.add_atom((*e).to_owned(), [at[0] + 1.3 * i as f32, at[1]], 0);
                if let Some(last) = last.replace(atom) {
                    mol.add_bond(last, atom, BondOrder::Single);
                }
            }
        };
        chain([8.0, 8.0], &["C", "C"]);
        chain([20.0, 8.0], &["C", "C", "C"]);
        chain([8.0, 20.0], &["C", "O"]);
        chain([20.0, 20.0], &["C", "C", "O"]);
        let upper = mol.add_arrow([12.0, 8.0], [18.0, 8.0], ArrowKind::Reaction);
        mol.add_text([12.5, 7.0], "K2CO3 (2 eq)");
        mol.add_arrow([12.0, 20.0], [18.0, 20.0], ArrowKind::Reaction);
        let mut table = new_table(&mol, Some(upper)).unwrap();
        table.pos = [8.0, 23.0];
        table.reactants[0].sample_mass = Some(0.15);
        mol.push_object(PageObject::Table(table));
        mol
    }

    /// What the only table of `mol` shows: the formulas of its reactants and products, and the
    /// mass typed for the first.
    fn table_rows(mol: &Molecule) -> (Vec<String>, Vec<String>, Option<f64>) {
        let mut tables = mol.objects.iter().filter_map(PageObject::as_table);
        let state = TableState::of(mol, tables.next().unwrap());
        let (reactants, products) = state.formulas();
        (reactants, products, state.reactants[0].sample_mass)
    }

    fn upper_rows() -> (Vec<String>, Vec<String>, Option<f64>) {
        let all = |v: &[&str]| v.iter().map(|&s| s.to_owned()).collect();
        (all(&["C2H6", "CK2O3"]), all(&["C3H8"]), Some(0.15))
    }

    /// A table keeps its rows when another reaction is nearer to it and the tag is lost or out
    /// of date: it showed those of the other.
    #[test]
    fn a_table_keeps_its_rows_without_the_tag() {
        let mol = two_reactions();
        assert_eq!(table_rows(&mol), upper_rows());
        for format in Format::CHEMDRAW {
            let bytes = encode(format, &mol, None).unwrap();
            let mut doc = tree(format, &bytes);
            remove_document_tag(&mut doc, TAG);
            let lost = decode(format, &write(format, &doc)).unwrap();
            assert_eq!(lost.extended, Extended::Absent, "{format:?}");
            let stale = decode(format, &changed(format, &bytes, move_first_node)).unwrap();
            assert_eq!(stale.extended, Extended::Changed, "{format:?}");
            for read in [lost, stale] {
                assert_eq!(table_rows(&read.molecule), upper_rows(), "{format:?}");
                // And saved from there, in every format.
                for out in Format::ALL {
                    let again = encode(out, &read.molecule, Some(&read.original)).unwrap();
                    let again = decode(out, &again).unwrap().molecule;
                    assert_eq!(table_rows(&again), upper_rows(), "{format:?} → {out:?}");
                }
            }
        }
    }

    /// Its arrow deleted elsewhere, a table is not given to the other reaction.
    #[test]
    fn a_table_whose_arrow_was_deleted_elsewhere_keeps_its_rows() {
        const OBJ_ARROW: u16 = 0x8021;
        const PROP_SUPERSEDED_BY: u16 = 0x0013;
        for format in Format::CHEMDRAW {
            let bytes = encode(format, &two_reactions(), None).unwrap();
            let edited = changed(format, &bytes, |doc| {
                let page = doc.children.iter_mut().find(|c| c.tag == OBJ_PAGE).unwrap();
                let arrow = page
                    .children
                    .iter()
                    .find(|c| c.tag == OBJ_ARROW)
                    .unwrap()
                    .id;
                page.children.retain(|c| {
                    c.id != arrow && c.prop_int(PROP_SUPERSEDED_BY) != Some(arrow as i32)
                });
            });
            let read = decode(format, &edited).unwrap();
            assert_eq!(read.extended, Extended::Changed, "{format:?}");
            assert_eq!(
                read.molecule
                    .objects
                    .iter()
                    .filter_map(PageObject::as_arrow)
                    .count(),
                1
            );
            assert_eq!(table_rows(&read.molecule), upper_rows(), "{format:?}");
            for out in Format::ALL {
                let again = encode(out, &read.molecule, Some(&read.original)).unwrap();
                let again = decode(out, &again).unwrap();
                assert_eq!(again.molecule, read.molecule, "{format:?} → {out:?}");
                assert_eq!(
                    table_rows(&again.molecule),
                    upper_rows(),
                    "{format:?} → {out:?}"
                );
            }
        }
    }

    /// The drawing on the clipboard and in Office is plain CDX, without the tag.
    #[test]
    fn a_copied_table_keeps_its_rows() {
        let copied = molecule_to_cdx_bytes(&two_reactions()).unwrap();
        let read = cdx_bytes_to_molecule(&copied).unwrap();
        let mut editor = chembuider_rs::ChemStructEditor::default();
        assert!(editor.paste_drawing(&read));
        assert_eq!(table_rows(&editor.molecule), upper_rows());
    }

    /// Files from ChemDraw (no tag) open as they did before the tag existed.
    #[test]
    fn chemdraw_files_open_as_before() {
        for (path, format) in fixtures() {
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(tags_in(&bytes), 0, "{path:?}");
            let loaded = decode(format, &bytes).unwrap();
            let (plain, others) = standard(format, &bytes);
            assert_eq!(loaded.molecule, plain, "{path:?}");
            assert_eq!(loaded.other_objects, others, "{path:?}");
            assert_eq!(loaded.extended, Extended::Absent, "{path:?}");
            assert_eq!(
                loaded.note(),
                "",
                "{path:?}: nothing to say of a tag it never had"
            );
            // Saved here unedited, it comes back the same, the hidden objects too.
            for out in Format::CHEMDRAW {
                let saved = encode(out, &loaded.molecule, Some(&loaded.original)).unwrap();
                let back = decode(out, &saved).unwrap();
                assert_eq!(back.molecule, loaded.molecule, "{path:?} as {out:?}");
                assert_eq!(back.other_objects, others, "{path:?} as {out:?}");
            }
        }
    }

    /// The fingerprint must not depend on the run: the standard reader's molecule, and so its
    /// JSON, is the same every time (hash maps in a run each get their own random seed).
    #[test]
    fn the_fingerprint_of_a_file_is_the_same_every_time() {
        for (path, format) in fixtures() {
            let bytes = std::fs::read(&path).unwrap();
            let first = fingerprint(&standard(format, &bytes).0).unwrap();
            assert_eq!(first.len(), 64);
            for _ in 0..8 {
                let again = fingerprint(&standard(format, &bytes).0).unwrap();
                assert_eq!(again, first, "{path:?}");
            }
        }
    }

    /// Noise in the last bits does not change the fingerprint; an edit does.
    #[test]
    fn the_fingerprint_does_not_see_noise_but_sees_a_move() {
        let mut mol = lossless_drawing();
        // Positions as the standard reader leaves them, off any round number.
        for atom in &mut mol.atoms {
            atom.pos = [atom.pos[0] + 0.123_4, atom.pos[1] - 0.432_1];
        }
        let base = fingerprint(&mol).unwrap();
        // ±1e-9, below `f32` at these magnitudes, in the `f64` numbers the fingerprint rounds.
        let mut json = serde_json::to_value(&mol).unwrap();
        for (i, atom) in json["atoms"].as_array_mut().unwrap().iter_mut().enumerate() {
            let noise = if i % 2 == 0 { 1e-9 } else { -1e-9 };
            for x in atom["pos"].as_array_mut().unwrap() {
                *x = (x.as_f64().unwrap() + noise).into();
            }
        }
        assert_ne!(json, serde_json::to_value(&mol).unwrap());
        assert_eq!(hash(&json), base);
        // And a step of `f32` up or down in every position.
        let mut last_bit = mol.clone();
        for (i, atom) in last_bit.atoms.iter_mut().enumerate() {
            atom.pos = atom.pos.map(|x| {
                let bits = x.to_bits();
                f32::from_bits(if i % 2 == 0 { bits + 1 } else { bits - 1 })
            });
        }
        assert_ne!(last_bit, mol);
        assert_eq!(fingerprint(&last_bit).unwrap(), base);
        // An atom moved by 0.01 (0.096 pt) is another drawing.
        for (i, axis) in [(0, 0), (2, 1)] {
            let mut moved = mol.clone();
            moved.atoms[i].pos[axis] += 0.01;
            assert_ne!(fingerprint(&moved).unwrap(), base, "atom {i}, axis {axis}");
        }
    }

    /// The canonical JSON does not depend on the order of an object's keys.
    #[test]
    fn the_canonical_json_sorts_keys_and_rounds() {
        let write = |s: &str| {
            let mut out = Vec::new();
            write_canonical(&serde_json::from_str(s).unwrap(), &mut out);
            String::from_utf8(out).unwrap()
        };
        assert_eq!(
            write(r#"{"b":[1.0,-0.0004,2.0004999],"a":"x\"","c":null,"d":true,"e":-3}"#),
            r#"{"a":"x\"","b":[1000,0,2000],"c":null,"d":true,"e":-3}"#
        );
    }

    /// A small drawing with one of each thing the outline holds; `gap` leaves a gap in its ids.
    fn outline_drawing(gap: bool) -> Molecule {
        let mut mol = Molecule::default();
        if gap {
            let gone = mol.add_atom("C".to_owned(), [9.0, 9.0], 0);
            mol.remove_atom(gone);
        }
        let c = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
        let o = mol.add_atom("{@Times New Roman,12:OMe}".to_owned(), [1.5, 0.25], -1);
        let bond = mol.add_bond(c, o, BondOrder::Double);
        mol.bond_by_id_mut(bond).unwrap().stereo = BondStereo::WedgeUp;
        mol.ring_fills.push(chembuider_rs::molecule::RingFill {
            atoms: vec![c, o],
            color: [0, 0, 0, 255],
        });
        mol.add_arrow([0.0, 0.0], [1.0, 0.0], ArrowKind::Reaction);
        mol.add_text([-6.0, -9.0], "H_2O\nr.t.");
        mol.push_object(PageObject::Table(ReactionTable {
            id: 0,
            pos: [2.0, -1.25],
            arrow: None,
            reactants: Vec::new(),
            products: Vec::new(),
            written: None,
            source: None,
        }));
        mol.push_object(PageObject::Bracket(Bracket::new(
            vec![o, c],
            BracketUsage::default(),
        )));
        mol
    }

    /// The outline is written as 1.0 wrote it, and must be through 1.x (see [`Outline`]): a
    /// change here is a change to files already written.
    #[test]
    fn the_outline_is_written_as_1_0_wrote_it() {
        let outline = Outline::of(&outline_drawing(false));
        let json = serde_json::to_string(&outline).unwrap();
        assert_eq!(
            json,
            concat!(
                r#"{"atoms":[["C",[0,0],0],["OMe",[1500,250],-1]],"#,
                r#""bonds":[[0,1,"2","wedge"]],"ring_fills":1,"#,
                r#""objects":[{"arrow":[[0,0],[1000,0]]},{"text":[[-6000,-9000],"H2O\nr.t."]},"#,
                r#"{"table":[2000,-1250]},{"bracket":[1,0]}]}"#
            )
        );
        assert_eq!(serde_json::from_str::<Outline>(&json).unwrap(), outline);
    }

    /// What only changes how the drawing looks, or how chembuider-rs serialises it, does not
    /// change the outline, though it changes the fingerprint of 0.14 to 0.16.
    #[test]
    fn the_outline_is_of_the_drawing_not_its_look() {
        let base = outline_drawing(false);
        let mut look = outline_drawing(true);
        look.name = "renamed".to_owned();
        look.atoms[1].element = "OMe".to_owned();
        for atom in &mut look.atoms {
            atom.color = Some([10, 20, 30, 40]);
        }
        for bond in &mut look.bonds {
            bond.color = Some([10, 20, 30, 40]);
            bond.width = Some(2.0);
            bond.double_position = DoublePosition::Left;
        }
        look.ring_fills[0].color = [255, 0, 0, 128];
        for object in &mut look.objects {
            match object {
                PageObject::Arrow(a) => a.kind = ArrowKind::Equilibrium,
                PageObject::Text(t) => {
                    t.text = "{@Georgia,14:H_2O}\nr.t.".to_owned();
                    t.color = Some([0, 0, 255, 40]);
                }
                _ => {}
            }
        }
        assert_ne!(look.atoms[0].id, base.atoms[0].id, "ids of their own");
        assert_ne!(fingerprint(&look), fingerprint(&base));
        assert_eq!(Outline::of(&look), Outline::of(&base));
    }

    /// Noise in the last bits, or a step's difference after rounding, is the same drawing; an
    /// edit in ChemDraw is another.
    #[test]
    fn the_outline_sees_an_edit_but_not_noise() {
        let mol = outline_drawing(false);
        let written = Outline::of(&mol);
        assert!(written.matches(&written));
        let mut last_bit = mol.clone();
        for atom in &mut last_bit.atoms {
            atom.pos = atom.pos.map(|x| f32::from_bits(x.to_bits() + 1));
        }
        assert!(written.matches(&Outline::of(&last_bit)));
        let mut a_step = written.clone();
        a_step.atoms[1].1 = [1501, 249];
        a_step.objects[0] = OutlineObject::Arrow([-1, 1], [1001, 0]);
        a_step.objects[1] = OutlineObject::Text([-6001, -8999], "H2O\nr.t.".to_owned());
        a_step.objects[2] = OutlineObject::Table([2001, -1251]);
        assert!(written.matches(&a_step));
        type Edit = fn(&mut Molecule);
        let edits: [(&str, Edit); 13] = [
            ("atom moved by 0.01", |m| m.atoms[1].pos[1] += 0.01),
            ("element", |m| m.atoms[0].element = "N".to_owned()),
            ("charge", |m| m.atoms[1].charge = 0),
            ("atom added", |m| {
                m.add_atom("C".to_owned(), [3.0, 0.0], 0);
            }),
            ("order", |m| m.bonds[0].order = BondOrder::Single),
            ("stereo", |m| m.bonds[0].stereo = BondStereo::None),
            ("bond removed", |m| m.bonds.clear()),
            ("ring fill removed", |m| m.ring_fills.clear()),
            ("arrow moved", |m| {
                if let PageObject::Arrow(a) = &mut m.objects[0] {
                    a.head[0] += 0.5;
                }
            }),
            ("text edited", |m| {
                if let PageObject::Text(t) = &mut m.objects[1] {
                    t.text.push_str(", 2 h");
                }
            }),
            ("text removed", |m| {
                m.objects.remove(1);
            }),
            ("table moved", |m| {
                if let PageObject::Table(t) = &mut m.objects[2] {
                    t.pos[1] += 1.0;
                }
            }),
            ("bracket narrowed", |m| {
                if let PageObject::Bracket(b) = &mut m.objects[3] {
                    b.atoms.pop();
                }
            }),
        ];
        for (what, edit) in edits {
            let mut edited = mol.clone();
            edit(&mut edited);
            assert!(!written.matches(&Outline::of(&edited)), "{what}");
        }
    }

    /// The tag of `bytes` (in `format`), its JSON changed by `change`.
    fn retagged(
        format: Format,
        bytes: &[u8],
        change: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>),
    ) -> Vec<u8> {
        changed(format, bytes, |doc| {
            let tag = document_tag(doc, TAG).unwrap();
            let mut json: serde_json::Value = serde_json::from_str(&tag).unwrap();
            change(json.as_object_mut().unwrap());
            set_document_tag(doc, TAG, &json.to_string());
        })
    }

    /// A file written now has both checks: the outline, and the fingerprint that 0.15 and 0.16
    /// check, so that they use its extended data too.
    #[test]
    fn a_file_written_now_has_both_checks() {
        let mol = lossless_drawing();
        for format in Format::CHEMDRAW {
            let bytes = encode(format, &mol, None).unwrap();
            let tag = document_tag(&tree(format, &bytes), TAG).unwrap();
            let json: serde_json::Value = serde_json::from_str(&tag).unwrap();
            let (plain, _) = standard(format, &bytes);
            assert_eq!(json["v"], 1, "{format:?}");
            assert_eq!(
                json["fingerprint"].as_str(),
                fingerprint(&plain).as_deref(),
                "{format:?}"
            );
            let outline = Outline::deserialize(&json["outline"]).unwrap();
            assert_eq!(outline, Outline::of(&plain), "{format:?}");
            assert_eq!(outline.atoms.len(), plain.atoms.len(), "{format:?}");
        }
    }

    /// Once a later chembuider-rs reads or serialises the file otherwise, the fingerprint no
    /// longer holds; the outline does, and the file opens with its extended data.
    #[test]
    fn a_file_whose_fingerprint_no_longer_holds_is_used_by_its_outline() {
        let mol = lossless_drawing();
        for format in Format::CHEMDRAW {
            let bytes = encode(format, &mol, None).unwrap();
            let later = retagged(format, &bytes, |json| {
                json.insert("fingerprint".to_owned(), "0".repeat(64).into());
            });
            let back = decode(format, &later).unwrap();
            assert_eq!(back.extended, Extended::Used, "{format:?}");
            assert_eq!(back.molecule, mol, "{format:?}");
        }
    }

    /// A tag of 0.14 to 0.16 (no outline) is checked by its fingerprint: used while it holds,
    /// and the file read as a standard file once it was changed elsewhere. So is a tag whose
    /// outline does not read as one.
    #[test]
    fn a_tag_without_an_outline_is_checked_by_its_fingerprint() {
        let mol = lossless_drawing();
        for format in Format::CHEMDRAW {
            let bytes = encode(format, &mol, None).unwrap();
            let old = retagged(format, &bytes, |json| {
                json.remove("outline");
            });
            let broken_outline = retagged(format, &bytes, |json| {
                json.insert("outline".to_owned(), "garbage".into());
            });
            for file in [&old, &broken_outline] {
                let back = decode(format, file).unwrap();
                assert_eq!(back.extended, Extended::Used, "{format:?}");
                assert_eq!(back.molecule, mol, "{format:?}");
            }
            let moved = changed(format, &old, move_first_node);
            let back = decode(format, &moved).unwrap();
            assert_eq!(back.extended, Extended::Changed, "{format:?}");
            assert_eq!(back.molecule, standard(format, &moved).0, "{format:?}");
        }
    }

    #[test]
    fn references_that_do_not_hold_are_found() {
        let mol = lossless_drawing();
        assert!(consistent(&mol));
        let mut twice = mol.clone();
        let id = twice.atoms[0].id;
        twice.bonds[0].id = id;
        assert!(!consistent(&twice));
        let mut fill = mol.clone();
        fill.ring_fills.push(chembuider_rs::molecule::RingFill {
            atoms: vec![1, 9999],
            color: [0; 4],
        });
        assert!(!consistent(&fill));
        let mut onto_itself = mol.clone();
        onto_itself.bonds[0].end = onto_itself.bonds[0].begin;
        assert!(!consistent(&onto_itself));
    }
}
