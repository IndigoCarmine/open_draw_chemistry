//! Labels that are written formulas — salts (`K2CO3`, `KHF2`) and complexes written with ligand
//! abbreviations (`PdCl2(amphos)2`): Expand draws nothing for them, but they have a formula and
//! a molecular weight, so the reaction table computes with them.
//!
//! Every test installs the same groups (the app's, with no user fragments), so they can run in
//! parallel although the groups are process-wide.

use chembuider_rs::Config;
use chembuider_rs::molecule::PageObject;
use chembuider_rs::molecule::page::ArrowKind;
use chembuider_rs::molecule::reaction_table::TableState;
use chembuider_rs::reaction::model::Mass;
use chembuider_rs::reaction::{LabelFormulaError, MolecularFormula};
use open_draw_chemistry::document::Document;
use open_draw_chemistry::fragments::{self, FragmentStore};

const SCREEN: egui::Rect = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(800.0, 600.0));

/// The app's config with no user fragments, its formula groups installed.
fn app_config() -> Config {
    let dir = std::env::temp_dir().join("odc-formula-labels-no-such-dir");
    let config = Config {
        fragments: FragmentStore::at(dir).fragments(),
        ..Config::embedded()
    };
    fragments::install_formula_groups(&config.fragments);
    config
}

/// The formula of a lone atom labelled `label`.
fn formula(label: &str) -> MolecularFormula {
    let mut mol = chembuider_rs::Molecule::default();
    mol.add_atom(label.to_owned(), [0.0, 0.0], 0);
    MolecularFormula::of(&mol)
}

fn weight(label: &str) -> String {
    match formula(label).weight() {
        Some(w) => format!("{w:.2}"),
        None => "none".to_owned(),
    }
}

/// `label` on a lone atom after `x` is pressed on it: the atoms then drawn, and the label the
/// editor reports as not expanded.
fn expand(config: &Config, label: &str) -> (usize, Option<String>) {
    let mut doc = Document::new(config, 1);
    let atom = doc
        .editor
        .molecule
        .add_atom(label.to_owned(), [0.0, 0.0], 0);
    doc.editor.hotspot_atom = Some(atom);
    let ctx = egui::Context::default();
    let mut frame = |events: Vec<egui::Event>| {
        let raw = egui::RawInput {
            screen_rect: Some(SCREEN),
            events,
            focused: true,
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                doc.show(ui);
            });
        });
        output.textures_delta.clear();
    };
    let key = |pressed| egui::Event::Key {
        key: egui::Key::X,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Default::default(),
    };
    frame(Vec::new());
    frame(vec![
        key(true),
        egui::Event::Text("x".to_owned()),
        key(false),
    ]);
    frame(Vec::new());
    (
        doc.editor.molecule.atoms.len(),
        doc.editor.unexpanded_label.clone(),
    )
}

/// Salts and simple inorganic formulas: the composition (Hill order) and the weight. The
/// weights are computed by hand from the standard atomic weights.
#[test]
fn inorganic_formula_labels_have_their_composition_and_weight() {
    app_config();
    for (label, plain, mw) in [
        ("K2CO3", "CK2O3", "138.20"),
        ("KHF2", "F2HK", "78.10"),
        ("NaH", "HNa", "24.00"),
        ("NaOH", "HNaO", "40.00"),
        ("KOH", "HKO", "56.11"),
        ("LiAlH4", "AlH4Li", "37.95"),
        ("NaBH4", "BH4Na", "37.83"),
        ("Cs2CO3", "CCs2O3", "325.83"),
        ("K3PO4", "K3O4P", "212.26"),
        ("Na2SO4", "Na2O4S", "142.04"),
        ("MgSO4", "MgO4S", "120.36"),
        ("NaHCO3", "CHNaO3", "84.01"),
        ("NH4Cl", "ClH4N", "53.49"),
        ("CuI", "CuI", "190.45"),
        ("H2O", "H2O", "18.02"),
        ("HCl", "ClH", "36.46"),
        ("K_2CO_3", "CK2O3", "138.20"),
        ("CuSO4\u{b7}5H2O", "CuH10O9S", "249.68"),
    ] {
        assert_eq!(formula(label).plain(), plain, "{label}");
        assert_eq!(weight(label), mw, "{label}");
    }
}

