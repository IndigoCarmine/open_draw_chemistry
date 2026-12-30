//! A structure given a name, and its label in its place in a reaction, as a person does it: anthranilic
//! acid is called 1, and 1 loses its carbon dioxide to give aniline.

use super::*;
use chembuider_rs::Molecule;
use chembuider_rs::reaction::MolecularFormula;

const ACID: &str = "C7H7NO2";
/// The label button of the format bar.
const LABEL_BUTTON: &str = "Label of a structure";
/// Off the canvas, where no key is meant for what is under the pointer.
const AWAY: &str = "Fit to window";
/// The middle of the acid's ring, where its label goes, and the arrow.
const SOURCE: [f32; 2] = [-9.0, -5.0];
const LABEL: [f32; 2] = [-9.0, 2.0];
const ARROW: [[f32; 2]; 2] = [[-7.0, 2.0], [-1.0, 2.0]];

fn molecule(app: &App) -> &Molecule {
    &app.state().docs[0].editor.molecule
}

fn place(at: &impl Fn(f32, f32) -> Pos2, [x, y]: [f32; 2]) -> At {
    At::from(at(x, y)).within([20.0, 20.0])
}

/// The label there is, and the formula of what it stands for.
#[track_caller]
fn label(app: &App) -> (u32, String) {
    let mol = molecule(app);
    let mut labels = mol.atoms.iter().filter(|a| a.compound.is_some());
    let id = labels.next().expect("a label").id;
    assert!(labels.next().is_none(), "one label");
    let formula = MolecularFormula::of(&mol.structure_of(id)).plain();
    (id, formula)
}

fn row(app: &App, what: &str) -> String {
    let rows = table_rows(app.state());
    let row = rows.into_iter().find(|(name, _)| name == what);
    row.unwrap_or_else(|| panic!("{what}")).1
}

/// Over the structure's ring, everything that hangs on it.
fn select_source(at: &impl Fn(f32, f32) -> Pos2) -> Script {
    let atom = place(at, [SOURCE[0] + BOND / 2.0, SOURCE[1] + RING]);
    Script::new()
        .click("Select")
        .move_to(AWAY)
        .key(Key::Escape)
        .wait(20)
        .click(atom.clone())
        .click(atom)
        .wait(3)
}

fn away() -> Script {
    Script::new().move_to(AWAY).key(Key::Escape).wait(3)
}

