//! Files Open DrawChemistry 1.0 wrote must open in every later 1.x version with what they hold:
//! the files in `tests/data/compat/v1.0/` are opened here and their essential contents checked.
//!
//! The fixtures were written by the app's own encoders (`src/compat_fixtures.rs`). To write
//! them again, which only a 1.0 build may do (once 1.0 is out they are a record of what it
//! wrote, and a later version must not replace them):
//!
//! ```text
//! cargo test --lib -- --ignored write_v1_compat_fixtures
//! ```
//!
//! They are binary to git (`.gitattributes`), so their bytes are never normalised.

use std::path::{Path, PathBuf};

use chembuider_rs::Config;
use open_draw_chemistry::assembly::Step;
use open_draw_chemistry::document::Document;
use open_draw_chemistry::io::{self, Extended, Format, package};
use open_draw_chemistry::three_d::segments::{SegmentColor, SegmentStyle};
use open_draw_chemistry::three_d::{Constraint, ForceField};
use open_draw_chemistry::ui::ViewMode;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/compat/v1.0")
        .join(name)
}

/// The assembly in the fixtures: water, built by a rosette, a stack, a move and a bend, and
/// placed twice by hand.
fn assert_is_the_design(design: &open_draw_chemistry::assembly::Design) {
    assert_eq!(design.components.len(), 1);
    assert_eq!(design.components[0].name, "water");
    assert_eq!(design.components[0].atoms.len(), 3);
    assert!(matches!(
        design.steps[..],
        [
            Step::Ring(_),
            Step::Stack(_),
            Step::Transform(_),
            Step::Bend(_)
        ]
    ));
    assert_eq!(design.manual.len(), 2);
}

/// The package holds butane's drawing (its extended CDXML used), its 3D model under UFF with a
/// restraint, a dihedral interaction and a segment, a finished conformer search and relaxed scan of it,
/// the assembly and the view; opened as a document, all of it is there, unchanged.
#[test]
fn a_package_of_1_0_opens_with_all_it_holds() {
    let path = fixture("document.odchem");
    let package = package::load(&path).unwrap();
    assert_eq!(package.manifest.version, 1);
    assert!(package.unread.is_empty(), "{:?}", package.unread);
    assert!(package.unknown_parts.is_empty());

    let drawing = &package.drawing;
    assert_eq!(drawing.molecule.atoms.len(), 4);
    assert_eq!(drawing.molecule.bonds.len(), 3);
    assert_eq!(drawing.extended, Extended::Used);

    let model3d = package.model3d.as_ref().expect("the 3D model");
    assert_eq!(model3d.model.force_field, ForceField::Uff);
    assert_eq!(model3d.model.atoms.len(), 14);
    assert_eq!(model3d.model.bonds.len(), 13);
    assert!(model3d.model.energy.is_finite());
    assert_eq!(
        model3d.constraints,
        [Constraint::Torsion([0, 1, 2, 3], 180.0)]
    );
    assert_eq!(model3d.torsion_terms.len(), 1);
    assert_eq!(model3d.torsion_terms[0].atoms, [0, 1, 2, 3]);
    assert_eq!(model3d.torsion_terms[0].periodicity, 3);
    let segments = &model3d.segments.clone();
    assert_eq!(segments.list.len(), 1);
    let segment = &segments.list[0];
    assert_eq!(
        (segment.name.as_str(), segment.number, segment.chain),
        ("END", 1, 'B')
    );
    assert_eq!(segment.color, SegmentColor::Carbon);
    assert_eq!(segment.rgb, [200, 40, 40]);
    assert_eq!(segment.style, SegmentStyle::Spheres);
    assert_eq!((segment.scale, segment.opacity), (1.5, 0.75));
    assert!(segment.visible);
    assert_eq!(segments.atoms_of(segment.id)[..2], [0, 1]);

    let conformers = package.conformers.as_ref().expect("the conformer search");
    assert!(!conformers.conformers.is_empty());
    assert_eq!(conformers.settings.force_field, ForceField::Uff);
    assert_eq!(conformers.settings.starts, 3);
    assert!(!conformers.cancelled);

    let scan = package.scan.as_ref().expect("the scan");
    assert!(scan.scan.relaxed);
    assert_eq!(scan.scan.energies.len(), 3);
    assert!(scan.scan.energies.iter().all(Option::is_some));
    assert_eq!(scan.structures.len(), 3);

    assert_is_the_design(&package.assembly);
    assert_eq!(package.view.map(|v| v.mode), Some(ViewMode::ThreeD));

    // As the app opens it: a document with all of it, unchanged.
    let doc = Document::from_package(&Config::default(), &path, package);
    assert!(!doc.is_dirty());
    assert_eq!(doc.view, ViewMode::ThreeD);
    assert_eq!(doc.three_d.model().map(|m| m.atoms.len()), Some(14));
    assert_eq!(&doc.three_d.edit.segments, segments);
    assert!(
        doc.conformers.is_some(),
        "the search, as its window shows it"
    );
    assert!(doc.scan.is_some(), "the scan, as its window shows it");
    assert_eq!(doc.assembly.design.steps.len(), 4);
}

/// The assembly file of 1.0 (`.odasm` version 4) opens to the same design.
#[test]
fn an_assembly_of_1_0_opens() {
    let design = open_draw_chemistry::assembly::file::open(&fixture("assembly.odasm")).unwrap();
    assert_is_the_design(&design);
    let package = package::load(&fixture("document.odchem")).unwrap();
    assert_eq!(design, package.assembly);
}

/// The CDXML and CDX files 1.0 wrote carry its extended data, and opening them uses it: the
/// fingerprint still matches, so what a ChemDraw file cannot say comes back (the name, a
/// label's font, colours with alpha).
#[test]
fn chemdraw_files_of_1_0_open_with_their_extended_data() {
    for format in Format::CHEMDRAW {
        let path = fixture(&format!("tagged.{}", format.extension()));
        let loaded = io::load(&path).unwrap();
        assert_eq!(loaded.extended, Extended::Used, "{path:?}");
        assert_eq!(loaded.note(), "", "{path:?}");
        let mol = &loaded.molecule;
        assert_eq!(mol.name, "compat fixture, 日本語", "{path:?}");
        assert_eq!(mol.atoms.len(), 4, "{path:?}");
        assert_eq!(mol.bonds.len(), 3, "{path:?}");
        assert!(
            mol.atoms
                .iter()
                .any(|a| a.element == "{@Times New Roman,12:OMe}"),
            "{path:?}"
        );
        assert!(
            mol.atoms.iter().any(|a| a.color == Some([200, 0, 0, 96])),
            "{path:?}"
        );
        let text = mol
            .objects
            .iter()
            .find_map(|o| o.as_text())
            .expect("the text");
        assert_eq!(text.color, Some([0, 0, 255, 40]), "{path:?}");
        assert_eq!(
            mol.objects
                .iter()
                .filter(|o| o.as_arrow().is_some())
                .count(),
            1,
            "{path:?}"
        );
        assert_eq!(loaded.other_objects, 0, "{path:?}");
    }
}