/// Complexes written with ligand and group abbreviations, in any order, with nested
/// parentheses, square brackets and an adduct dot.
#[test]
fn complex_labels_have_their_composition_and_weight() {
    app_config();
    for (label, plain, mw) in [
        ("Pd(OAc)2", "C4H6O4Pd", "224.51"),
        ("PdCl2(amphos)2", "C32H56Cl2N2P2Pd", "708.08"),
        ("Pd(dppf)Cl2", "C34H28Cl2FeP2Pd", "731.71"),
        ("[(TMEDA)Zn(OH)(OTf)]3", "C21H51F9N6O12S3Zn3", "1042.97"),
        ("Pd(PPh3)4", "C72H60P4Pd", "1155.59"),
        ("Pd2(dba)3", "C51H42O3Pd2", "915.73"),
        ("Ni(cod)2", "C16H24Ni", "275.06"),
        ("[Ir(cod)Cl]2", "C16H24Cl2Ir2", "671.71"),
        ("RuCl2(PPh3)3", "C54H45Cl2P3Ru", "958.85"),
        ("Cu(OTf)2", "C2CuF6O6S2", "361.67"),
        ("Pd(dppf)Cl2\u{b7}CH2Cl2", "C35H30Cl4FeP2Pd", "816.64"),
        ("Pd(PCy3)2", "C36H66P2Pd", "667.29"),
        ("Pd(P(tBu)3)2", "C24H54P2Pd", "511.06"),
        ("Cp2ZrCl2", "C10H10Cl2Zr", "292.31"),
        ("[Cp*RhCl2]2", "C20H30Cl4Rh2", "618.08"),
        ("B2pin2", "C12H24B2O4", "253.94"),
        ("ZnCl2(THF)2", "C8H16Cl2O2Zn", "280.49"),
        ("Pd(MeCN)2Cl2", "C4H6Cl2N2Pd", "259.43"),
        ("AcCl", "C2H3ClO", "78.50"),
        // Other spellings the groups list.
        ("PdCl2(AmPhos)2", "C32H56Cl2N2P2Pd", "708.08"),
        ("Ni(COD)2", "C16H24Ni", "275.06"),
        ("Pd(DPPF)Cl2", "C34H28Cl2FeP2Pd", "731.71"),
        ("ZnCl2(thf)2", "C8H16Cl2O2Zn", "280.49"),
        ("NiBr2(dme)", "C4H10Br2NiO2", "308.62"),
        // Brackets of any kind, nested to any depth.
        ("((tmeda)Zn(OH)(OTf))3", "C21H51F9N6O12S3Zn3", "1042.97"),
        ("((TMEDA)Zn(OH)(OTf))3", "C21H51F9N6O12S3Zn3", "1042.97"),
        ("[(tmeda)Zn(OH)(OTf)]3", "C21H51F9N6O12S3Zn3", "1042.97"),
        ("{[(tmeda)Zn(OH)(OTf)]}3", "C21H51F9N6O12S3Zn3", "1042.97"),
        ("((tmeda)Zn(OH)(OTf))_3", "C21H51F9N6O12S3Zn3", "1042.97"),
        ("(Pd(dppf)Cl2)2", "C68H56Cl4Fe2P4Pd2", "1463.42"),
        ("((cod)IrCl)2", "C16H24Cl2Ir2", "671.71"),
        // Full-width brackets and digits, as an input method types them.
        (
            "\u{ff08}\u{ff08}tmeda\u{ff09}Zn\u{ff08}OH\u{ff09}\u{ff08}OTf\u{ff09}\u{ff09}\u{ff13}",
            "C21H51F9N6O12S3Zn3",
            "1042.97",
        ),
        (
            "\u{ff3b}Ir\u{ff08}cod\u{ff09}Cl\u{ff3d}\u{ff12}",
            "C16H24Cl2Ir2",
            "671.71",
        ),
    ] {
        assert_eq!(formula(label).plain(), plain, "{label}");
        assert_eq!(weight(label), mw, "{label}");
    }
}