/// From an empty `app` on, `play` is given each step: what it is, the window before it and what is done.
fn story(mut app: App, mut play: impl FnMut(&str, App, Script) -> App) {
    // The canvas stays as wide as it is, whatever the panel would say.
    Script::new().click("Collapse panel").wait(20).run(&mut app);
    zoom_out(&mut app, 4);
    let at = page(&mut app);
    let app = play(
        "the acid",
        app,
        aminobenzoic_acid(&at, SOURCE[0], SOURCE[1]),
    );

    // Named: the number is there to be kept.
    let named = select_source(&at)
        .then(menu("Structure", "Label structure…"))
        .wait(5);
    let app = play("named, from the menu", app, named);
    assert_eq!(
        app.state().docs[0].editor.text_edit.as_ref().unwrap().text,
        "1"
    );
    let steps = app.state().docs[0].editor.undo_stack.len();
    let app = play(
        "the number is kept",
        app,
        Script::new().key(Key::Enter).wait(3).then(away()),
    );
    let mol = molecule(&app);
    assert_eq!(mol.compounds()[0].name, "1");
    assert_eq!(app.state().docs[0].editor.undo_stack.len(), steps + 1);

    // The reaction: its label before an arrow, and aniline after it.
    let arrow = Script::new()
        .click("Reaction arrow")
        .drag_to(place(&at, ARROW[0]), place(&at, ARROW[1]), 6)
        .wait(20)
        .click(At::role(Role::Button, "C"))
        .click("Benzene ring")
        .click(place(&at, [2.0, 2.0]))
        .wait(20)
        .click(At::role(Role::Button, "N"))
        .click("Single bond")
        .drag_to(
            place(&at, [2.0 + BOND, 2.0]),
            place(&at, [2.0 + 2.0 * BOND, 2.0]),
            6,
        )
        .wait(20)
        .then(away());
    let app = play("the arrow and aniline", app, arrow);
    let placed = menu("Structure", "Place label")
        .wait(3)
        .click(At::role(Role::Button, "1"))
        .wait(3);
    let app = play("placed, from the menu", app, placed);
    let (id, formula) = label(&app);
    assert_eq!(formula, ACID);
    let [x, y] = molecule(&app).atom_by_id(id).unwrap().pos;
    let there = Script::new()
        .click("Select")
        .drag_to(place(&at, [x, y]), place(&at, LABEL), 8)
        .wait(3)
        .then(away());
    let app = play("dragged before the arrow", app, there);
    let app = play(
        "the reaction table",
        app,
        Script::new()
            .click("Insert reaction table")
            .wait(5)
            .then(away()),
    );
    assert_eq!(row(&app, "Reactants Formula"), ACID);
    let weight = row(&app, "Reactants MW");
    assert!(weight.starts_with("137.1"), "{weight}");

    // Nothing is bonded to it.
    let before = molecule(&app).clone();
    let bond = Script::new()
        .click("Single bond")
        .drag_to(place(&at, LABEL), place(&at, [LABEL[0], LABEL[1] - 2.0]), 6)
        .wait(3)
        .click("Select")
        .then(away());
    let app = play("a bond to it is refused", app, bond);
    assert_eq!(molecule(&app), &before);
    let status = &app.state().status;
    assert!(status.starts_with("“1” stands for"), "{status}");

    // The acid is made its chloride, and the reaction is of that.
    let edited = Script::new()
        .click(At::role(Role::Button, "Cl"))
        .click("Single bond")
        .drag_to(
            place(&at, [SOURCE[0] - BOND, SOURCE[1]]),
            place(&at, [SOURCE[0] - 2.0 * BOND, SOURCE[1]]),
            6,
        )
        .wait(20)
        .click("Select")
        .then(away());
    let app = play("its structure edited", app, edited);
    assert_eq!(row(&app, "Reactants Formula"), "C7H6ClNO2");
    assert_eq!(app.state().status, "", "what was refused before is over");
    let weight = row(&app, "Reactants MW");
    assert!(weight.starts_with("171.5"), "{weight}");
    let undo = chord(scripts::CTRL, Key::Z).wait(3);
    let app = play("and undone", app, undo);
    assert_eq!(row(&app, "Reactants Formula"), ACID);

    // Refused once more; an undo and an `x` are done then, and nothing is said of it any more.
    let refused = |app: App, play: &mut dyn FnMut(&str, App, Script) -> App, what: &str| {
        let bond = Script::new()
            .click("Single bond")
            .drag_to(place(&at, LABEL), place(&at, [LABEL[0], LABEL[1] - 2.0]), 6)
            .wait(3)
            .click("Select")
            .then(away());
        let app = play(what, app, bond);
        assert!(app.state().status.starts_with("“1” stands for"));
        app
    };
    let app = refused(app, &mut play, "refused again");
    let expanded = Script::new()
        .move_to(place(&at, LABEL))
        .wait(3)
        .key(Key::X)
        .wait(3)
        .then(away());
    let app = play("x on the label", app, expanded);
    assert_eq!(app.state().status, "");
    let app = play("x undone", app, chord(scripts::CTRL, Key::Z).wait(3));
    let app = refused(app, &mut play, "refused before an undo");
    let app = play(
        "an undo after it",
        app,
        chord(scripts::CTRL, Key::Z).wait(3),
    );
    assert_eq!(app.state().status, "");
    let app = play("and redone", app, chord(scripts::CTRL, Key::Y).wait(3));

    // Deleted, it is what the label stands for still.
    let deleted = select_source(&at).key(Key::Delete).wait(3).then(away());
    let app = play("its structure deleted", app, deleted);
    let mol = molecule(&app);
    assert!(!mol.is_linked(&mol.compounds()[0]));
    assert_eq!(row(&app, "Reactants Formula"), ACID);

    let back = Script::new()
        .click(place(&at, LABEL))
        .wait(3)
        .then(menu("Structure", "Back to structure"))
        .wait(3)
        .then(away());
    let app = play("back to the structure, from the menu", app, back);
    let mol = molecule(&app);
    assert!(mol.compounds().is_empty() && mol.atoms.iter().all(|a| a.compound.is_none()));
    assert_eq!(row(&app, "Reactants Formula"), ACID);
    let app = play(
        "and a label again",
        app,
        chord(scripts::CTRL, Key::Z).wait(3),
    );
    assert_eq!(label(&app).1, ACID);
}

