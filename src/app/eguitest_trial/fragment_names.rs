//! Fragments named in a drawing, as was reported of `TDP`: phenyl–O–CH2–TDP with its table, the
//! label's bond on its right.

use super::*;
use std::path::Path;

/// Off the canvas, where no key is meant for what is under the pointer.
const AWAY: &str = "Fit to window";

/// Writes `label` over the atom at `at`, by the key that edits a label.
fn relabel(at: Pos2, label: &str) -> Script {
    Script::new()
        .move_to(At::from(at).within([20.0, 20.0]))
        .wait(2)
        .key(Key::T)
        .wait(2)
        .type_text(label)
        .key(Key::Enter)
        .wait(3)
        .move_to(AWAY)
        .wait(3)
}

/// What the window shows of the drawing, one of whose atoms is selected: its formula in the status
/// bar and in the table, its weight in the table and, to more places, in the analysis.
#[track_caller]
fn assert_shown(app: &App, formula: &str, weight: &str) {
    let shown = |text: &str| app.query_all_by_label_contains(text).count();
    assert!(shown(formula) > 0, "the status bar has {formula}");
    let digits = &weight[..weight.len() - 1];
    assert!(shown(digits) > 0, "the analysis has {weight}");
    let rows = table_rows(app.state());
    let row = |what: &str| &rows.iter().find(|(name, _)| name == what).unwrap().1;
    assert_eq!(row("Reactants Formula"), formula);
    assert_eq!(row("Reactants MW"), weight);
}

#[test]
fn a_fragment_with_labels_in_it_has_a_weight() {
    let mut suite = drawing_only("fragment_names").observe(|app, seen| {
        see(app, seen);
        for (what, value) in table_rows(app) {
            if !value.is_empty() {
                seen.set(&what, value);
            }
        }
    });
    let mut app = start();
    let at = page(&mut app);
    let place = |x: f32, y: f32| At::from(at(x, y)).within([20.0, 20.0]);
    // The ring's middle, its oxygen on the right and the carbon up from there.
    let [x, y] = [-6.0, -3.0];
    let (ring, o, ch2, end) = (
        [x + BOND, y],
        [x + 2.0 * BOND, y],
        [x + 2.5 * BOND, y - RING],
        [x + 2.0 * BOND, y - 2.0 * RING],
    );
    let to = |[x, y]: [f32; 2]| place(x, y);
    let drawn = Script::new()
        .click("Benzene ring")
        .click(place(x, y))
        .wait(20)
        .click(At::role(Role::Button, "O"))
        .click("Single bond")
        .drag_to(to(ring), to(o), 6)
        .wait(20)
        .click(At::role(Role::Button, "C"))
        .drag_to(to(o), to(ch2), 6)
        .wait(20)
        .drag_to(to(ch2), to(end), 6)
        .wait(20)
        .then(relabel(at(end[0], end[1]), "TDP"));
    let app = suite.play("the ether, and TDP on it", app, drawn);
    let select = || {
        Script::new()
            .click("Select")
            .click(to(ring))
            .wait(20)
            .move_to(AWAY)
    };
    let table_put = Script::new()
        .click("Insert reaction table")
        .wait(20)
        .then(select());
    let mut app = suite.play("its reaction table", app, table_put);
    assert_shown(&app, "C49H84O4", "737.21");
    // A table that is there already follows what is written over the label.
    for (label, formula, weight) in [
        ("TTP", "C34H54O13", "670.79"),
        ("OTBS", "C13H22O2Si", "238.40"),
        ("TDP", "C49H84O4", "737.21"),
    ] {
        let written = relabel(at(end[0], end[1]), label).wait(20);
        app = suite.play(format!("{label} written over it"), app, written);
        assert_shown(&app, formula, weight);
    }
    table("fragment_names", &suite);
    suite.check();
}

/// [`OpenDrawApp::new`] with the user's directory `dir`: the config there, the fragments, and then
/// the file.
fn opened(dir: &Path, file: &Path) -> OpenDrawApp {
    let mut app = OpenDrawApp {
        config: load_config(Some(dir)),
        fragment_store: FragmentStore::at(dir.join("fragments")),
        ..Default::default()
    };
    app.reload_fragments();
    app.open_path(file);
    app
}