/// An abbreviation is never taken for element symbols or the other way round, and case is
/// part of a name: only the spellings a group lists are read.
#[test]
fn abbreviations_and_elements_are_told_apart() {
    app_config();
    // Not listed spellings: no group, so no weight, and the status bar names them.
    for (label, unknown) in [
        ("Ni(Cod)2", "Cod"),
        ("Pd(Dppf)Cl2", "Dppf"),
        ("ZnCl2(Thf)2", "Thf"),
        ("((Tmeda)Zn(OH)(OTf))3", "Tmeda"),
        ("Pd(PHEN)Cl2", "PHEN"),
    ] {
        assert_eq!(weight(label), "none", "{label}");
        assert_eq!(
            MolecularFormula::of_label(label),
            Err(LabelFormulaError::UnknownGroup(unknown.to_owned())),
            "{label}"
        );
    }
    assert_eq!(weight("Cod"), "none");
    assert_eq!(weight("boc"), "none");
    // Cobalt and carbon monoxide, never `cod`.
    assert_eq!(formula("Co").plain(), "Co");
    assert_eq!(formula("CO").plain(), "CO");
    // `COD` is cyclooctadiene where it stands alone, and its letters inside a longer formula.
    assert_eq!(formula("COD").plain(), "C8H12");
    assert_eq!(formula("[Rh(COD)Cl]2").plain(), "C16H24Cl2Rh2");
    assert_eq!(formula("CH3COD").plain(), "C2H3DO");
    assert_eq!(formula("DBU").plain(), "C9H16N2");
    // Cobalt stays cobalt next to `cod`, and carbonyl stays C and O.
    assert_eq!(formula("CoCl2").plain(), "Cl2Co");
    assert_eq!(formula("Co(cod)2").plain(), "C16H24Co");
    assert_eq!(formula("Co2(CO)8").plain(), "C8Co2O8");
    assert_eq!(formula("Fe(CO)5").plain(), "C5FeO5");
    // A fragment's name in another case is not read into a formula of elements.
    assert_eq!(formula("BN").plain(), "BN");
    assert_eq!(formula("PH3").plain(), "H3P");
    // `iPr` (isopropyl) and `IPr` (the carbene) differ only in case.
    assert_eq!(formula("Ti(OiPr)4").plain(), "C12H28O4Ti");
    assert_eq!(formula("Pd(IPr)Cl2").plain(), "C27H36Cl2N2Pd");
    assert_eq!(formula("IPrCuCl").plain(), "C27H36ClCuN2");
}

/// A group that is not known leaves the label without a weight — never a partial one — and
/// is named: `TEMDA` is not `TMEDA`.
#[test]
fn an_unknown_group_gives_no_weight_and_is_named() {
    app_config();
    let label = "[(TEMDA)Zn(OH)(OTf)]3";
    assert_eq!(weight(label), "none");
    assert_eq!(formula(label).unknown_elements(), ["TEMDA"]);
    assert_eq!(
        MolecularFormula::of_label(label),
        Err(LabelFormulaError::UnknownGroup("TEMDA".to_owned()))
    );
    let _lang = open_draw_chemistry::i18n::ScopedLanguage::new(open_draw_chemistry::i18n::Lang::En);
    let message = fragments::not_expanded_message(label);
    assert!(message.contains("Unknown group “TEMDA”"), "{message}");
    assert_eq!(weight("Pd(xyzphos)Cl2"), "none");
    assert_eq!(weight("Qq"), "none");
}

/// Brackets that do not match: no formula, no weight — never that of the part that reads —
/// and the status bar says it is the brackets.
#[test]
fn unbalanced_brackets_give_no_weight_and_are_reported() {
    app_config();
    let _lang = open_draw_chemistry::i18n::ScopedLanguage::new(open_draw_chemistry::i18n::Lang::En);
    for label in [
        "((tmeda)Zn(OH)(OTf)3",
        "(tmeda)Zn(OH)(OTf))3",
        "[(tmeda)Zn(OH)(OTf))3",
        "Pd(dppf",
        "\u{ff08}\u{ff08}tmeda\u{ff09}Zn\u{ff08}OH\u{ff09}\u{ff08}OTf\u{ff09}\u{ff13}",
    ] {
        assert_eq!(weight(label), "none", "{label}");
        assert_eq!(formula(label).unknown_elements(), [label], "{label}");
        assert_eq!(
            MolecularFormula::of_label(label),
            Err(LabelFormulaError::UnbalancedBrackets),
            "{label}"
        );
        let message = fragments::not_expanded_message(label);
        assert!(message.contains("brackets"), "{label}: {message}");
    }
}

