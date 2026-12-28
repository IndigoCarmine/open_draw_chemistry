//! A trial of [eguitest](https://github.com/IndigoCarmine/eguitest): scripts of input played on
//! the whole window, each frame compared with `tests/data/eguitest/`.
//!
//! To record anew: `EGUITEST_UPDATE=1 cargo test --lib eguitest_trial`, then look at the diff.
//! The tables of effort: `cargo test --lib eguitest_trial -- --nocapture`.
//!
//! There is no GPU here, so the 3D and assembly viewers only say that they cannot draw. Nothing
//! that opens a file dialog or uses the system's clipboard may be played: see [`UNSAFE`].
//!
//! Structures are computed in threads, which take another number of frames every time: scripts
//! [`settled`] wait for them, and what tells that they run is left out.

use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2, pos2, vec2};
use eguitest::{At, Harness, Pace, Script, Seen, Suite, Widget, harness, scripts};

use super::*;

type App = Harness<'static, OpenDrawApp>;

/// Widgets not to be clicked by the scripts that click all there are, by the start of their
/// names: a file dialog would stop the test, and the clipboard is the real one.
const UNSAFE: [&str; 10] = [
    "Open",
    "Save",
    "Cut",
    "Copy",
    "Paste",
    "Export",
    "ChemDraw",
    "PNG",
    "SVG",
    "Insert IUPAC",
];

fn is_unsafe(widget: &Widget<'_>) -> bool {
    UNSAFE.iter().any(|start| widget.name().starts_with(start))
}

/// What a thread gives for the two carbons of [`drawn`] when they are selected.
const VALUES: [&str; 2] = [
    "CC",
    "— (not supported: No group of the method fits some C atoms)",
];

/// Whether it comes or goes when a thread is done, be that a frame sooner or later: not compared.
/// The scripts of `selecting` wait for [`VALUES`], and those of `fit` click "Clean up", so that
/// they are missed when they do not come at all.
fn is_late(widget: &Widget<'_>) -> bool {
    let late = ["Computing…", "Stop cleanup", "📋"];
    late.contains(&widget.name())
        || VALUES.contains(&widget.name())
        || widget.path() == "Button \"Clean up\""
}

/// `script`, and then until no thread computes. What tells so comes a frame late.
fn settled(script: Script) -> Script {
    script
        .wait(1)
        .wait_until_gone("Stop cleanup")
        .wait_until_gone("Computing…")
}

/// `script`, which selects or moves both atoms, and then until their values are there.
fn valued(script: Script) -> Script {
    VALUES.iter().fold(script, |s, value| s.wait_for(*value))
}

/// The app as it first starts, with an empty document, but for what is read from the user's
/// directory.
fn start() -> App {
    let mut app = harness()
        .with_size([1280.0, 900.0])
        .with_theme(egui::Theme::Light)
        .build_eframe(|cc| {
            theme::apply(&cc.egui_ctx);
            let mut app = OpenDrawApp::default();
            app.prepare_context(&cc.egui_ctx);
            app.apply_language(Lang::En);
            app.new_document();
            app
        });
    app.run_steps(3);
    app
}

/// Where the atoms of [`drawn`] are.
const A: Pos2 = pos2(400.0, 500.0);
const B: Pos2 = pos2(475.0, 500.0);
const FREE: Pos2 = pos2(700.0, 300.0);

/// An atom put at `A`, and a bond dragged from it to `B` (a drag from nothing selects instead).
fn bond() -> Script {
    Script::new()
        .click(At::from(A).within([60.0, 60.0]))
        .wait(20)
        .drag_to(
            At::from(A).within([30.0, 30.0]),
            At::from(B).within([20.0, 20.0]),
            6,
        )
}

/// [`start`] with [`bond`] drawn, two steps to undo.
fn drawn() -> App {
    let mut app = start();
    settled(bond().wait(20)).run(&mut app);
    app.run_steps(10);
    assert_eq!(app.state().docs[0].editor.molecule.bonds.len(), 1);
    app
}

fn suite(file: &str) -> Suite<OpenDrawApp> {
    Suite::new(
        env!("CARGO_MANIFEST_DIR"),
        &format!("tests/data/eguitest/{file}.txt"),
    )
    .observe(see)
    .leave_out(is_late)
}

