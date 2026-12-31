//! An ion or a complex keeps its formal charges and dative bonds from the 3D model through a
//! monomer and the assembly built of it, to its energies and its files.

use super::build::{Built, build};
use super::export::export;
use super::model::{Component, Design, Instance};
use crate::document::Document;
use crate::io::package::{self, part};
use crate::scan::energy;
use crate::three_d::StructureFormat;
use crate::three_d::read::read;
use crate::three_d::{self, ForceField, Job, Model3d, Solvation};

const SODIUM_ACETATE: &str = include_str!("../../tests/data/optimize/sodium_acetate_uff.mol");

/// [Ag(NH3)2]+, each nitrogen giving its lone pair to the silver.
const DIAMMINESILVER: &str = "\n  test\n\n  9  8  0  0  0  0  0  0  0  0999 V2000
    0.0000    0.0000    0.0000 Ag  0  0  0  0  0  0  0  0  0  0  0  0
    2.1500    0.0000    0.0000 N   0  0  0  0  0  0  0  0  0  0  0  0
   -2.1500    0.0000    0.0000 N   0  0  0  0  0  0  0  0  0  0  0  0
    2.5000    0.9500    0.0000 H   0  0  0  0  0  0  0  0  0  0  0  0
    2.5000   -0.4750    0.8230 H   0  0  0  0  0  0  0  0  0  0  0  0
    2.5000   -0.4750   -0.8230 H   0  0  0  0  0  0  0  0  0  0  0  0
   -2.5000    0.9500    0.0000 H   0  0  0  0  0  0  0  0  0  0  0  0
   -2.5000   -0.4750    0.8230 H   0  0  0  0  0  0  0  0  0  0  0  0
   -2.5000   -0.4750   -0.8230 H   0  0  0  0  0  0  0  0  0  0  0  0
  2  1  9  0
  3  1  9  0
  2  4  1  0
  2  5  1  0
  2  6  1  0
  3  7  1  0
  3  8  1  0
  3  9  1  0
M  CHG  1   1   1
M  END
";

const AMMONIUM: &str = "\n  test\n\n  5  4  0  0  0  0  0  0  0  0999 V2000
    0.0000    0.0000    0.0000 N   0  0  0  0  0  0  0  0  0  0  0  0
    0.5900    0.5900    0.5900 H   0  0  0  0  0  0  0  0  0  0  0  0
   -0.5900   -0.5900    0.5900 H   0  0  0  0  0  0  0  0  0  0  0  0
   -0.5900    0.5900   -0.5900 H   0  0  0  0  0  0  0  0  0  0  0  0
    0.5900   -0.5900   -0.5900 H   0  0  0  0  0  0  0  0  0  0  0  0
  1  2  1  0
  1  3  1  0
  1  4  1  0
  1  5  1  0
M  CHG  1   1   1
M  END
";

fn model(molfile: &str) -> Model3d {
    three_d::model_from_molfile(molfile, ForceField::Uff)
}

/// `copies` of `model` as it is, 20 Å apart: the base monomer, and the others placed by hand.
fn assembled(model: &Model3d, copies: usize) -> (Built, Design) {
    let mut design = Design::default();
    design.components.push(Component::from_model("ion", model));
    design.manual = (1..copies)
        .map(|i| Instance {
            transform: super::math::Rigid::translation([20.0 * i as f64, 0.0, 0.0]),
            component: 0,
        })
        .collect();
    (build(&design, 1).unwrap(), design)
}

fn charges(model: &Model3d) -> Vec<i8> {
    model.atoms.iter().map(|a| a.charge).collect()
}

/// What the force fields read of an assembly is what they read of the model: the same charges
/// and dative bonds, and no hydrogen filled in for a charge missing. In V2000 and in V3000.
#[test]
fn an_assembly_is_computed_with_the_model_s_charges_and_dative_bonds() {
    for text in [SODIUM_ACETATE, DIAMMINESILVER, AMMONIUM] {
        let model = model(text);
        assert!(charges(&model).iter().any(|&q| q != 0));
        let of_model = model.structure().unwrap();
        for copies in [1, 250] {
            let (built, _) = assembled(&model, copies);
            let assembly = three_d::structure(&built.atoms, &built.bonds).unwrap();
            let text = three_d::molblock(&assembly, &assembly.coords);
            assert_eq!(text.contains("V3000"), copies > 1);
            for mol in [three_d::read_molfile(&text).unwrap(), assembly] {
                let n = model.atoms.len();
                assert_eq!(mol.num_atoms(), copies * n);
                assert!(!mol.has_hidden_hydrogens());
                for (i, atom) in mol.atoms().iter().enumerate() {
                    assert_eq!(atom.formal_charge, of_model.atom(i % n).formal_charge);
                }
                for (i, bond) in mol.bonds().iter().enumerate() {
                    let same = of_model.bond(i % of_model.num_bonds());
                    assert_eq!(bond.order, same.order);
                    assert_eq!((bond.begin % n, bond.end % n), (same.begin, same.end));
                }
            }
        }
    }
}