#[test]
fn a_label_in_a_reaction() {
    let mut suite = suite("labels").observe(|app, seen| {
        see(app, seen);
        let mol = &app.docs[0].editor.molecule;
        let names = mol.compounds().iter();
        let names = names.map(|c| format!("{} {}", c.name, mol.is_linked(c)));
        seen.set("compounds", names.collect::<Vec<_>>().join(", "));
        for what in ["Reactants Formula", "Reactants MW"] {
            let rows = table_rows(app);
            if let Some((_, value)) = rows.into_iter().find(|(name, _)| name == what) {
                seen.set(what, value);
            }
        }
        seen.set("ran", coverage::take_ran().join(" "));
    });
    story(start(), |what, app, script| {
        suite.play(what, app, settled(script))
    });
    table("labels", &suite);
    suite.check();
}

/// The same acid by its name in the text over an arrow: urea and 1 give quinazolinedione.
fn text_story(mut app: App, mut play: impl FnMut(&str, App, Script) -> App) {
    Script::new().click("Collapse panel").wait(20).run(&mut app);
    zoom_out(&mut app, 4);
    let at = page(&mut app);
    let line = 3.5;
    let drawn = aminobenzoic_acid(&at, SOURCE[0], SOURCE[1])
        .then(urea(&at, SOURCE[0], line))
        .click("Reaction arrow")
        .drag_to(place(&at, [-6.0, line]), place(&at, [1.0, line]), 6)
        .wait(20)
        .then(quinazolinedione(&at, 4.0, line + 1.0));
    let app = play("text: the reaction drawn", app, drawn);
    let named = select_source(&at)
        .then(menu("Structure", "Label structure…"))
        .wait(5)
        .key(Key::Enter)
        .wait(3)
        .then(away());
    let app = play("text: the acid named", app, named);
    let typed = Script::new()
        .move_to(place(&at, [-2.5, line]))
        .wait(3)
        .key(Key::Backtick)
        .wait(3)
        .type_text("1 (1.2 eq), K2CO3")
        .key(Key::Enter)
        .wait(3)
        .then(away())
        .click("Insert reaction table")
        .wait(5)
        .then(away());
    let app = play("text: 1 typed over the arrow, and the table", app, typed);
    // A number that is only typed is no label.
    assert_eq!(row(&app, "Reactants Formula"), "CH4N2O | 1 | CK2O3");
    let text = |app: &App| {
        let mut texts = molecule(app).objects.iter().filter_map(|o| o.as_text());
        texts.next_back().unwrap().clone()
    };
    let steps = app.state().docs[0].editor.undo_stack.len();
    let open = || {
        Script::new()
            .move_to(place(&at, [-2.5, line]))
            .wait(3)
            .key(Key::Backtick)
            .wait(3)
    };
    let first = open()
        .key(Key::Home)
        .wait(2)
        .then(chord(Modifiers::SHIFT, Key::ArrowRight))
        .wait(3);
    let app = play("text: the 1 selected", app, first);
    let app = play(
        "text: made a label with the button",
        app,
        Script::new().click(LABEL_BUTTON).wait(5),
    );
    let edit = app.state().docs[0].editor.text_edit.as_ref().unwrap();
    assert_eq!(edit.text, "{#:1} (1.2 eq), K2CO3");
    let app = play(
        "text: and the box closed",
        app,
        Script::new().key(Key::Enter).wait(3).then(away()),
    );
    assert_eq!(app.state().docs[0].editor.undo_stack.len(), steps + 1);
    assert_eq!(
        row(&app, "Reactants Formula"),
        format!("CH4N2O | {ACID} | CK2O3")
    );
    assert!(row(&app, "Reactants Equivalents").contains("1.20"));
    let over = text(&app).pos;
    let app = play(
        "text: the text pointed at",
        app,
        Script::new()
            .move_to(place(&at, [over[0], over[1] - 0.3]))
            .wait(20),
    );
    let edited = Script::new()
        .click(At::role(Role::Button, "Cl"))
        .click("Single bond")
        .drag_to(
            place(&at, [SOURCE[0] - BOND, SOURCE[1]]),
            place(&at, [SOURCE[0] - 2.0 * BOND, SOURCE[1]]),
            6,
        )
        .wait(20)
        .click("Select")
        .then(away());
    let app = play("text: its structure edited", app, edited);
    assert_eq!(row(&app, "Reactants Formula"), "CH4N2O | C7H6ClNO2 | CK2O3");

    // Called something that reads as a time, it is written so in its label, and is the structure still.
    let renamed = select_source(&at)
        .then(menu("Structure", "Label structure…"))
        .wait(5)
        .type_text("3h")
        .key(Key::Enter)
        .wait(3)
        .then(away());
    let app = play("text: called 3h", app, renamed);
    assert_eq!(text(&app).text, "{#:3h} (1.2 eq), K2CO3");
    assert_eq!(row(&app, "Reactants Formula"), "CH4N2O | C7H6ClNO2 | CK2O3");

    // Off again with the key, and in again from the list, in the place of the name.
    let off = open()
        .key(Key::Home)
        .wait(2)
        .then(chord(Modifiers::SHIFT, Key::End))
        .wait(3)
        .key(Key::Home)
        .wait(3);
    let app = play("text: opened again", app, off);
    let selected = |app: &App| app.state().docs[0].editor.text_edit.clone().unwrap();
    // Behind the label's last letter: over its opening, `3` and `h`.
    let behind = (0..5).fold(Script::new(), |script, _| {
        script.key(Key::ArrowRight).wait(1)
    });
    let app = play(
        "text: Ctrl+L behind the label takes it off",
        app,
        behind.wait(3).then(chord(scripts::CTRL, Key::L)).wait(5),
    );
    assert_eq!(selected(&app).text, "3h (1.2 eq), K2CO3");
    let app = play(
        "text: Ctrl+L with no name selected lists them",
        app,
        chord(scripts::CTRL, Key::L).wait(5),
    );
    let app = play(
        "text: 1 put in from the list",
        app,
        Script::new().click(At::role(Role::Button, "3h")).wait(5),
    );
    assert_eq!(selected(&app).text, "3h{#:3h} (1.2 eq), K2CO3");
    let app = play(
        "text: and dropped",
        app,
        Script::new().key(Key::Escape).wait(3).then(away()),
    );
    assert_eq!(text(&app).text, "{#:3h} (1.2 eq), K2CO3");

    // Deleted, it is what the text stands for still, with a mark.
    let deleted = select_source(&at).key(Key::Delete).wait(3).then(away());
    let app = play("text: its structure deleted", app, deleted);
    assert_eq!(row(&app, "Reactants Formula"), "CH4N2O | C7H6ClNO2 | CK2O3");
    let mol = molecule(&app);
    assert!(!mol.is_linked(&mol.compounds()[0]));

    // With no text to have one Ctrl+L says so, until the next thing is done.
    let app = play(
        "text: Ctrl+L with no text",
        app,
        chord(scripts::CTRL, Key::L).wait(5),
    );
    assert!(app.state().status.starts_with("Open a text"));
    let app = play("text: undone", app, chord(scripts::CTRL, Key::Z).wait(3));
    assert_eq!(app.state().status, "");
}