fn see(app: &OpenDrawApp, seen: &mut Seen) {
    seen.set("view", format!("{:?}", app.view));
    seen.set("documents", app.docs.len());
    seen.set("status", &app.status);
    let Some(doc) = app.active_doc() else { return };
    let editor = &doc.editor;
    seen.set(
        "tool",
        format!("{:?} {}", editor.tool, editor.current_element),
    );
    let mut elements: Vec<_> = editor
        .molecule
        .atoms
        .iter()
        .map(|a| a.element.as_str())
        .collect();
    elements.sort_unstable();
    seen.set("atoms", elements.join(" "));
    let places = editor.molecule.atoms.iter().flat_map(|a| a.pos);
    seen.num("places", places);
    let orders = editor
        .molecule
        .bonds
        .iter()
        .map(|b| format!("{:?}", b.order));
    seen.set("bonds", orders.collect::<Vec<_>>().join(" "));
    seen.set(
        "selected",
        format!(
            "{} atoms {} bonds",
            editor.selected_atoms.len(),
            editor.selected_bonds.len()
        ),
    );
    seen.num("zoom", [editor.zoom]);
    seen.num("pan", [editor.pan.x, editor.pan.y]);
    seen.set(
        "history",
        format!(
            "{} undo {} redo",
            editor.undo_stack.len(),
            editor.redo_stack.len()
        ),
    );
    seen.set("unsaved", doc.has_unsaved_work());
}

fn menu(menu: &str, item: &str) -> Script {
    Script::new()
        .click(At::role(Role::Button, menu))
        .wait(2)
        .click(item)
}

fn chord(modifiers: Modifiers, key: Key) -> Script {
    Script::new().hold(modifiers).key(key).hold(Modifiers::NONE)
}

fn table(what: &str, suite: &Suite<OpenDrawApp>) {
    println!("### {what}\n\n{}", suite.effort_table(&Pace::default()));
}

#[test]
fn drawing() {
    let mut suite = suite("drawing");
    suite.play("a bond", start(), bond().wait(20));
    suite.play(
        "a bond, then its end made O",
        start(),
        bond()
            .wait(20)
            .click(At::role(Role::Button, "O"))
            .click(At::from(B).within([30.0, 30.0])),
    );
    suite.play(
        "a benzene ring",
        start(),
        Script::new()
            .click("Benzene ring")
            .click(At::from(FREE).within([60.0, 60.0])),
    );
    suite.play(
        "an atom erased",
        drawn(),
        Script::new()
            .click("Eraser")
            .click(At::from(B).within([30.0, 30.0])),
    );
    suite.play(
        "a bond made double by the palette",
        drawn(),
        Script::new()
            .click("Double bond")
            .click(At::from(A + (B - A) / 2.0).within([45.0, 16.0])),
    );
    table("drawing", &suite);
    suite.check();
}

#[test]
fn undo_three_ways() {
    let mut suite = suite("undo");
    let back = Script::new().part("undo", Script::new());
    let ways = [
        ("button", Script::new().click("Undo (Ctrl+Z)")),
        ("menu", menu("Edit", "Undo Ctrl+Z")),
        ("keys", chord(scripts::CTRL, Key::Z)),
    ];
    suite.play_all(back.variants("undo", ways), drawn);
    let undone = || {
        let mut app = drawn();
        app.state_mut().docs[0].editor.undo();
        app.run_steps(3);
        app
    };
    let again = Script::new().part("redo", Script::new());
    let ways = [
        ("button", Script::new().click("Redo (Ctrl+Y)")),
        ("menu", menu("Edit", "Redo Ctrl+Y")),
        ("Ctrl+Y", chord(scripts::CTRL, Key::Y)),
        (
            "Ctrl+Shift+Z",
            chord(scripts::CTRL | Modifiers::SHIFT, Key::Z),
        ),
    ];
    suite.play_all(again.variants("redo", ways), undone);
    table("undo", &suite);
    suite.check();
}

#[test]
fn fit_and_clean_up() {
    let mut suite = suite("fit");
    let fit = Script::new().part("fit", Script::new());
    let ways = [
        ("button", Script::new().click("Fit to window")),
        ("menu", menu("View", "Fit to window Ctrl+0")),
        ("keys", chord(scripts::CTRL, Key::Num0)),
    ];
    suite.play_all(fit.variants("fit", ways), drawn);
    let clean = Script::new().part("clean up", Script::new());
    let ways = [
        ("button", settled(Script::new().click("Clean up"))),
        ("menu", settled(menu("Structure", "Clean up"))),
    ];
    suite.play_all(clean.variants("clean up", ways), drawn);
    // Nothing moves: is there something to undo?
    suite.play("clean up what is tidy, then Ctrl+Z", drawn(), {
        let clean = settled(Script::new().click("Clean up")).wait(20);
        clean.then(chord(scripts::CTRL, Key::Z))
    });
    table("fit", &suite);
    suite.check();
}

