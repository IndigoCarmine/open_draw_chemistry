//! Methyl gallate and dodecyl bromide to the tris(dodecyloxy) ester. The product is a copy of the
//! starting material with its OH groups written over, as it would be drawn at the desk.

use super::*;

const GALLATE: &str = "COC(=O)C1=CC(O)=C(O)C(O)=C1";
const BROMIDE: &str = "BrCCCCCCCCCCCC";

/// Writes `label` over the atom at `at`, by the key that edits a label.
fn relabel(at: Pos2, label: &str) -> Script {
    Script::new()
        .move_to(At::from(at).within([20.0, 20.0]))
        .wait(2)
        .key(Key::Backtick)
        .wait(2)
        .type_text(label)
        .key(Key::Enter)
        .wait(3)
}

#[test]
fn gallate_alkylation() {
    /// How far to the right of the gallate the product is.
    const ACROSS: f32 = 20.25;

    let mut suite = drawing_only("gallate_alkylation");
    let mut app = start();
    zoom_out(&mut app, 3);

    // The ring, its OH groups from the top, then the ester: the OMe above and the C=O below.
    let typed = keys("_←←←←←←←←←←ca→1O↓↓1O←↓1O←←↑↑←11O1↓↓2");
    let app = suite.play("the gallate by keys", app, typed);
    assert_drawn(&app.state().docs[0].editor.molecule, &[GALLATE]);

    let select_all = chord(scripts::CTRL, Key::A).wait(20);
    let mut app = suite.play("all of it selected", app, select_all);
    // Places are told from the first atom drawn, the one of the ring that has the ester.
    let [x0, y0] = app.state().docs[0].editor.molecule.atoms[0].pos;
    let on_page = page(&mut app);
    let at = |x: f32, y: f32| on_page(x0 + x, y0 + y);
    // The paste is a bond further right and down, and selected: by one of its atoms it all moves.
    let grip = at(4.5 + BOND, BOND);
    let copy = paste_copied(&app)
        .wait(20)
        .click("Select")
        .drag_to(grip, at(4.5 + ACROSS, 0.0), 8)
        .wait(20);
    let app = suite.play("a copy for the product", app, copy);

    let ethers = [(3.0, -2.0 * RING), (4.5, 0.0), (3.0, 2.0 * RING)];
    let ethers = ethers.iter().fold(Script::new(), |script, (x, y)| {
        script.then(relabel(at(ACROSS + x, *y), "OC12H25"))
    });
    let app = suite.play("OH to OC12H25", app, ethers.wait(20));

    let (br, chain) = (at(7.5, 0.0), at(7.5 + BOND, 0.0));
    let bromide = Script::new()
        .click(At::role(Role::Button, "C"))
        .click("Single bond")
        .click(br)
        .wait(20)
        .drag_to(br, chain, 6)
        .wait(20)
        .then(relabel(br, "Br"))
        .then(relabel(chain, "C12H25"));
    let app = suite.play("the bromide", app, bromide.wait(20));

    let arrow = Script::new()
        .click("Reaction arrow")
        .drag_to(at(12.8, 0.0), at(16.8, 0.0), 6)
        .wait(20)
        .click("Fit to window")
        .wait(20);
    let app = suite.play("the arrow, and all in sight", app, arrow);

    let molecule = &app.state().docs[0].editor.molecule;
    let mut drawn = chembuider_rs::molecule::reaction_table::structures(molecule);
    let left = |atoms: &Vec<u32>| {
        let xs = atoms
            .iter()
            .map(|id| molecule.atom_by_id(*id).unwrap().pos[0]);
        xs.fold(f32::INFINITY, f32::min)
    };
    drawn.sort_by(|a, b| left(a).total_cmp(&left(b)));
    assert_eq!(drawn.len(), 3);
    let chain = "CCCCCCCCCCCC";
    let product = format!("COC(=O)C1=CC(O{chain})=C(O{chain})C(O{chain})=C1");
    for (atoms, meant) in drawn.iter().zip([GALLATE, BROMIDE, &product]) {
        assert_drawn(&molecule.substructure(atoms), &[meant]);
    }
    let arrows = molecule.objects.iter().filter(|o| o.as_arrow().is_some());
    assert_eq!(arrows.count(), 1);
    table("gallate_alkylation", &suite);
    suite.check();
}
