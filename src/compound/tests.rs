use super::*;
use chembuider_rs::molecule::cdx::{cdxml_document, cdxml_of_document, remove_document_tag};
use chembuider_rs::molecule::smiles::read;
use chembuider_rs::molecule::{ArrowKind, PageObject};
use chembuider_rs::{Atom, BondStereo, Config, Molecule};
use std::collections::HashSet;

use crate::io::{Export, Format, decode, encode, export};
use crate::three_d::{molfile, part};

fn put(m: &mut Molecule, smiles: &str, at: [f32; 2]) -> Vec<u32> {
    let drawn = read::parse_laid_out(smiles).unwrap().mol;
    let new = m.insert(&drawn, at);
    drawn.atoms.iter().map(|a| new.atoms[&a.id]).collect()
}

/// `smiles`, called 1 by the text under it, and its label.
fn labelled(m: &mut Molecule, smiles: &str) -> (Vec<u32>, u32) {
    let atoms = put(m, smiles, [0.0, -20.0]);
    let caption = m.add_text([0.0, -17.0], "1");
    let (id, _) = m.name_compound(atoms[0], "1", Some(caption)).unwrap();
    let label = m.add_compound_label(id, [0.0, 0.0]).unwrap();
    (atoms, label)
}

fn elements(m: &Molecule) -> Vec<&str> {
    let mut all: Vec<&str> = m.atoms.iter().map(|a| a.element.as_str()).collect();
    all.sort_unstable();
    all
}

#[test]
fn every_notice_says_which_label() {
    let name = || "2a".to_owned();
    for notice in [
        CompoundNotice::LabelIsWhole(name()),
        CompoundNotice::NameTaken(name()),
        CompoundNotice::BadName(name()),
        CompoundNotice::LabelOfLabel(name()),
        CompoundNotice::KeptApart(name()),
        CompoundNotice::Follows(name()),
        CompoundNotice::Relinked(name()),
        CompoundNotice::Joined {
            kept: name(),
            lost: "1".into(),
        },
    ] {
        assert!(message(&notice).contains("2a"), "{notice:?}");
    }
    assert!(!message(&CompoundNotice::NotOneStructure).is_empty());
    assert!(!message(&CompoundNotice::OffArrow).is_empty());
}

/// The model of a label is that of its structure, and is out of date once that is edited: not by
/// what else is drawn.
#[test]
fn a_model_of_a_label_follows_the_structure() {
    let mut m = Molecule::default();
    let (atoms, label) = labelled(&mut m, "CCO");
    let scope = part::target(&m, [], Some(label)).unwrap().unwrap();
    assert_eq!(scope, [label]);
    let built = part::scoped(&m, Some(&scope));
    assert_eq!(elements(&built), ["C", "C", "O"]);
    let molfile = molfile::to_molfile(&built, &Config::default()).unwrap();
    assert!(molfile.contains("  3  2  "), "{molfile}");
    let sources = molfile::atom_sources(&built, &Config::default()).unwrap();
    let drawn = |id: &u32| m.atom_by_id(*id).is_some();
    assert!(!sources.iter().flatten().any(drawn), "no atom of the page");

    for scope in [Some(&scope[..]), None] {
        let was = part::structure(&m, scope);
        // Texts, colours, and for the label alone another structure.
        let mut other = m.clone();
        other.add_text([9.0, 9.0], "x");
        other.atom_by_id_mut(atoms[0]).unwrap().color = Some([1, 2, 3, 255]);
        assert_eq!(part::structure(&other, scope), was);
        if scope.is_some() {
            put(&mut other, "CC", [40.0, 0.0]);
            assert_eq!(part::structure(&other, scope), was);
        }
        let mut edited = m.clone();
        edited.atom_by_id_mut(atoms[2]).unwrap().element = "S".into();
        assert_ne!(part::structure(&edited, scope), was);
        // As it is saved with a model and read again.
        let json = serde_json::to_string(&was).unwrap();
        let read: Molecule = serde_json::from_str(&json).unwrap();
        assert_eq!(part::structure(&read, None), was);
    }
    // One that stands for nothing is no carbon, whatever it is called.
    let mut lost = Molecule::default();
    lost.atoms.push(Atom {
        element: "C".into(),
        ..m.atom_by_id(label).unwrap().clone()
    });
    assert!(molfile::to_molfile(&lost, &Config::default()).is_err());
}

