//! A user's own fragment has a formula and a weight as soon as it is saved. The groups labels are read
//! with are the process's, so this is a test binary of its own.

use chembuider_rs::reaction::MolecularFormula;
use open_draw_chemistry::fragments::{FragmentStore, install_formula_groups};

/// The formula and the weight of `label` on a carbon.
fn read(label: &str) -> (String, Option<String>) {
    let mut mol = chembuider_rs::Molecule::default();
    let c = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
    let x = mol.add_atom(label.to_owned(), [1.5, 0.0], 0);
    mol.add_bond(c, x, chembuider_rs::BondOrder::Single);
    let formula = MolecularFormula::of(&mol);
    let weight = formula.weight().map(|w| format!("{w:.2}"));
    (formula.plain(), weight)
}

/// `POC` spells elements, and holds an abbreviation, a fragment with labels in it and a ligand that
/// is only a formula.
#[test]
fn a_saved_fragment_counts_at_once_as_its_structure() {
    let dir = tempfile::tempdir().unwrap();
    let store = FragmentStore::at(dir.path());
    install_formula_groups(&store.fragments());
    assert_eq!(read("POC").0, "C2H3OP");

    let mut own = store
        .fragments()
        .into_iter()
        .find(|f| f.name == "TDP")
        .unwrap();
    own.name = "POC".to_owned();
    for (atom, label) in own.atoms[6..].iter_mut().zip(["TDP", "OMe", "Pd(dppf)Cl"]) {
        atom.element = label.to_owned();
    }
    store.save(&own).unwrap();
    install_formula_groups(&store.fragments());
    // CH3, the ring C6H2, C42H77O3, CH3O and C34H28ClFeP2Pd.
    let whole = ("C84H113ClFeO4P2Pd", "1446.49");
    let whole = (whole.0.to_owned(), Some(whole.1.to_owned()));
    assert_eq!(read("POC"), whole);

    store.rename("POC", "Dend 3").unwrap();
    install_formula_groups(&store.fragments());
    assert_eq!(read("Dend 3"), whole);

    // With something in it that stands for nothing it has no weight, and is not read as elements.
    own.atoms[7].element = "R".to_owned();
    store.save(&own).unwrap();
    install_formula_groups(&store.fragments());
    assert_eq!(read("POC").1, None);

    store.delete("POC").unwrap();
    install_formula_groups(&store.fragments());
    assert_eq!(read("POC").0, "C2H3OP");
}
