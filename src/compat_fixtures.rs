//! Writes the files of `tests/data/compat/v1.0/`: what this version saves, kept so that every
//! later version is tested on opening them (`tests/compat_v1.rs`). Built here, inside the
//! crate, because it uses the test models of the 3D, conformer and scan modules.
//!
//! The files are only written when asked for, as `tests/compat_v1.rs` says:
//! `cargo test --lib -- --ignored write_v1_compat_fixtures`. Once 1.0 is out they are a
//! record of what it wrote, not to be written again by a later version.

use std::path::{Path, PathBuf};

use chembuider_rs::molecule::{ArrowKind, PageObject, PageText, TextAlign};
use chembuider_rs::{BondOrder, Molecule};

use crate::assembly::{Component, Design, Instance, Step};
use crate::geometry::math::Rigid;
use crate::io::{self, Format, package};
use crate::three_d::{Atom3d, Bond3d, ForceField, Job, PeriodicTorsion};
use crate::view_state::ViewMode;

/// Where the fixtures go.
fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/compat/v1.0")
}

/// Butane, drawn as a zigzag: its carbons are the first four atoms of
/// [`crate::conformer::tests::butane`]'s model.
fn butane() -> Molecule {
    let mut mol = Molecule::default();
    let carbons: Vec<u32> = [[0.0, 0.0], [1.3, 0.75], [2.6, 0.0], [3.9, 0.75]]
        .into_iter()
        .map(|pos| mol.add_atom("C".to_owned(), pos, 0))
        .collect();
    for pair in carbons.windows(2) {
        mol.add_bond(pair[0], pair[1], BondOrder::Single);
    }
    mol
}

/// What a ChemDraw file cannot say but the app's extended data can: a label in a font of its
/// own, an atom's colour with alpha, a text with alpha, a name, ids with a gap; and a reaction
/// arrow.
fn decorated() -> Molecule {
    let mut mol = Molecule::default();
    mol.name = "compat fixture, 日本語".to_owned(); // i18n-allow: test data, not UI text
    let c1 = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
    let gone = mol.add_atom("N".to_owned(), [0.5, 0.5], 0);
    let c2 = mol.add_atom("C".to_owned(), [1.3, 0.75], 0);
    let o = mol.add_atom("O".to_owned(), [2.6, 0.0], 0);
    let ome = mol.add_atom("{@Times New Roman,12:OMe}".to_owned(), [1.3, 2.25], 0);
    mol.remove_atom(gone);
    mol.add_bond(c1, c2, BondOrder::Single);
    mol.add_bond(c2, o, BondOrder::Double);
    mol.add_bond(c2, ome, BondOrder::Single);
    mol.atom_by_id_mut(o).unwrap().color = Some([200, 0, 0, 96]);
    mol.add_arrow([4.0, 0.5], [8.0, 0.5], ArrowKind::Reaction);
    mol.push_object(PageObject::Text(PageText {
        id: 0,
        pos: [6.0, -0.5],
        text: "{@Georgia,14:cat.} H_2O".to_owned(),
        align: TextAlign::Center,
        source: None,
        color: Some([0, 0, 255, 40]),
    }));
    mol
}

/// Water placed by a rosette, a stack, a move and a bend (every kind of step up to `.odasm`
/// version 4 but the crystal and the row), and twice by hand.
fn design() -> Design {
    let atom = |element: &str, pos| Atom3d {
        element: element.into(),
        pos,
        ..Default::default()
    };
    let bond = |end| Bond3d {
        begin: 0,
        end,
        order: 1,
        ..Default::default()
    };
    let mut ring = Step::new_ring();
    let mut stack = Step::new_stack();
    let mut transform = Step::new_transform();
    if let (Step::Ring(r), Step::Stack(s), Step::Transform(t)) =
        (&mut ring, &mut stack, &mut transform)
    {
        r.n = 3;
        s.n = 2;
        s.twist_deg = 15.0;
        t.offset = [1.0, 2.0, 3.0];
        t.euler_deg = [0.0, 0.0, 30.0];
    }
    let placed = |x| Instance {
        component: 0,
        transform: Rigid::translation([x, 10.0, 0.0]),
    };
    Design {
        components: vec![Component {
            name: "water".into(),
            atoms: vec![
                atom("O", [0.0, 0.0, 0.0]),
                atom("H", [0.96, 0.0, 0.0]),
                atom("H", [-0.24, 0.93, 0.0]),
            ],
            bonds: vec![bond(1), bond(2)],
            orient: Some([0, 1, 2]),
            ..Default::default()
        }],
        steps: vec![ring, stack, transform, Step::new_bend()],
        manual: vec![placed(0.0), placed(3.0)],
        ..Default::default()
    }
}

/// Write every fixture: a package of butane with all a document can hold (its 3D model with a
/// restraint, a dihedral interaction and a segment, a finished conformer search and scan of it, an
/// assembly and the view), the assembly as an `.odasm` file, and a drawing with what only the
/// extended data holds as CDXML and CDX.
#[test]
#[ignore = "writes the compatibility fixtures; run only to make them again"]
fn write_v1_compat_fixtures() {
    let dir = dir();
    std::fs::create_dir_all(&dir).unwrap();

    let drawing = butane();
    let model = crate::conformer::tests::butane(ForceField::Uff);
    let mut job = Job::with_model(model.clone(), &drawing);
    job.edit.constrain(&[0, 1, 2, 3], 180.0);
    job.edit.set_torsion_terms(vec![PeriodicTorsion {
        atoms: [0, 1, 2, 3],
        barrier: 1.5,
        periodicity: 3,
        phase: 0.0,
    }]);
    // Two carbons of butane (C1 and C2) as a segment, set apart from the view.
    let (mut segments, id) = crate::three_d::Segments::default()
        .with_new(&[0, 1], model.atoms.len())
        .expect("a segment");
    if let Some(segment) = segments.segment_mut(id) {
        segment.name = "END".to_owned();
        segment.chain = 'B';
        segment.color = crate::three_d::segments::SegmentColor::Carbon;
        segment.rgb = [200, 40, 40];
        segment.style = crate::three_d::segments::SegmentStyle::Spheres;
        segment.scale = 1.5;
        segment.opacity = 0.75;
    }
    job.edit.segments = segments;
    let model3d = job.to_saved().0.expect("the model");
    let settings = crate::conformer::Settings {
        starts: 3,
        force_field: ForceField::Uff,
        ..Default::default()
    };
    let mut search = crate::conformer::Run::start(&model, settings, &[], &[]).unwrap();
    search.wait();
    let scan = crate::scan::saved::tests::relaxed_butane_scan(&model);
    let design = design();
    let bytes = package::encode(&package::Saving {
        molecule: &drawing,
        original: None,
        assembly: Some(&design),
        view: Some(package::View {
            mode: ViewMode::ThreeD,
            ..package::View::default()
        }),
        model3d: Some(model3d),
        conformers: Some(search.to_saved().expect("the search ended")),
        dimers: None,
        scan: Some(scan.to_saved().expect("the scan ended")),
        unknown_parts: &[],
    })
    .unwrap();
    std::fs::write(dir.join("document.odchem"), bytes).unwrap();

    crate::assembly::file::save(&dir.join("assembly.odasm"), &design).unwrap();

    let mol = decorated();
    for format in Format::CHEMDRAW {
        let path = dir.join(format!("tagged.{}", format.extension()));
        io::save(&path, format, &mol, None).unwrap();
    }
}
