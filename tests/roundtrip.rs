//! Open → save → open on files made by ChemDraw: the structures, the arrows and texts the
//! editor shows, and the objects it cannot show yet (schemes, shapes, …) must all survive, in
//! either format.

use std::path::{Path, PathBuf};

use open_draw_chemistry::io::{self, Format};

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

const FILES: [&str; 5] = [
    "chemdraw26_benzene.cdx",
    "chemdraw26_charge_stereo.cdx",
    "Reaction.cdx",
    "Reaction.cdxml",
    "scheme_two_rows.cdxml",
];

#[test]
fn chemdraw_files_open_with_their_structures() {
    for name in FILES {
        let loaded = io::load(&data(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!loaded.molecule.atoms.is_empty(), "{name}: no atoms read");
    }
}

/// Arrows and texts as (kind or text, first point), rounded to 0.01 units, for comparing.
fn page_objects(mol: &chembuider_rs::Molecule) -> Vec<(String, [i32; 2])> {
    use chembuider_rs::molecule::PageObject;
    let r = |p: [f32; 2]| [(p[0] * 100.0).round() as i32, (p[1] * 100.0).round() as i32];
    mol.objects
        .iter()
        .map(|o| match o {
            PageObject::Arrow(a) => (format!("{:?}", a.kind), r(a.tail)),
            PageObject::Text(t) => (t.text.clone(), r(t.pos)),
            PageObject::Table(t) => ("Table".to_owned(), r(t.pos)),
            PageObject::Bracket(b) => (format!("Bracket {}", b.label), [0, 0]),
            PageObject::Curly(c) => (format!("Curly {:?}", c.kind), [0, 0]),
            PageObject::Shape(s) => ("Shape".to_owned(), r(s.bounds().unwrap_or_default()[0])),
        })
        .collect()
}

#[test]
fn a_reaction_opens_with_its_arrow_and_texts_editable() {
    // The summary is checked in Japanese.
    let _lang = open_draw_chemistry::i18n::ScopedLanguage::new(open_draw_chemistry::i18n::Lang::Ja);
    for name in ["Reaction.cdx", "Reaction.cdxml"] {
        let loaded = io::load(&data(name)).unwrap();
        let objects = page_objects(&loaded.molecule);
        let kinds: Vec<&str> = objects.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(kinds, ["(I)", "(I)", "Reaction"], "{name}");
        // The reaction scheme and the two chemical properties have no appearance of their own.
        assert_eq!(loaded.other_objects, 0, "{name}");
        assert_eq!(
            loaded.summary(),
            "矢印 1 本・テキスト 2 個を編集できます",
            "{name}"
        );
    }
}

#[test]
fn a_moved_arrow_is_saved_moved_and_a_deleted_one_is_gone() {
    use chembuider_rs::molecule::PageObject;
    for name in ["Reaction.cdx", "Reaction.cdxml"] {
        let loaded = io::load(&data(name)).unwrap();
        for format in Format::ALL {
            let mut mol = loaded.molecule.clone();
            let arrow = mol
                .objects
                .iter_mut()
                .find(|o| o.as_arrow().is_some())
                .unwrap();
            arrow.translate([0.0, 2.0]);
            let bytes = io::encode(format, &mol, Some(&loaded.original)).unwrap();
            let back = io::decode(format, &bytes).unwrap();
            assert_eq!(
                page_objects(&back.molecule),
                page_objects(&mol),
                "{name} → {format:?}"
            );

            let id = mol
                .objects
                .iter()
                .find(|o| o.as_arrow().is_some())
                .map(PageObject::id);
            mol.remove_object(id.unwrap());
            let bytes = io::encode(format, &mol, Some(&loaded.original)).unwrap();
            let back = io::decode(format, &bytes).unwrap();
            assert!(
                back.molecule.objects.iter().all(|o| o.as_arrow().is_none()),
                "{name} → {format:?}: the deleted arrow is not written"
            );
            assert_eq!(back.other_objects, loaded.other_objects);
        }
    }
}

#[test]
fn saving_in_either_format_keeps_structures_and_other_objects() {
    for name in FILES {
        let loaded = io::load(&data(name)).unwrap();
        for format in Format::ALL {
            let bytes = io::encode(format, &loaded.molecule, Some(&loaded.original))
                .unwrap_or_else(|e| panic!("{name} → {format:?}: {e}"));
            let back = io::decode(format, &bytes)
                .unwrap_or_else(|e| panic!("{name} → {format:?} → back: {e}"));
            assert_eq!(
                back.molecule.atoms.len(),
                loaded.molecule.atoms.len(),
                "{name} → {format:?}: atoms"
            );
            assert_eq!(
                back.molecule.bonds.len(),
                loaded.molecule.bonds.len(),
                "{name} → {format:?}: bonds"
            );
            assert_eq!(
                back.other_objects, loaded.other_objects,
                "{name} → {format:?}: objects other than structures"
            );
            assert_eq!(
                page_objects(&back.molecule),
                page_objects(&loaded.molecule),
                "{name} → {format:?}: arrows and texts, where they were"
            );
        }
    }
}

#[test]
fn an_edit_is_what_gets_saved() {
    let loaded = io::load(&data("chemdraw26_benzene.cdx")).unwrap();
    let mut mol = loaded.molecule.clone();
    let any = mol.atoms[0].id;
    let n = mol.add_atom("N".to_owned(), [10.0, 10.0], 0);
    mol.add_bond(any, n, chembuider_rs::BondOrder::Single);

    let bytes = io::encode(Format::Cdx, &mol, Some(&loaded.original)).unwrap();
    let back = io::decode(Format::Cdx, &bytes).unwrap();
    assert_eq!(back.molecule.atoms.len(), loaded.molecule.atoms.len() + 1);
    assert!(back.molecule.atoms.iter().any(|a| a.element == "N"));
}

/// Curly arrows drawn on a structure read from ChemDraw are saved into the document in either
/// format and come back with the same roles (the bond, the atom its electrons move onto, the
/// target atom), one drawn automatically and one shaped by hand, with the summary counting them.
#[test]
fn a_curly_arrow_drawn_on_a_chemdraw_structure_is_saved_and_read_back() {
    use chembuider_rs::molecule::{CurlyArrow, CurlyEnd, CurlyKind};
    let _lang = open_draw_chemistry::i18n::ScopedLanguage::new(open_draw_chemistry::i18n::Lang::En);
    let loaded = io::load(&data("chemdraw26_benzene.cdx")).unwrap();
    let mut mol = loaded.molecule.clone();
    let bond = mol.bonds[0].clone();
    let other = mol
        .atoms
        .iter()
        .find(|a| a.id != bond.begin && a.id != bond.end)
        .unwrap()
        .id;
    let arrow = CurlyArrow {
        flip: true,
        ..CurlyArrow::new(
            CurlyEnd::Bond {
                bond: bond.id,
                onto: bond.end,
            },
            CurlyEnd::Atom(other),
            CurlyKind::Single,
        )
    };
    mol.add_curly_arrow(arrow.clone());
    let shaped = CurlyArrow {
        path: vec![[0.2, -0.6], [0.8, 0.6]],
        ..CurlyArrow::new(
            CurlyEnd::Atom(other),
            CurlyEnd::Atom(bond.begin),
            CurlyKind::Pair,
        )
    };
    mol.add_curly_arrow(shaped.clone());
    let pos = |m: &chembuider_rs::Molecule, id: u32| {
        let p = m.atom_by_id(id).unwrap().pos;
        [(p[0] * 100.0).round() as i32, (p[1] * 100.0).round() as i32]
    };
    for format in Format::ALL {
        let bytes = io::encode(format, &mol, Some(&loaded.original)).unwrap();
        let back = io::decode(format, &bytes).unwrap();
        let read: Vec<&CurlyArrow> = back.molecule.curly_arrows().collect();
        assert_eq!(read.len(), 2, "{format:?}");
        let c = read[0];
        let CurlyEnd::Bond { bond: b, onto } = c.from else {
            panic!("{format:?}: {c:?}")
        };
        let b = back.molecule.bond_by_id(b).unwrap();
        let mut ends = [pos(&back.molecule, b.begin), pos(&back.molecule, b.end)];
        let mut expected = [pos(&mol, bond.begin), pos(&mol, bond.end)];
        ends.sort();
        expected.sort();
        assert_eq!(ends, expected, "{format:?}: the same bond");
        assert_eq!(pos(&back.molecule, onto), pos(&mol, bond.end), "{format:?}");
        let CurlyEnd::Atom(target) = c.to else {
            panic!("{format:?}: {c:?}")
        };
        assert_eq!(pos(&back.molecule, target), pos(&mol, other), "{format:?}");
        assert!(c.flip && !c.is_shaped(), "{format:?}: {c:?}");
        assert_eq!(c.kind, CurlyKind::Single);
        let s = read[1];
        assert_eq!(s.path.len(), 2, "{format:?}: {s:?}");
        for (p, q) in s.path.iter().zip(&shaped.path) {
            assert!(
                (p[0] - q[0]).abs() < 1e-3 && (p[1] - q[1]).abs() < 1e-3,
                "{format:?}: {s:?}"
            );
        }
        assert_eq!(back.other_objects, loaded.other_objects, "{format:?}");
        assert!(
            back.summary().contains("2 curly arrows"),
            "{}",
            back.summary()
        );
    }
}

/// A structure ChemDraw turned in 3D (diphenylmethane, each node with `xyz` besides `p`):
/// opened, its atoms have their depth; saved in either format and opened again, they still
/// have it, so ChemDraw can turn it on. Turned in 3D here before saving, the new depths are
/// what is saved.
#[test]
fn a_structure_turned_in_3d_keeps_its_depth() {
    use chembuider_rs::ChemStructEditor;
    use chembuider_rs::molecule::depth;
    let _lang = open_draw_chemistry::i18n::ScopedLanguage::new(open_draw_chemistry::i18n::Lang::En);
    let loaded = io::load(&data("chemdraw26_3d_rotated.cdxml")).unwrap();
    assert_eq!(loaded.molecule.atoms.len(), 13);
    assert!(loaded.molecule.atoms.iter().all(|a| a.z.is_some()));
    assert_eq!(
        loaded.summary(),
        "structures turned in 3D can be turned further with the 3D rotate tool"
    );

    let mut editor = ChemStructEditor::default();
    editor.molecule = loaded.molecule.clone();
    assert!(editor.rotate_selection_3d(depth::axis_angle([0.0, 1.0, 0.0], 30f32.to_radians())));
    for mol in [&loaded.molecule, &editor.molecule] {
        for format in Format::ALL {
            let bytes = io::encode(format, mol, Some(&loaded.original)).unwrap();
            if format == Format::Cdxml {
                let xml = String::from_utf8(bytes.clone()).unwrap();
                assert_eq!(xml.matches(" xyz=\"").count(), 13, "{format:?}");
            }
            let back = io::decode(format, &bytes).unwrap().molecule;
            assert_eq!(back.atoms.len(), mol.atoms.len(), "{format:?}");
            for (a, b) in back.atoms.iter().zip(&mol.atoms) {
                assert!((a.pos[0] - b.pos[0]).abs() < 1e-4 && (a.pos[1] - b.pos[1]).abs() < 1e-4);
                assert!(
                    (a.z.unwrap() - b.z.unwrap()).abs() < 1e-4,
                    "{format:?}: {a:?} vs {b:?}"
                );
            }
        }
    }
}