#[test]
fn a_label_in_the_text_at_an_arrow() {
    let mut suite = suite("labels_text").observe(|app, seen| {
        see(app, seen);
        for (what, value) in table_rows(app) {
            seen.set(&what, value);
        }
    });
    text_story(start(), |what, app, script| {
        suite.play(what, app, settled(script))
    });
    suite.check();
}

/// A picture of the window after each step, in Japanese and at twice the size, in `target/compound-label`
/// or where `LABEL_PICTURES` says. Not a test: see `ux`.
#[cfg(feature = "ui-pictures")]
#[test]
#[ignore = "it writes pictures"]
fn pictures_of_labels() {
    let own = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/compound-label");
    let dir = std::env::var_os("LABEL_PICTURES").map_or(own, Into::into);
    std::fs::create_dir_all(&dir).unwrap();
    let mut n = 0;
    let mut play = |what: &str, mut app: App, script: Script| {
        settled(script).run(&mut app);
        app.run_steps(5);
        app.state_mut().apply_language(Lang::Ja);
        app.run_steps(6);
        let name: String = what
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let image = app.render().expect("drawn");
        image.save(dir.join(format!("{n:02}-{name}.png"))).unwrap();
        n += 1;
        app.state_mut().apply_language(Lang::En);
        app.run_steps(6);
        app
    };
    story(start_at(2.0), &mut play);
    text_story(start_at(2.0), &mut play);
}