#[test]
fn selecting() {
    let mut suite = suite("selecting");
    let atom = |at: Pos2| At::from(at).within([30.0, 30.0]);
    let select = || Script::new().click("Select");
    // A lasso: from empty canvas, round both atoms.
    let round = [(180.0, 0.0), (0.0, 110.0), (-180.0, 0.0), (0.0, -100.0)].map(|(x, y)| vec2(x, y));
    let around = || {
        select()
            .move_to(pos2(350.0, 450.0))
            .drag(egui::PointerButton::Primary, &round)
    };
    let (corner, opposite) = (pos2(350.0, 450.0), pos2(530.0, 560.0));
    suite.play("a straight drag across both", drawn(), {
        select().drag_to(corner, opposite, 6)
    });
    suite.play("a rectangle with Ctrl", drawn(), {
        select()
            .hold(scripts::CTRL)
            .drag_to(corner, opposite, 6)
            .then(valued(Script::new()))
            .hold(Modifiers::NONE)
    });
    suite.play("one, and another with Shift", drawn(), {
        select()
            .click(atom(A))
            .then(valued(Script::new()))
            .wait(20)
            .hold(Modifiers::SHIFT)
            .click(atom(B))
            .then(valued(Script::new()))
            .hold(Modifiers::NONE)
    });
    suite.play(
        "around, then Escape",
        drawn(),
        valued(around()).wait(20).key(Key::Escape),
    );
    suite.play(
        "around, then Delete",
        drawn(),
        valued(around()).wait(20).key(Key::Delete),
    );
    suite.play(
        "around, then moved",
        drawn(),
        valued(
            valued(around())
                .wait(20)
                .drag_to(atom(A), pos2(460.0, 620.0), 6),
        ),
    );
    suite.play(
        "a click on nothing",
        drawn(),
        valued(around()).wait(20).click(FREE),
    );
    table("selecting", &suite);
    suite.check();
}

#[test]
fn canvas_mouse() {
    let mut suite = suite("mouse").widgets(false);
    suite.play_all(scripts::mouse(FREE), drawn);
    suite.check();
}

#[test]
fn canvas_trackpad() {
    let mut suite = suite("trackpad").widgets(false);
    suite.play_all(scripts::trackpad(FREE), drawn);
    suite.check();
}

#[test]
fn documents() {
    let mut suite = suite("documents");
    let close = Script::new().part("close", Script::new());
    let ways = [
        ("tab", Script::new().click("Close (unsaved changes)")),
        ("menu", menu("File", "Close Ctrl+W")),
        ("keys", chord(scripts::CTRL, Key::W)),
    ];
    let asked = close
        .clone()
        .expect("Don't save")
        .part("answer", Script::new());
    let cancel = asked.clone().with("answer", Script::new().click("Cancel"));
    let discard = asked.with("answer", Script::new().click("Don't save"));
    for (answer, script) in [("cancelled", cancel), ("discarded", discard)] {
        let named = script.variants("close", ways.clone());
        suite.play_all(
            named
                .into_iter()
                .map(|(n, s)| (format!("{n}, {answer}"), s)),
            drawn,
        );
    }
    suite.play("close an empty one", start(), chord(scripts::CTRL, Key::W));
    suite.play(
        "a second one",
        drawn(),
        Script::new().click("+").wait(20).click(pos2(120.0, 96.0)),
    );
    table("documents", &suite);
    suite.check();
}

#[test]
fn views() {
    let mut suite = suite("views").repaints(true);
    suite.play("2D, assembly and back", drawn(), {
        Script::new().click("Assembly").wait(20).click("2D")
    });
    suite.play("empty: 3D and back", start(), {
        Script::new().click(pos2(1173.0, 50.0)).wait(20).click("2D")
    });
    suite.play("the right panel", drawn(), {
        let folded = Script::new()
            .click("Collapse panel")
            .expect_gone("Collapse panel");
        folded
            .wait(20)
            .click("Open the 2D structure panel")
            .expect("Collapse panel")
    });
    suite.play("the panel's tabs", drawn(), {
        Script::new()
            .click("Design")
            .wait(20)
            .click("Layout")
            .wait(20)
            .click("Analysis")
    });
    suite.check();
}

/// Each widget there is at the start, clicked.
#[test]
fn every_widget() {
    let mut suite = suite("every_widget");
    let played = scripts::every_click_but(&start(), is_unsafe);
    let names: Vec<_> = played.iter().map(|(n, _)| n.clone()).collect();
    suite.play_all(
        played
            .into_iter()
            .map(|(name, script)| (name, settled(script))),
        start,
    );
    for name in names {
        if let Some(side) = suite.effort(&name).smallest().filter(|side| *side < 24.0) {
            println!("small: {side:5.1} {name}");
        }
    }
    suite.check();
}

/// Each item of each menu, clicked with a bond drawn.
#[test]
fn every_menu_item() {
    let mut suite = suite("every_menu_item");
    for name in [
        "File",
        "Edit",
        "View",
        "Structure",
        "Format",
        "Reaction",
        "3D",
        "Tools",
        "Help",
    ] {
        let at = match name {
            "3D" => At::from(pos2(467.5, 13.0)),
            _ => At::from(name),
        };
        let open = Script::new().click(at).wait(3);
        for (item, script) in scripts::every_click_after(drawn(), &open, is_unsafe) {
            // What tells that it runs comes a frame late, so wait for what it gives.
            let script = match item.contains("Generate 3D") {
                true => script.wait_for("Generated the 3D model (C2H6, 8 atoms)"),
                false => script,
            };
            suite.play(format!("{name} > {item}"), drawn(), settled(script));
        }
    }
    suite.check();
}