/// Expand draws no structure for a salt or a complex: the label stays, and the status bar says
/// it is a formula, with its composition and weight. Labels that expand still do.
#[test]
fn expand_keeps_formula_labels_and_says_so() {
    let config = app_config();
    let _lang = open_draw_chemistry::i18n::ScopedLanguage::new(open_draw_chemistry::i18n::Lang::En);
    for (label, says) in [
        ("K2CO3", "is a formula (CK2O3, 138.20 g/mol)"),
        ("KHF2", "is a formula (F2HK, 78.10 g/mol)"),
        ("Cs2CO3", "is a formula (CCs2O3, 325.83 g/mol)"),
        ("H2O", "is a formula (H2O, 18.02 g/mol)"),
        ("AcCl", "is a formula (C2H3ClO, 78.50 g/mol)"),
        (
            "PdCl2(amphos)2",
            "is a formula (C32H56Cl2N2P2Pd, 708.08 g/mol)",
        ),
        (
            "Pd(dppf)Cl2",
            "is a formula (C34H28Cl2FeP2Pd, 731.71 g/mol)",
        ),
        (
            "[(TMEDA)Zn(OH)(OTf)]3",
            "is a formula (C21H51F9N6O12S3Zn3, 1042.97 g/mol)",
        ),
        (
            "((tmeda)Zn(OH)(OTf))3",
            "is a formula (C21H51F9N6O12S3Zn3, 1042.97 g/mol)",
        ),
        (
            "\u{ff08}\u{ff08}tmeda\u{ff09}Zn\u{ff08}OH\u{ff09}\u{ff08}OTf\u{ff09}\u{ff09}\u{ff13}",
            "is a formula (C21H51F9N6O12S3Zn3, 1042.97 g/mol)",
        ),
        ("Qq", "No structure for the label “Qq”"),
    ] {
        let (atoms, unexpanded) = expand(&config, label);
        assert_eq!(atoms, 1, "{label} is not drawn");
        assert_eq!(unexpanded.as_deref(), Some(label), "{label} is reported");
        let message = fragments::not_expanded_message(label);
        assert!(message.contains(says), "{label}: {message}");
    }
    // What expanded before still does.
    for (label, atoms) in [("CN", 2), ("CHO", 2), ("COOH", 3), ("NHBoc", 8), ("tBu", 4)] {
        assert_eq!(expand(&config, label), (atoms, None), "{label}");
    }
}

/// Every formula-only group: its name can be written in a formula, is no element's, and its
/// formula weighs what was computed for it independently (from the structure named in the
/// file's `note`, with the standard atomic weights).
#[test]
fn the_formula_groups_are_valid_and_weigh_what_they_should() {
    let expected = [
        ("amphos", "C16H28NP", "265.38"),
        ("dppm", "C25H22P2", "384.40"),
        ("dppe", "C26H24P2", "398.43"),
        ("dppp", "C27H26P2", "412.45"),
        ("dppb", "C28H28P2", "426.48"),
        ("dppf", "C34H28FeP2", "554.39"),
        ("BINAP", "C44H32P2", "622.69"),
        ("Xantphos", "C39H32OP2", "578.63"),
        ("XPhos", "C33H49P", "476.73"),
        ("SPhos", "C26H35O2P", "410.54"),
        ("RuPhos", "C30H43O2P", "466.65"),
        ("dba", "C17H14O", "234.30"),
        ("cod", "C8H12", "108.18"),
        ("coe", "C8H14", "110.20"),
        ("nbd", "C7H8", "92.14"),
        ("Cp", "C5H5", "65.09"),
        ("Cp*", "C10H15", "135.23"),
        ("acac", "C5H7O2", "99.11"),
        ("pin", "C6H12O2", "116.16"),
        ("TMEDA", "C6H16N2", "116.21"),
        ("py", "C5H5N", "79.10"),
        ("bpy", "C10H8N2", "156.19"),
        ("dtbpy", "C18H24N2", "268.40"),
        ("phen", "C12H8N2", "180.21"),
        ("DMAP", "C7H10N2", "122.17"),
        ("DBU", "C9H16N2", "152.24"),
        ("DABCO", "C6H12N2", "112.18"),
        ("HMDS", "C6H18NSi2", "160.39"),
        ("thf", "C4H8O", "72.11"),
        ("dmf", "C3H7NO", "73.09"),
        ("DMSO", "C2H6OS", "78.13"),
        ("DME", "C4H10O2", "90.12"),
        ("IPr", "C27H36N2", "388.60"),
        ("IMes", "C21H24N2", "304.44"),
    ];
    let groups = fragments::formula_only_groups();
    let names: Vec<&str> = groups.iter().map(|g| g.name.as_str()).collect();
    let listed: Vec<&str> = expected.iter().map(|e| e.0).collect();
    assert_eq!(
        names, listed,
        "every entry of the file reads and is checked here"
    );
    // Every spelling (name or alias) is one group's only, no element's symbol and no fragment's
    // name or spelling; those that read as element symbols are the ones known to.
    let config = app_config();
    let fragment_spellings: std::collections::BTreeSet<String> =
        chembuider_rs::reaction::fragment_groups(&config.fragments)
            .into_iter()
            .flat_map(|g| std::iter::once(g.name).chain(g.aliases))
            .chain(config.fragments.iter().map(|d| d.name.clone()))
            .collect();
    let mut spellings = std::collections::BTreeSet::new();
    let mut spell_elements = Vec::new();
    for (group, (name, plain, mw)) in groups.iter().zip(expected) {
        assert_eq!(group.formula.plain(), plain, "{name}");
        assert_eq!(
            format!("{:.2}", group.formula.weight().unwrap()),
            mw,
            "{name}"
        );
        for spelling in std::iter::once(&group.name).chain(&group.aliases) {
            assert!(
                spellings.insert(spelling.clone()),
                "{spelling} is listed twice"
            );
            assert!(
                chembuider_rs::molecule::elements::atomic_number(spelling).is_none(),
                "{spelling} is an element"
            );
            assert!(
                !fragment_spellings.contains(spelling),
                "{spelling} is a fragment"
            );
            // (`Pr` in a label is propyl, so `IPr` is not iodine and praseodymium.)
            if MolecularFormula::parse(spelling).is_some() && !spelling.contains("Pr") {
                spell_elements.push(spelling.as_str());
            }
            // Alone and in brackets, the spelling is the group.
            assert_eq!(formula(spelling).plain(), plain, "{spelling}");
            assert_eq!(
                formula(&format!("Pd({spelling})Cl2")).weight(),
                formula(&format!("Pd({name})Cl2")).weight(),
                "{spelling}"
            );
        }
    }
    spell_elements.sort_unstable();
    assert_eq!(
        spell_elements,
        ["COD", "DBU", "DPPB", "DPPF", "DPPP", "NBD"],
        "spellings that also read as element symbols: groups only where they stand alone"
    );
    // A fragment the app lists is found under its own name, not shadowed by a group.
    assert_eq!(formula("THF").plain(), "C4H8O");
    assert_eq!(formula("DMF").plain(), "C3H7NO");
    assert_eq!(formula("DCM").plain(), "CH2Cl2");
    assert_eq!(formula("Tol").plain(), "C7H7");
}