#[test]
fn smiles_are_of_what_labels_and_abbreviations_stand_for() {
    let config = Config::default();
    let written = |m: &Molecule| {
        String::from_utf8(export(Export::Smiles, m, &config).unwrap())
            .unwrap()
            .trim()
            .to_owned()
    };
    let mut m = Molecule::default();
    let (atoms, label) = labelled(&mut m, "CCO");
    assert_eq!(written(&m), "CCO.CCO");
    let one = crate::smiles::target(&m, &HashSet::from([label]));
    assert_eq!(crate::smiles::compute(&one, &config).unwrap(), "CCO");
    // An abbreviation is written out in both, and what has no reading stays open.
    m.atom_by_id_mut(atoms[0]).unwrap().element = "Ph".into();
    let whole = written(&m);
    assert!(whole.len() > 20 && !whole.contains('*'), "{whole}");
    m.atom_by_id_mut(atoms[0]).unwrap().element = "R".into();
    assert_eq!(written(&m).matches("[*]").count(), 2);
}

/// An SN2 reaction with its substrate as a label.
#[test]
fn a_mechanism_is_worked_out_through_a_label() {
    let mut m = Molecule::default();
    let (_, label) = labelled(&mut m, "CBr");
    let hydroxide = put(&mut m, "[OH-]", [-4.0, 0.0]);
    let arrow = m.add_arrow([3.0, 0.0], [8.0, 0.0], ArrowKind::Reaction);
    put(&mut m, "CO", [10.0, 0.0]);
    let proposal = crate::mechanism::propose(&m, arrow).expect("found");
    // There are no atoms to draw arrows on at the label: they are on the structures of a row.
    assert!(proposal.row().is_some());
    let mut after = m.clone();
    let arrows = proposal.apply(&mut after);
    assert!(arrows.len() >= 2);
    assert!(after.compound_of_label(label).is_some() && after.atom_by_id(hydroxide[0]).is_some());
    for id in arrows {
        let Some(PageObject::Curly(c)) = after.object_by_id(id) else {
            panic!("a curly arrow")
        };
        assert!(!c.atoms(&after).contains(&label));
    }
}

#[test]
fn labels_come_back_from_every_format() {
    let mut m = Molecule::default();
    let (atoms, label) = labelled(&mut m, "C[C@H](O)N");
    assert!(
        m.bonds.iter().any(|b| b.stereo != BondStereo::None) || {
            let bond = m.bond_between(atoms[1], atoms[2]).unwrap().id;
            m.bond_by_id_mut(bond).unwrap().stereo = BondStereo::WedgeUp;
            true
        }
    );
    let alone = m.part(&[label].into(), &HashSet::new());
    for m in [m, alone] {
        let json = |m: &Molecule| serde_json::to_value(m).unwrap();
        for format in [Format::Cdx, Format::Cdxml, Format::Package] {
            let bytes = encode(format, &m, None).unwrap();
            let read = decode(format, &bytes).unwrap().molecule;
            assert_eq!(json(&read), json(&m), "{format:?}");
        }
        // Without the application's own data.
        let bytes = encode(Format::Cdxml, &m, None).unwrap();
        let mut doc = cdxml_document(std::str::from_utf8(&bytes).unwrap()).unwrap();
        remove_document_tag(&mut doc, "ODC/Molecule").expect("it was there");
        let plain = cdxml_of_document(&doc);
        let read = decode(Format::Cdxml, plain.as_bytes()).unwrap().molecule;
        let label = read.atoms.iter().find(|a| a.compound.is_some()).unwrap().id;
        assert_eq!(read.compounds()[0].name, "1");
        let structure = read.structure_of(label);
        assert_eq!(structure.atoms.len(), 4);
        let stereo = |b: &chembuider_rs::Bond| b.stereo != BondStereo::None;
        assert_eq!(structure.bonds.iter().filter(|b| stereo(b)).count(), 1);
    }
}

/// An edit in ChemDraw inside a label alone, which the page's outline does not show.
#[test]
fn a_structure_changed_inside_its_label_is_read() {
    let mut m = Molecule::default();
    let (_, label) = labelled(&mut m, "CCO");
    m.atom_by_id_mut(label).unwrap().color = Some([10, 20, 30, 255]);
    let alone = m.part(&[label].into(), &HashSet::new());
    for (mol, want) in [(&alone, "S"), (&m, "O")] {
        let bytes = encode(Format::Cdxml, mol, None).unwrap();
        let xml = String::from_utf8(bytes).unwrap();
        // The label comes last in the page of the second: its inside is the last oxygen of all.
        let at = xml.rfind("Element=\"8\"").expect("an oxygen");
        let edited = format!("{}Element=\"16\"{}", &xml[..at], &xml[at + 11..]);
        let loaded = decode(Format::Cdxml, edited.as_bytes()).unwrap();
        let label = loaded.molecule.atoms.iter();
        let label = label.clone().find(|a| a.compound.is_some()).unwrap();
        assert_eq!(
            label.color,
            Some([10, 20, 30, 255]),
            "all else is the app's own"
        );
        let structure = loaded.molecule.structure_of(label.id);
        assert!(elements(&structure).contains(&want), "{want}");
    }
    // Only such a drawing says it.
    let has = |m: &Molecule| {
        let bytes = encode(Format::Cdxml, m, None).unwrap();
        String::from_utf8(bytes).unwrap().contains("inside")
    };
    assert!(has(&alone) && !has(&m));
}