#[test]
fn an_assembly_of_one_ion_pair_has_the_model_s_energy() {
    let model = model(SODIUM_ACETATE);
    let vacuum = Solvation::default();
    let (built, _) = assembled(&model, 1);
    for force_field in [ForceField::Mmff94, ForceField::Uff] {
        let alone = three_d::energy(&model, force_field, vacuum).unwrap();
        let assembly = energy::single_point(&built.atoms, &built.bonds, force_field, vacuum);
        assert!(
            (alone - assembly).abs() < 1e-3,
            "{force_field}: {alone} {assembly}"
        );
    }
}

/// The new model a soft-core build of an assembly makes has the charges too.
#[test]
fn a_soft_core_build_of_an_assembly_keeps_the_charges() {
    let model = model(SODIUM_ACETATE);
    let (built, _) = assembled(&model, 2);
    let mut run =
        crate::softcore::Run::start_assembly(&built, ForceField::Uff, Solvation::default())
            .unwrap();
    let crate::softcore::Outcome::Built(done) = run.wait() else {
        panic!("not built");
    };
    assert_eq!(charges(&done), charges(&model).repeat(2));
    assert!(done.molfile().contains("M  CHG"));
}

/// An assembly's PDB and MOL2 files read back with the charges.
#[test]
fn exported_ions_read_back_charged() {
    for text in [SODIUM_ACETATE, AMMONIUM] {
        let model = model(text);
        let (built, design) = assembled(&model, 1);
        for (export_as, read_as) in [
            (StructureFormat::Pdb, StructureFormat::Pdb),
            (StructureFormat::Mol2, StructureFormat::Mol2),
        ] {
            let text = export(export_as, &built, &design, "ion").unwrap();
            let back = read(read_as, &text).unwrap().model.unwrap();
            assert_eq!(charges(&back), charges(&model), "{text}");
        }
    }
    let (built, design) = assembled(&model(AMMONIUM), 1);
    let pdb = export(StructureFormat::Pdb, &built, &design, "ion").unwrap();
    let atoms: Vec<&str> = pdb.lines().filter(|l| l.starts_with("HETATM")).collect();
    assert_eq!(&atoms[0][76..], " N1+");
    assert_eq!(&atoms[1][76..], " H");
}

/// Take every `charge` and `dative` out of `value`, as a version that did not keep them wrote it.
fn without_ions(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            map.remove("charge");
            map.remove("dative");
            map.values_mut().for_each(without_ions);
        }
        serde_json::Value::Array(list) => list.iter_mut().for_each(without_ions),
        _ => {}
    }
}

/// A package of a version that kept the charges and dative bonds only in the model's molfile
/// opens with them in the model and in the monomer that follows it, and with nothing to save.
#[test]
fn an_earlier_version_s_package_gets_them_from_the_molfile() {
    for text in [SODIUM_ACETATE, DIAMMINESILVER] {
        let model = model(text);
        let (_, mut design) = assembled(&model, 1);
        design.components[0].from_document_model = true;
        let drawing = chembuider_rs::Molecule::default();
        let saving = package::Saving {
            molecule: &drawing,
            original: None,
            assembly: Some(&design),
            view: None,
            model3d: Job::with_model(model.clone(), &drawing).to_saved().0,
            conformers: None,
            dimers: None,
            scan: None,
            unknown_parts: &[],
        };
        let new = package::encode(&saving).unwrap();
        let mut reader = package::Reader::new(new).unwrap();
        let mut writer = package::Writer::new();
        for name in [
            part::DRAWING,
            part::ASSEMBLY,
            part::MODEL3D,
            part::MODEL3D_META,
        ] {
            let mut bytes = reader.part(name).unwrap().unwrap();
            if [part::ASSEMBLY, part::MODEL3D_META].contains(&name) {
                let mut json = serde_json::from_slice(&bytes).unwrap();
                without_ions(&mut json);
                bytes = serde_json::to_vec(&json).unwrap();
            }
            writer.add(name, bytes);
        }
        let old = package::decode(&writer.finish().unwrap()).unwrap();
        assert_eq!(old.model3d.as_ref().unwrap().model.atoms, model.atoms);
        assert_eq!(old.model3d.as_ref().unwrap().model.bonds, model.bonds);
        assert_eq!(old.assembly, design);
        let mut doc = Document::from_package(
            &chembuider_rs::Config::default(),
            std::path::Path::new("old.odchem"),
            old,
        );
        assert!(doc.follow_3d_model().is_none());
        assert!(!doc.is_dirty());
    }
}

/// A neutral molecule's atoms and bonds are written as before charges were kept there.
#[test]
fn a_neutral_atom_and_a_plain_bond_are_written_as_before() {
    let model = model(SODIUM_ACETATE);
    let carbon = serde_json::to_value(&model.atoms[1]).unwrap();
    assert_eq!(carbon.as_object().unwrap().len(), 2, "{carbon}");
    let bond = serde_json::to_value(model.bonds[0]).unwrap();
    assert_eq!(bond.as_object().unwrap().len(), 3, "{bond}");
}