/// The reaction table (equivalents, moles, masses) computes with a catalyst that is only a
/// label over the arrow.
#[test]
fn the_reaction_table_uses_the_weight_of_a_complex_label() {
    let config = app_config();
    let mut doc = Document::new(&config, 1);
    let mol = &mut doc.editor.molecule;
    // Bromobenzene's stand-in: bromoethane, 108.97 g/mol.
    let c1 = mol.add_atom("C".to_owned(), [0.0, 0.0], 0);
    let c2 = mol.add_atom("C".to_owned(), [1.5, 0.0], 0);
    let br = mol.add_atom("Br".to_owned(), [3.0, 0.0], 0);
    mol.add_bond(c1, c2, chembuider_rs::BondOrder::Single);
    mol.add_bond(c2, br, chembuider_rs::BondOrder::Single);
    mol.add_arrow([5.0, 0.0], [11.0, 0.0], ArrowKind::Reaction);
    mol.add_atom("PdCl2(amphos)2".to_owned(), [7.0, -1.0], 0);
    mol.add_atom("K2CO3".to_owned(), [9.0, -1.0], 0);
    let p1 = mol.add_atom("C".to_owned(), [13.0, 0.0], 0);
    let p2 = mol.add_atom("C".to_owned(), [14.5, 0.0], 0);
    mol.add_bond(p1, p2, chembuider_rs::BondOrder::Single);

    let id = doc
        .editor
        .insert_reaction_table()
        .expect("a table is added");
    let Some(PageObject::Table(table)) = doc.editor.molecule.object_by_id(id) else {
        panic!("the object added is a table");
    };
    let mut state = TableState::of(&doc.editor.molecule, table);
    assert_eq!(
        state.formulas().0,
        ["C2H5Br", "C32H56Cl2N2P2Pd", "CK2O3"],
        "substrate, catalyst, base"
    );
    // 10 mmol of substrate, 2 mol% of catalyst, 2 equivalents of base.
    state.analysis.reactants[0].limiting = true;
    state.analysis.reactants[0].sample_mass = Some(Mass::grams(1.0897));
    state.analysis.reactants[1].equivalents = Some(0.02);
    state.analysis.reactants[2].equivalents = Some(2.0);
    let result = state.analysis.compute();
    let grams = |i: usize| result.reactants[i].mass.expect("a mass").value;
    assert_eq!(format!("{:.2}", result.reactants[1].mw.unwrap()), "708.08");
    assert!(
        (grams(1) - 0.02 * 0.01 * 708.08).abs() < 1e-4,
        "{}",
        grams(1)
    );
    assert!(
        (grams(2) - 2.0 * 0.01 * 138.20).abs() < 1e-3,
        "{}",
        grams(2)
    );
}