/// A file made to keep the reader busy, or to break it.
#[test]
fn what_a_label_holds_is_checked() {
    let mut m = Molecule::default();
    let (_, label) = labelled(&mut m, "CCO");
    let alone = m.part(&[label].into(), &HashSet::new());
    let xml = String::from_utf8(encode(Format::Cdxml, &alone, None).unwrap()).unwrap();
    // In the application's own copy, a structure whose bond ends at an atom it does not have.
    let bond = xml
        .find("&quot;end&quot;:")
        .or_else(|| xml.find("\"end\":"));
    let at = bond.expect("a bond in the copy");
    let colon = at + xml[at..].find(':').unwrap() + 1;
    let digits = xml[colon..].bytes().take_while(u8::is_ascii_digit).count();
    let broken = format!("{}77777{}", &xml[..colon], &xml[colon + digits..]);
    let read = decode(Format::Cdxml, broken.as_bytes()).unwrap().molecule;
    let label = read.atoms.iter().find(|a| a.compound.is_some()).unwrap().id;
    assert_eq!(elements(&read.structure_of(label)), ["C", "C", "O"]);
}

/// Names beyond what is read are said to be left out when the file is opened.
#[test]
fn names_that_were_not_read_are_told() {
    let mut m = Molecule::default();
    for k in 0..1003 {
        let atom = m.add_atom("C".into(), [k as f32 * 4.0, 0.0], 0);
        m.name_compound(atom, &format!("n{k}"), None).unwrap();
    }
    for format in [Format::Cdxml, Format::Package] {
        let loaded = decode(format, &encode(format, &m, None).unwrap()).unwrap();
        assert!(
            loaded.note().contains('3'),
            "{format:?}: {:?}",
            loaded.note()
        );
    }
    let few = decode(
        Format::Cdxml,
        &encode(Format::Cdxml, &m.part(&[1].into(), &HashSet::new()), None).unwrap(),
    );
    assert_eq!(few.unwrap().note(), "");
}

mod check_file;

/// A label in a text comes back from every format, with the app's own data and from what ChemDraw reads alone.
#[test]
fn a_label_in_a_text_comes_back_from_every_format() {
    let mut m = Molecule::default();
    labelled(&mut m, "CCO");
    let name = m.compounds()[0].name.clone();
    let text = m.add_text(
        [0.0, 30.0],
        format!("{{#:{name}}} (1 eq), **{{#:{name}}}**, {name}"),
    );
    let says = |m: &Molecule| {
        let mut texts = m.objects.iter().filter_map(|o| o.as_text());
        texts.next_back().unwrap().text.clone()
    };
    let want = m
        .object_by_id(text)
        .unwrap()
        .as_text()
        .unwrap()
        .text
        .clone();
    for format in [Format::Cdxml, Format::Cdx] {
        let bytes = encode(format, &m, None).unwrap();
        let read = decode(format, &bytes).unwrap();
        assert_eq!(
            (says(&read.molecule), read.note()),
            (want.clone(), String::new())
        );
        // Another program leaves out what is not its own.
        let bytes = String::from_utf8_lossy(&bytes).replace("ODC/Molecule", "XYZ/Molecule");
        if format == Format::Cdxml {
            let read = decode(format, bytes.as_bytes()).unwrap();
            assert_eq!(says(&read.molecule), want);
            // Of two items that say the same neither is certain.
            let changed = bytes.replace(" (1 eq), ", " (2 eq), ");
            let read = decode(format, changed.as_bytes()).unwrap();
            assert!(says(&read.molecule).starts_with(&format!("{name} (2 eq)")));
            assert!(read.note().contains('2'), "{}", read.note());
        }
    }
    let saved: Molecule = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
    assert_eq!(says(&saved), want);
}

/// The label button shows and does the same for a selected text as for one in the text box: on, and off again.
#[test]
fn the_label_button_goes_on_and_off_for_a_selected_text() {
    use crate::ui::format_bar::Value;
    use crate::ui::text_format::{LabelPress, LabelState};
    let mut editor = chembuider_rs::ChemStructEditor::default();
    labelled(&mut editor.molecule, "CCO");
    let text = editor.molecule.add_text([0.0, 30.0], "1");
    editor.selected_objects = [text].into();
    for on in [true, false, true, false] {
        let state = LabelState::of(&editor);
        assert_eq!(state.value, Value::Same(!on));
        let LabelPress::Change(change) = state.press() else {
            panic!("{:?}", state.press());
        };
        assert!(editor.apply_text_format(change), "{on}");
        let text = editor.molecule.object_by_id(text).unwrap();
        assert_eq!(text.as_text().unwrap().labels().len(), usize::from(on));
    }
}