/// The same drawing with its table in a file of 0.20.0, where TDP had no weight: opened by a user who
/// has no directory yet, one with a config of a version before TDP was built in, and one with TDP in
/// a file, as it was.
#[test]
fn a_file_with_a_table_has_the_weight_of_a_fragment_when_it_is_opened() {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/fragments/tdp_label_0.20.cdxml");
    let dir = tempfile::tempdir().unwrap();
    let [formula, weight] = ["C49H84O4", "737.21"];
    let shown = |app: &OpenDrawApp| {
        let rows = table_rows(app);
        ["Reactants Formula", "Reactants MW"].map(|what| {
            rows.iter()
                .find(|(name, _)| name == what)
                .unwrap()
                .1
                .clone()
        })
    };
    assert_eq!(shown(&opened(dir.path(), &file)), [formula, weight]);

    let mut config = Config::embedded();
    config.fragments.retain(|f| f.name != "TDP");
    config.save_to(dir.path()).unwrap();
    assert!(!dir.path().join("fragments/TDP.json").exists());
    assert_eq!(shown(&opened(dir.path(), &file)), [formula, weight]);

    let mut tdp = Config::embedded().fragments;
    tdp.retain(|f| f.name == "TDP");
    for atom in &mut tdp[0].atoms {
        atom.element = atom.element.replace(['_', '{', '}'], "");
    }
    let store = FragmentStore::at(dir.path().join("fragments"));
    store.save(&tdp[0]).unwrap();
    assert_eq!(shown(&opened(dir.path(), &file)), [formula, weight]);
}

/// `x` on a label in the middle of three carbons: a phenyl has no room there, and says so until the next
/// thing is done; an amine with a plus is an ammonium, and keeps it.
#[test]
fn x_on_a_label_between_two_atoms() {
    let mut suite = drawing_only("fragment_x").observe(|app, seen| {
        see(app, seen);
        let atoms = app.docs[0].editor.molecule.atoms.iter();
        let charged = atoms.filter(|a| a.charge != 0);
        let charges: Vec<_> = charged
            .map(|a| format!("{}{:+}", a.element, a.charge))
            .collect();
        seen.set("charges", charges.join(" "));
    });
    let mut app = start();
    let at = page(&mut app);
    let to = |x: f32, y: f32| At::from(at(x, y)).within([20.0, 20.0]);
    let [left, middle, right] = [
        [-3.0, 0.0],
        [-3.0 + RING, -BOND / 2.0],
        [-3.0 + 2.0 * RING, 0.0],
    ];
    let chain = Script::new()
        .click(At::role(Role::Button, "C"))
        .click("Single bond")
        .click(to(left[0], left[1]))
        .wait(20)
        .drag_to(to(left[0], left[1]), to(middle[0], middle[1]), 6)
        .wait(20)
        .drag_to(to(middle[0], middle[1]), to(right[0], right[1]), 6)
        .wait(20)
        .then(relabel(at(middle[0], middle[1]), "Ph"));
    let app = suite.play("a phenyl between two carbons", app, chain);
    let expand = || {
        Script::new()
            .move_to(to(middle[0], middle[1]))
            .wait(3)
            .key(Key::X)
            .wait(3)
            .move_to(AWAY)
            .wait(3)
    };
    let steps = |app: &App| app.state().docs[0].editor.undo_stack.len();
    let before = steps(&app);
    let app = suite.play("x on it", app, expand());
    assert_eq!(
        app.state().status,
        "“Ph” has no room for its bonds here: it was not expanded"
    );
    assert_eq!(steps(&app), before, "nothing to undo");

    let ammonium = relabel(at(middle[0], middle[1]), "NMe2")
        .move_to(to(middle[0], middle[1]))
        .wait(3)
        .key(Key::Plus)
        .wait(3);
    let app = suite.play("NMe2 there, with a plus", app, ammonium);
    assert_eq!(app.state().status, "", "what was said is over");
    let before = steps(&app);
    let app = suite.play("x on that", app, expand());
    let editor = &app.state().docs[0].editor;
    let n = editor.molecule.atoms.iter().find(|a| a.element == "N");
    let n = n.expect("a nitrogen");
    assert_eq!(
        (n.charge, editor.molecule.neighbor_atom_ids(n.id).len()),
        (1, 4)
    );
    assert_eq!(steps(&app), before + 1);
    assert_eq!(app.state().status, "");
    let app = suite.play(
        "undone in one step",
        app,
        chord(scripts::CTRL, Key::Z).wait(3),
    );
    let atoms = &app.state().docs[0].editor.molecule.atoms;
    assert!(atoms.iter().any(|a| a.element == "NMe_2" && a.charge == 1));
    table("fragment_x", &suite);
    suite.check();
}