/// The text at an arrow is read more strictly than a label, whatever groups and fragments the app has: a
/// ligand is whole there, and what can be read in two ways has no formula.
#[test]
fn text_at_an_arrow_has_no_doubtful_formula() {
    use chembuider_rs::reaction::conditions::read_conditions;
    app_config();
    let read = |text: &str| -> Vec<String> {
        let weight = |f: &MolecularFormula| f.weight().map(|w| format!("{w:.2}"));
        let of = |r: &chembuider_rs::reaction::conditions::WrittenReagent| {
            r.formula.as_ref().and_then(weight).unwrap_or_default()
        };
        read_conditions(text).iter().map(of).collect()
    };
    for (text, weights) in [
        // The fragment THF is a hydrogen short.
        ("ZnCl2(THF)2, CrCl3(THF)3", ["280.49", "374.67"]),
        ("[Ir(COD)Cl]2, Pd(DPPF)Cl2", ["671.71", "731.71"]),
        ("Pd(PtBu3)2, HPtBu3BF4", ["511.06", "290.13"]),
        ("IPr·HCl, IPrCuCl", ["425.06", "487.59"]),
        ("Fe(acac)3, Ca(OTf)2", ["353.17", "338.20"]),
        ("PtBu2Me, Pd(II)", ["", ""]),
    ] {
        assert_eq!(read(text), weights, "{text}");
    }
}

/// Of what is diluted by it is not said how much no mass is shown, and none as if it were pure.
#[test]
fn text_at_an_arrow_has_no_doubtful_amount() {
    use chembuider_rs::reaction::conditions::read_conditions;
    app_config();
    for (text, equivalents, molarity, percent, unclear) in [
        (
            "nBuLi in hexanes (2.5 M, 1.1 eq)",
            Some(1.1),
            Some(2.5),
            None,
            false,
        ),
        (
            "NaH in mineral oil (60%, 1.2 eq)",
            Some(1.2),
            None,
            Some(60.0),
            false,
        ),
        ("mCPBA (≤77%, 1.2 eq)", Some(1.2), None, None, true),
        ("H2O2 (30% w/v, 5 eq)", Some(5.0), None, None, true),
        ("PhCF3 (0.1 M)", None, None, None, false),
        ("K2CO3 (1,125 eq)", None, None, None, false),
    ] {
        let read = &read_conditions(text)[0];
        let a = read.amounts;
        assert_eq!(
            (a.equivalents, a.molarity, a.percent_weight, read.unclear),
            (equivalents, molarity, percent, unclear),
            "{text}"
        );
    }
}

/// Phenyl–O–CH2–`label` before a reaction arrow and its table, as in the report that `TDP` had no
/// weight: the label's bond comes from the left, or from the `right`. The document, its label and
/// its table.
fn phenoxymethyl(config: &Config, label: &str, right: bool) -> (Document, u32, u32) {
    use chembuider_rs::BondOrder;
    let mut doc = Document::new(config, 1);
    let mol = &mut doc.editor.molecule;
    let way = if right { -1.0 } else { 1.0 };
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
    let from = ring[if right { 3 } else { 0 }];
    let o = mol.add_atom("O".to_owned(), [3.0 * way, 0.0], 0);
    let c = mol.add_atom("C".to_owned(), [3.75 * way, 1.3], 0);
    let x = mol.add_atom(label.to_owned(), [5.25 * way, 1.3], 0);
    for (a, b) in [(from, o), (o, c), (c, x)] {
        mol.add_bond(a, b, BondOrder::Single);
    }
    mol.add_arrow([40.0, 0.0], [46.0, 0.0], ArrowKind::Reaction);
    let table = doc.editor.insert_reaction_table().expect("a table");
    (doc, x, table)
}

/// The formula and the weight that each place shows of the drawing of `doc`: the cells of its
/// reaction table, and the analysis panel. (The status bar has the formula alone, the same
/// [`MolecularFormula::of`].)
fn shown(doc: &Document, table: u32) -> [(String, String); 2] {
    let mol = &doc.editor.molecule;
    let Some(PageObject::Table(table)) = mol.object_by_id(table) else {
        panic!("the table is there");
    };
    let blocks = TableState::of(mol, table).blocks();
    let cell = |row: &str| {
        let at = blocks[0].row_labels.iter().position(|l| *l == row).unwrap();
        blocks[0].columns[0][at].plain()
    };
    let mut panel = chembuider_rs::widget::analysis::AnalysisPanel::default();
    let analysis = panel.analysis(mol, &Default::default()).unwrap();
    let weight = |w: Option<f64>| w.map(|w| format!("{w:.2}")).unwrap_or_default();
    assert_eq!(MolecularFormula::of(mol), analysis.formula);
    [
        (cell("Formula"), cell("MW")),
        (analysis.formula.plain(), weight(analysis.molecular_weight)),
    ]
}

