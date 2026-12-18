//! The extended CDX and CDXML: a standard ChemDraw file that also carries the document as this
//! app holds it, so reopening it here loses nothing.
//!
//! The ChemDraw object tree cannot say everything a [`Molecule`] holds (the ids of its atoms,
//! bonds and objects, a group's hydrogens, label fonts, which arrow a reaction table belongs to,
//! the stacking of objects, colour alpha, positions off the page, …). So beside it, directly in
//! the document object, goes one persistent object tag, [`TAG`], whose value is JSON:
//!
//! ```json
//! {"v":1,"fingerprint":"<SHA-256, lower-case hex>","molecule":{…the Molecule's serde JSON…}}
//! ```
//!
//! ChemDraw keeps the tag when it saves the file again and shows nothing of it. The
//! `fingerprint` is the SHA-256 of the serde JSON of the molecule the standard reader
//! ([`read_cdx`] / [`read_cdxml`]) gets from the file as written, its numbers rounded to a
//! thousandth so that other systems' maths libraries agree ([`STEPS_PER_UNIT`]). On reading, the
//! tag's molecule
//! is used only when the standard reader gets that same molecule again; anything else — the
//! structures, arrows or texts edited in ChemDraw, an unknown `v`, broken JSON, a molecule
//! whose references do not hold — falls back to the standard read, losing what a plain file
//! loses. A file edited in ChemDraw only in objects the editor does not show keeps the tag's
//! molecule, as it should: those objects are kept apart ([`super::Loaded::original`]).
//!
//! Falling back is not silent: what became of the tag is in [`super::Loaded::extended`]
//! ([`Extended`]), and the status bar says when a file had one that was not used.
//!
//! The fingerprint is not of the file's bytes because ChemDraw's object tree does not come back
//! byte for byte through CDXML (the order of style properties, text written twice, ids given to
//! objects written without one); what the reader makes of it does.

use chembuider_rs::Molecule;
use chembuider_rs::molecule::cdx::{
    cdxml_of_document, document_tag, read_cdx, read_cdxml, remove_document_tag, set_document_tag,
};
use chembuider_rs::molecule::cdx_codec::{self, CdxObject};
use chembuider_rs::molecule::{CurlyEnd, PageObject};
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
    // The fingerprint is of what the reader gets from the bytes being returned, so it is checked
    // against the tagged bytes rather than assumed: the tag sits outside the pages, which is
    // all the reader looks at, so the first check holds. Should it not, the tag is written
    // again with what the reader got.
    let mut tagged = None;
    for _ in 0..3 {
        let Some(fingerprint) = standard_read(format, &bytes).as_ref().and_then(fingerprint) else {
            break;
        };
        if tagged.as_ref() == Some(&fingerprint) {
            return bytes;
        }
        let value =
            format!(r#"{{"v":{VERSION},"fingerprint":"{fingerprint}","molecule":{molecule}}}"#);
        set_document_tag(doc, TAG, &value);
        bytes = write(format, doc);
        tagged = Some(fingerprint);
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
/// says which.
pub(super) fn tagged_molecule(
    doc: &CdxObject,
    standard: &Molecule,
) -> (Option<Molecule>, Extended) {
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
fn parse(value: &str, standard: &Molecule) -> Result<Molecule, Extended> {
    let mut json: serde_json::Value =
        serde_json::from_str(value).map_err(|_| Extended::Unreadable("not JSON"))?;
    if json.get("v").and_then(serde_json::Value::as_u64) != Some(VERSION) {
        return Err(Extended::Unreadable("another version"));
    }
    let written = json.get("fingerprint").and_then(serde_json::Value::as_str);
    if written.is_none() {
        return Err(Extended::Unreadable("no fingerprint"));
    }
    if written != fingerprint(standard).as_deref() {
        return Err(Extended::Changed);
    }
    let mol: Molecule = serde_json::from_value(json["molecule"].take())
        .map_err(|_| Extended::Unreadable("not a molecule"))?;
    if !consistent(&mol) {
        return Err(Extended::Unreadable(
            "the molecule's references do not hold",
        ));
    }
    Ok(mol)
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

/// How many steps a unit of the molecule's numbers is rounded to in the fingerprint: 1/1000.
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
fn fingerprint(mol: &Molecule) -> Option<String> {
    Some(hash(&serde_json::to_value(mol).ok()?))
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
    unique && bonds_hold && fills_hold && objects_hold
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use chembuider_rs::molecule::cdx::{
        cdxml_document, merge_into_cdx, molecule_to_cdx_document, molecule_to_cdxml,
    };
    use chembuider_rs::molecule::{ArrowKind, PageText, ReactionTable, TableEntry, TextAlign};
    use chembuider_rs::{BondOrder, Molecule};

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
            source: None,
        }));
    }

    fn lossless_drawing() -> Molecule {
        let mut mol = Molecule::default();
        decorate(&mut mol);
        mol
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
            let tables = plain.objects.iter().filter_map(PageObject::as_table);
            assert!(tables.into_iter().all(|t| t.arrow.is_none()), "{format:?}");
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
            let moved = changed(format, &bytes, |doc| {
                let node = first_node(doc);
                let mut pos = node.prop(PROP_2D_POSITION).unwrap().to_vec();
                let x = i32::from_le_bytes(pos[4..8].try_into().unwrap()) + 20 * 65536;
                pos[4..8].copy_from_slice(&x.to_le_bytes());
                node.set(PROP_2D_POSITION, pos);
            });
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

    /// A tag of another version, one that is not JSON, and one whose molecule does not hold
    /// together (even with the right fingerprint) are all passed over, saying so: one whose
    /// fingerprint is not the file's as a file changed elsewhere, the others as data that
    /// cannot be read.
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
            let unreadable = Extended::Unreadable;
            let others = [
                (
                    value.replacen(r#""v":1"#, r#""v":2"#, 1),
                    unreadable("another version"),
                ),
                (value[..value.len() / 2].to_owned(), unreadable("not JSON")),
                ("garbage".to_owned(), unreadable("not JSON")),
                (
                    value.replacen(r#""fingerprint":""#, r#""fingerprint":"0"#, 1),
                    Extended::Changed,
                ),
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