/// `x` pressed on `atom` of `doc`.
fn press_x_on(doc: &mut Document, atom: u32) {
    doc.editor.hotspot_atom = Some(atom);
    let ctx = egui::Context::default();
    let key = |pressed| egui::Event::Key {
        key: egui::Key::X,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Default::default(),
    };
    for events in [
        vec![],
        vec![key(true), egui::Event::Text("x".to_owned()), key(false)],
        vec![],
    ] {
        let raw = egui::RawInput {
            screen_rect: Some(SCREEN),
            events,
            focused: true,
            ..Default::default()
        };
        let mut output = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                doc.show(ui);
            });
        });
        output.textures_delta.clear();
    }
}

/// Every fragment and abbreviation of the app, on a structure: as a label it has in the reaction
/// table and in the analysis the formula and the weight of the structure it expands into (of a
/// ligand that is never drawn, those of its formula), on either side.
#[test]
fn every_fragment_and_abbreviation_counts_as_its_structure() {
    const SOLVENTS: [&str; 3] = ["DCM", "DMF", "THF"];
    let config = app_config();
    let mut groups = fragments::formula_only_groups();
    groups.extend(chembuider_rs::reaction::fragment_groups(&config.fragments));
    let mut wrong = Vec::new();
    let mut check = |name: &str, right: bool, expected: Option<[(String, String); 2]>| {
        let (mut doc, x, table) = phenoxymethyl(&config, name, right);
        let label = shown(&doc, table);
        let expected = expected.unwrap_or_else(|| {
            press_x_on(&mut doc, x);
            let stays = SOLVENTS.contains(&name).then_some(name);
            let left = doc.editor.unexpanded_label.as_deref();
            assert_eq!(left, stays, "{name} expands");
            shown(&doc, table)
        });
        // A solvent is a whole molecule, with no bond to spare for a structure: `x` leaves it, and
        // nothing is weighed.
        if SOLVENTS.contains(&name) {
            assert_eq!(label, expected, "{name}");
            for (formula, weight) in label {
                assert_eq!((formula, weight), (format!("C7H7O[{name}]"), String::new()));
            }
            return;
        }
        let [(formula, weight), analysis] = &expected;
        assert!(!weight.is_empty(), "{name}: {formula}");
        assert_eq!(weight, &analysis.1, "{name}");
        if label != expected {
            wrong.push(format!("{name}: {label:?} for {expected:?}"));
        }
    };
    let aliases = groups.iter().filter(|g| !g.written);
    let aliases = aliases.flat_map(|g| g.aliases.iter());
    let names: Vec<&String> = config
        .fragments
        .iter()
        .map(|d| &d.name)
        .chain(aliases)
        .collect();
    assert!(names.len() > 75, "{}", names.len());
    for name in names {
        for right in [false, true] {
            check(name, right, None);
        }
    }
    let rest = MolecularFormula::parse("C7H7O").unwrap();
    for group in groups.iter().filter(|g| g.written) {
        let counts = rest.counts.iter().chain(&group.formula.counts);
        let mut sum = std::collections::BTreeMap::new();
        for (el, n) in counts {
            *sum.entry(el.clone()).or_insert(0) += n;
        }
        let sum = MolecularFormula::from_counts(sum);
        let whole = (sum.plain(), format!("{:.2}", sum.weight().unwrap()));
        for name in std::iter::once(&group.name).chain(&group.aliases) {
            check(name, false, Some([whole.clone(), whole.clone()]));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");

    // As reported: C7H7O and C42H77O3.
    let (doc, _, table) = phenoxymethyl(&config, "TDP", true);
    let whole = ("C49H84O4".to_owned(), "737.21".to_owned());
    assert_eq!(shown(&doc, table), [whole.clone(), whole]);
}

/// What stands for no one structure has no weight anywhere, and is in the formula by its name.
#[test]
fn a_label_that_is_not_known_leaves_the_weight_blank() {
    let config = app_config();
    for label in ["R", "X", "R_1", "Qq", "PDT", "TDPx", "tdp"] {
        let (doc, _, table) = phenoxymethyl(&config, label, true);
        for (formula, weight) in shown(&doc, table) {
            assert_eq!(formula, format!("C7H7O{label}"));
            assert_eq!(weight, "", "{label}");
        }
    }
}

/// With other bonds than one single one a fragment is what `x` makes of it, or not weighed: `Ph` between
/// two carbons is not C6H5. A ligand that is only a formula is weighed on one bond, and on a metal
/// with any.
#[test]
fn a_label_between_two_atoms_counts_as_expanded_or_not_at_all() {
    use chembuider_rs::BondOrder;
    let config = app_config();
    let on = |label: &str, to: &str, orders: &[BondOrder]| {
        let mut doc = Document::new(&config, 1);
        let mol = &mut doc.editor.molecule;
        let x = mol.add_atom(label.to_owned(), [0.0, 0.0], 0);
        for (k, order) in orders.iter().enumerate() {
            let c = mol.add_atom(to.to_owned(), [30.0 - 60.0 * k as f32, 0.0], 0);
            mol.add_bond(x, c, order.clone());
        }
        (doc, x)
    };
    let read = |doc: &Document| {
        let formula = MolecularFormula::of(&doc.editor.molecule);
        (formula.plain(), formula.weight().is_some())
    };
    let two = [BondOrder::Single, BondOrder::Single];
    let mut weighed = 0;
    for def in &config.fragments {
        for orders in [&two[..], &[BondOrder::Double]] {
            // A lone atom is no label.
            if def.atoms.len() == 1 && def.atoms[0].element == def.name {
                continue;
            }
            let (mut doc, x) = on(&def.name, "C", orders);
            let label = read(&doc);
            press_x_on(&mut doc, x);
            let atom = doc.editor.molecule.atom_by_id(x).unwrap();
            let expands = atom.element != def.name;
            assert_eq!(label.1, expands, "{}: {label:?}", def.name);
            if expands {
                assert_eq!(label, read(&doc), "{}", def.name);
                weighed += 1;
            }
        }
    }
    assert!(weighed > 40, "{weighed}");
    assert_eq!(read(&on("Ph", "C", &two).0), ("C2H6[Ph]".to_owned(), false));
    for ligand in ["dppf", "bpy", "DMAP"] {
        assert!(read(&on(ligand, "C", &two[..1]).0).1, "{ligand}");
        assert!(!read(&on(ligand, "C", &two).0).1, "{ligand}");
        assert!(read(&on(ligand, "Pd", &two).0).1, "{ligand} on two metals");
    }
}

/// Why labels stay is told in one line, in every language: the one asked of with its reason, and the
/// others by name, a few of them.
#[test]
fn the_labels_an_expansion_leaves_are_told_in_one_line() {
    use chembuider_rs::label_chain::Unexpanded::{Charge, NoRoom, Unknown};
    use open_draw_chemistry::i18n::{Lang, ScopedLanguage};
    app_config();
    let message = |labels: &[(&str, _)]| {
        let labels: Vec<_> = labels.iter().map(|(l, w)| (l.to_string(), *w)).collect();
        fragments::unexpanded_message(&labels)
    };
    assert_eq!(message(&[]), None);
    {
        let _lang = ScopedLanguage::new(Lang::En);
        let of = |labels: &[(&str, _)]| message(labels).unwrap();
        assert_eq!(
            of(&[("CH_3", NoRoom)]),
            "“CH3” has no room for its bonds here: it was not expanded"
        );
        assert_eq!(
            of(&[("Ph", Charge)]),
            "“Ph” cannot carry its charge with these bonds: it was not expanded"
        );
        assert_eq!(
            of(&[("Qq", Unknown)]),
            fragments::not_expanded_message("Qq")
        );
        assert_eq!(
            of(&[("Ph", NoRoom), ("Ph", Charge), ("Qq", Unknown)]),
            "“Ph” has no room for its bonds here: it was not expanded. Also not expanded: Qq"
        );
        let many = ["Ph", "A1", "A2", "A3", "A4", "A5", "A6"].map(|l| (l, NoRoom));
        assert!(of(&many).ends_with(": A1, A2, A3, A4, …"), "{}", of(&many));
    }
    for lang in Lang::ALL {
        let _lang = ScopedLanguage::new(lang);
        let reasons = [Unknown, NoRoom, Charge].map(|why| message(&[("Ph", why)]).unwrap());
        assert!(reasons.iter().all(|m| m.contains("Ph")), "{reasons:?}");
        assert!(reasons[0] != reasons[1] && reasons[1] != reasons[2]);
    }
}
