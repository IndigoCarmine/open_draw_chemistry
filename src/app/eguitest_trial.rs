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

use chembuider_rs::molecule::ReactionTable;
use chembuider_rs::molecule::reaction_table::TableState;
use chembuider_rs::reaction::{BlockKind, CellRef, REACTANT_ROWS, TableBlock};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2, pos2, vec2};
use eguitest::egui_kittest::kittest::Queryable as _;
use eguitest::{At, Harness, Pace, Script, Seen, Suite, Widget, harness, scripts};

use super::*;

#[cfg(not(windows))]
mod chlorophyll;
#[cfg(not(windows))]
mod cost;
pub(super) mod coverage;
mod fragment_names;
#[cfg(not(windows))]
mod gallate;
mod keys_2d;
mod labels;
mod over_arrow;
#[cfg(feature = "ui-pictures")]
mod readme;
#[cfg(feature = "ui-pictures")]
mod ux;

type App = Harness<'static, OpenDrawApp>;

/// Widgets not to be clicked by the scripts that click all there are, by the start of their
/// names: a file dialog would stop the test, and the clipboard is the real one.
const UNSAFE: [&str; 18] = [
    "Open",
    "Save",
    "Cut",
    "Copy",
    "Paste",
    "Export",
    "Import",
    "Add as a monomer",
    "Add from file",
    "Load an assembly",
    "What is shown",
    "2D figure",
    "3D model…",
    "Assembly…",
    "Conformer search results",
    "Dimer search results",
    "Scan results",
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
    start_at(1.0)
}

/// [`start`] on a screen of so many pixels to a point.
fn start_at(scale: f32) -> App {
    let mut app = harness()
        .with_size([1280.0, 900.0])
        .with_pixels_per_point(scale)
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
    // Dropped with the suite: did it run the commands that the ledger says it does?
    let claims = coverage::Claims::of(file);
    Suite::new(
        env!("CARGO_MANIFEST_DIR"),
        &format!("tests/data/eguitest/{file}.txt"),
    )
    .observe(see)
    .leave_out(move |widget| {
        let _ = &claims;
        is_late(widget)
    })
}

/// For scripts that select whole structures: what the panel then says of them comes from a thread,
/// in a frame that is another each time. What is drawn is compared, the widgets are not, and
/// scripts are to say themselves how many frames to wait for that.
fn drawing_only(file: &str) -> Suite<OpenDrawApp> {
    suite(file).widgets(false).settle(0)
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

/// Where the two buttons called "3D" are, which the name alone does not tell apart: the menu, and
/// under it the view switch. Looked up, since the menus are elsewhere on every OS (see
/// `icons::brand`).
fn three_d_buttons(app: &App) -> [Pos2; 2] {
    let mut found: Vec<_> = app
        .query_all_by_role_and_label(Role::Button, "3D")
        .map(|button| button.rect().center())
        .collect();
    found.sort_by(|a, b| a.y.total_cmp(&b.y));
    found
        .try_into()
        .expect("the 3D menu and the 3D of the view switch")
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

/// How long a bond is, in the drawing's own units.
const BOND: f32 = 1.5;
/// Half as high as a ring that lies on a side.
const RING: f32 = BOND * 0.866_025_4;

/// Each as its benzene ring may be drawn: the double bonds one way, or the other.
const QUINAZOLINEDIONE: [&str; 2] = ["O=C1NC(=O)C2=CC=CC=C2N1", "O=C1NC(=O)C2=C(N1)C=CC=C2"];
const AMINOBENZOIC_ACID: [&str; 2] = ["OC(=O)C1=CC=CC=C1N", "OC(=O)C1=C(N)C=CC=C1"];
const UREA: [&str; 1] = ["NC(=O)N"];

/// Whether `molecule` is the one that all of `meant` are. A formula would not tell isomers apart.
#[track_caller]
fn assert_drawn(molecule: &chembuider_rs::Molecule, meant: &[&str]) {
    let config = Config::default();
    let smiles = |molecule: &_| crate::smiles::compute(molecule, &config).expect("a SMILES");
    let drawn = smiles(molecule);
    let same = |text: &&str| smiles(&crate::mechanism::testkit::molecule(text)) == drawn;
    assert!(meant.iter().any(same), "{drawn} is none of {meant:?}");
}

/// Quinazoline-2,4(1H,3H)-dione drawn with the palette, the middle of its benzene ring at `x` `y`
/// of the drawing. `at` tells where on the screen a place of the drawing is.
fn quinazolinedione(at: impl Fn(f32, f32) -> Pos2, x: f32, y: f32) -> Script {
    let atom = |dx: f32, dy: f32| At::from(at(x + dx, y + dy)).within([30.0, 30.0]);
    // The other ring lies over the bond at the upper right of the benzene.
    let (n1, c2) = (atom(2.0 * BOND, 0.0), atom(2.5 * BOND, -RING));
    let (n3, c4) = (atom(2.0 * BOND, -2.0 * RING), atom(BOND, -2.0 * RING));
    let fused = At::from(at(x + 0.75 * BOND, y - RING / 2.0)).within([16.0, 16.0]);
    Script::new()
        .click("Benzene ring")
        .click(At::from(at(x, y)).within([60.0, 60.0]))
        .wait(20)
        .click("Cyclohexane")
        .click(fused)
        .wait(20)
        .move_to(n1)
        .wait(2)
        .key(Key::N)
        .wait(2)
        .move_to(n3)
        .wait(2)
        .key(Key::N)
        .wait(2)
        .click(At::role(Role::Button, "O"))
        .click("Double bond")
        .drag_to(c2, atom(3.5 * BOND, -RING), 6)
        .wait(20)
        .drag_to(c4, atom(BOND / 2.0, -3.0 * RING), 6)
        .wait(20)
}

/// 2-Aminobenzoic acid drawn with the palette, the middle of its ring at `x` `y`.
fn aminobenzoic_acid(at: impl Fn(f32, f32) -> Pos2, x: f32, y: f32) -> Script {
    let atom = |dx: f32, dy: f32| At::from(at(x + dx, y + dy)).within([30.0, 30.0]);
    let pick = |element: &str, bond: &str| {
        Script::new()
            .click(At::role(Role::Button, element))
            .click(bond)
    };
    let carboxyl = atom(BOND, -2.0 * RING);
    Script::new()
        .click("Benzene ring")
        .click(At::from(at(x, y)).within([60.0, 60.0]))
        .wait(20)
        .then(pick("N", "Single bond"))
        .drag_to(atom(BOND, 0.0), atom(2.0 * BOND, 0.0), 6)
        .wait(20)
        .then(pick("C", "Single bond"))
        .click(atom(BOND / 2.0, -RING))
        .wait(20)
        .then(pick("O", "Double bond"))
        .drag_to(carboxyl.clone(), atom(BOND / 2.0, -3.0 * RING), 6)
        .wait(20)
        .then(pick("O", "Single bond"))
        .drag_to(carboxyl, atom(2.0 * BOND, -2.0 * RING), 6)
        .wait(20)
}

/// Urea drawn with the palette, its carbon at `x` `y`.
fn urea(at: impl Fn(f32, f32) -> Pos2, x: f32, y: f32) -> Script {
    let atom = |dx: f32, dy: f32| At::from(at(x + dx, y + dy)).within([30.0, 30.0]);
    let carbon = atom(0.0, 0.0);
    Script::new()
        .click(At::role(Role::Button, "C"))
        .click("Single bond")
        .click(carbon.clone())
        .wait(20)
        .click(At::role(Role::Button, "O"))
        .click("Double bond")
        .drag_to(carbon.clone(), atom(0.0, -BOND), 6)
        .wait(20)
        .click(At::role(Role::Button, "N"))
        .click("Single bond")
        .drag_to(carbon.clone(), atom(-RING, BOND / 2.0), 6)
        .wait(20)
        .drag_to(carbon, atom(RING, BOND / 2.0), 6)
        .wait(20)
}

/// These keys one after the other: arrows, `_` for Space, and what is typed, capitals with Shift.
fn keys(typed: &str) -> Script {
    typed.chars().fold(Script::new(), |script, c| {
        let key = match c {
            '←' => Key::ArrowLeft,
            '→' => Key::ArrowRight,
            '↑' => Key::ArrowUp,
            '↓' => Key::ArrowDown,
            '_' => Key::Space,
            _ => Key::from_name(&c.to_uppercase().to_string()).expect("a key"),
        };
        let held = match c.is_uppercase() {
            true => Modifiers::SHIFT,
            false => Modifiers::NONE,
        };
        script.then(chord(held, key)).wait(2)
    })
}

/// Turns the wheel this many notches, for room on the page.
fn zoom_out(app: &mut App, notches: usize) {
    let (wheel, line) = (egui::MouseWheelSource::Wheel, egui::MouseWheelUnit::Line);
    let out = |script: Script, _| {
        script
            .wheel(wheel, line, egui::TouchPhase::Move, vec2(0.0, -1.0))
            .wait(20)
    };
    (0..notches)
        .fold(Script::new().move_to(FREE).hold(scripts::CTRL), out)
        .hold(Modifiers::NONE)
        // Off the page again: the keys would work on what the pointer is over.
        .move_to(At::from("Fit to window"))
        .wait(2)
        .run(app);
}

/// Where on the screen a place of the drawing is now. It moves the pointer over the canvas, which
/// the editor then tells the place of.
fn page(app: &mut App) -> impl Fn(f32, f32) -> Pos2 + use<> {
    Script::new().move_to(FREE).wait(2).run(app);
    let editor = &app.state().docs[0].editor;
    let [x0, y0] = editor.last_mouse_mol;
    let scale = editor.zoom * chembuider_rs::widget::SCALE_FACTOR;
    move |x, y| FREE + vec2(x - x0, y - y0) * scale
}

/// The first arrow of a drawing.
#[track_caller]
fn the_arrow(molecule: &chembuider_rs::Molecule) -> &chembuider_rs::molecule::PageArrow {
    let mut arrows = molecule.objects.iter().filter_map(|o| o.as_arrow());
    arrows.next().expect("an arrow")
}

/// The reaction table of the drawing, if it has one.
fn reaction_table(app: &OpenDrawApp) -> Option<&ReactionTable> {
    let objects = &app.docs[0].editor.molecule.objects;
    objects.iter().find_map(|object| object.as_table())
}

/// What the reaction table says, a row each: what it is of, and its value for each structure.
fn table_rows(app: &OpenDrawApp) -> Vec<(String, String)> {
    let Some(table) = reaction_table(app) else {
        return Vec::new();
    };
    let state = TableState::of(&app.docs[0].editor.molecule, table);
    let rows_of = |block: TableBlock| {
        let title = block.title;
        let columns = block.columns;
        block
            .row_labels
            .into_iter()
            .enumerate()
            .map(move |(row, label)| {
                let values: Vec<_> = columns.iter().map(|column| column[row].plain()).collect();
                (format!("{title} {label}"), values.join(" | "))
            })
    };
    state.blocks().into_iter().flat_map(rows_of).collect()
}

/// Where the value of `row` is in the table for the reactant `column`, as it is drawn now.
fn reactant_cell(app: &App, column: usize, row: &str) -> At {
    let row = REACTANT_ROWS.iter().position(|label| *label == row);
    let cell = CellRef::new(BlockKind::Reactants, column, row.expect("a row"));
    let editor = &app.state().docs[0].editor;
    let table = reaction_table(app.state()).expect("a table").id;
    let screen = app.ctx.content_rect();
    let mut found = egui::Rect::NOTHING;
    for y in (0..screen.height() as usize).step_by(2) {
        for x in (0..screen.width() as usize).step_by(4) {
            let at = pos2(x as f32, y as f32);
            if editor.table_cell_at(table, at) == Some(cell) {
                found.extend_with(at);
            }
        }
    }
    assert!(found.is_positive(), "{cell:?} is not on the screen");
    At::from(found.center()).within(found.size())
}

/// Quinazoline-2,4(1H,3H)-dione drawn as a user would, then made 3D from the menu.
#[test]
fn quinazolinedione_to_3d() {
    let mut suite = suite("quinazolinedione");
    let mut app = start();
    let [menu_3d, _] = three_d_buttons(&app);
    let at = page(&mut app);
    let script = quinazolinedione(at, -1.0, 0.5)
        .click(menu_3d)
        .wait(3)
        .click("Generate 3D from 2D ")
        .wait_for("Generated the 3D model (C8H6N2O2, 18 atoms)");
    let app = suite.play("drawn, then made 3D", app, settled(script));

    assert_drawn(&app.state().docs[0].editor.molecule, &QUINAZOLINEDIONE);
    assert_eq!(app.state().view, ViewMode::ThreeD);
    table("quinazolinedione", &suite);
    suite.check();
}

/// 2-Aminobenzoic acid + urea -> quinazolinedione, and the table of its amounts: once drawn with
/// the palette, and once with the keys as far as there are any. An arrow, the "+" and the table
/// have none.
#[test]
fn quinazolinedione_from_aminobenzoic_acid() {
    /// Weighed out, and how much urea to each of it: one, as the equation has it. In the lab it
    /// is often more.
    const ACID_MASS: &str = "1.00g";
    const UREA_EQUIVALENTS: &str = "1.00";

    let mut suite = suite("quinazolinedione_synthesis").observe(|app, seen| {
        see(app, seen);
        let objects = &app.docs[0].editor.molecule.objects;
        let arrows = objects.iter().filter(|o| o.as_arrow().is_some()).count();
        let texts = objects.iter().filter_map(|o| o.as_text());
        seen.set("arrows", arrows);
        seen.set(
            "texts",
            texts.map(|t| t.text.as_str()).collect::<Vec<_>>().join(" "),
        );
        for (what, values) in table_rows(app) {
            seen.set(&what, values);
        }
    });

    // All of it on the page: three notches out.
    let mut app = start();
    zoom_out(&mut app, 3);
    let at = page(&mut app);
    let palette = aminobenzoic_acid(&at, -12.0, 0.0)
        .then(urea(&at, -3.5, -1.0))
        .then(quinazolinedione(&at, 6.2, 0.0));
    let app_of_palette = suite.play("palette: the structures", app, palette);

    // Space leaves the structure, and the arrows then move where the next begins.
    let typed = keys("ca12←1o↓→↓↓1n")
        .then(keys("_→→→→→→↑c2↑1n↓↓1n"))
        .then(keys("_→→→→→→→↓ca6←N←2→↑N→2"));
    let app_of_keys = suite.play("keys: the structures", start(), typed);

    let button = Script::new().click("Fit to window");
    let key = chord(scripts::CTRL, Key::Num0);
    // Where the "+" is, and the arrow from and to.
    let ways = [
        ("palette", app_of_palette, button, [-7.5, -0.3, 3.7]),
        ("keys", app_of_keys, key, [4.4, 11.4, 14.6]),
    ];
    let mut tables = Vec::new();
    for (way, app, fit, [plus, tail, head]) in ways {
        let mut app = suite.play(format!("{way}: all in sight"), app, fit.clone().wait(20));
        let at = page(&mut app);
        let line = -RING;
        let equation = Script::new()
            .click("Reaction arrow")
            .drag_to(at(tail, line), at(head, line), 6)
            .wait(20)
            .click("Text")
            .click(at(plus, line))
            .wait(2)
            .type_text("+")
            .key(Key::Enter)
            .wait(20)
            .click("Insert reaction table")
            .wait(20)
            .then(fit)
            .wait(20);
        let mut app = suite.play(format!("{way}: the equation and its table"), app, equation);

        for (column, row, amount) in [
            (0, "Sample Mass", ACID_MASS),
            (1, "Equivalents", UREA_EQUIVALENTS),
        ] {
            // Looked up each time: the columns are as wide as what is in them.
            let cell = reactant_cell(&app, column, row);
            let typed = Script::new()
                .click(cell.clone())
                .click(cell)
                .wait(2)
                .type_text(amount)
                .key(Key::Enter)
                .wait(20);
            app = suite.play(format!("{way}: {row} {amount}"), app, settled(typed));
        }

        let molecule = &app.state().docs[0].editor.molecule;
        let columns = molecule.reaction_table_columns(reaction_table(app.state()).unwrap());
        let [acid, urea] = &columns.reactants[..] else {
            panic!("{way}: {} reactants", columns.reactants.len());
        };
        let [product] = &columns.products[..] else {
            panic!("{way}: {} products", columns.products.len());
        };
        assert_drawn(&molecule.substructure(acid), &AMINOBENZOIC_ACID);
        assert_drawn(&molecule.substructure(urea), &UREA);
        assert_drawn(&molecule.substructure(product), &QUINAZOLINEDIONE);
        tables.push(table_rows(app.state()));
    }
    for (what, values) in &tables[0] {
        println!("{what}: {values}");
    }
    assert_eq!(tables[0], tables[1], "both ways give the same table");
    table("quinazolinedione_synthesis", &suite);
    suite.check();
}

/// What a copy of the selection puts on the clipboard, pasted as Cmd+V gives it to the editor.
///
/// Not by Ctrl+C: that writes to the clipboard of whoever runs the tests. Not on Windows, where
/// the app answers the event by reading the real one.
#[cfg(not(windows))]
fn paste_copied(app: &App) -> Script {
    let copied = app.state().docs[0].editor.copy_to_string();
    let copied = copied.expect("something to copy");
    Script::new().events(vec![egui::Event::Paste(copied)])
}

/// A structure copied and pasted is there twice, and the paste is one step to undo.
#[cfg(not(windows))]
#[test]
fn copy_and_paste() {
    let mut suite = drawing_only("copy_and_paste");
    let app = start();
    let app = suite.play("a benzene by keys, all selected", app, {
        keys("ca").then(chord(scripts::CTRL, Key::A)).wait(2)
    });
    let paste = paste_copied(&app).wait(20);
    let app = suite.play("pasted", app, paste);
    let ring = "C1=CC=CC=C1";
    let molecule = &app.state().docs[0].editor.molecule;
    let rings = chembuider_rs::molecule::reaction_table::structures(molecule);
    assert_eq!(rings.len(), 2);
    for atoms in &rings {
        assert_drawn(&molecule.substructure(atoms), &[ring]);
    }
    let app = suite.play(
        "pasted, then undone",
        app,
        chord(scripts::CTRL, Key::Z).wait(20),
    );
    assert_drawn(&app.state().docs[0].editor.molecule, &[ring]);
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
    // A tab has no name of its own, but what closes it has: the title is left of that.
    let first = At::from("Close (unsaved changes)").offset(vec2(-46.0, 0.0));
    suite.play(
        "a second one",
        drawn(),
        Script::new().click("+").wait(20).click(first),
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
    let empty = start();
    let [_, view_3d] = three_d_buttons(&empty);
    suite.play("empty: 3D and back", empty, {
        Script::new().click(view_3d).wait(20).click("2D")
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
    // The list of fonts is what the computer has.
    let mut suite = suite("every_widget").leave_out(|widget| {
        let path = widget.path();
        path.starts_with("ComboBox \"Font (") && path.contains(" / ")
    });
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
    let [menu_3d, _] = three_d_buttons(&drawn());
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
            "3D" => At::from(menu_3d),
            _ => At::from(name),
        };
        let open = Script::new().click(at).wait(3);
        for (item, script) in scripts::every_click_after(drawn(), &open, is_unsafe) {
            // What tells that it runs comes a frame late, so wait for what it gives.
            let script = match item.contains("Generate 3D") {
                true => script.wait_for("Generated the 3D model (C2H6, 8 atoms)"),
                false => script,
            };
            // The window opens under the pointer, which is elsewhere in it on Windows (see
            // `three_d_buttons`): on a text or beside it.
            let script = match item.contains("Manage fragments") {
                true => script.move_to(FREE),
                false => script,
            };
            suite.play(format!("{name} > {item}"), drawn(), settled(script));
        }
    }
    suite.check();
}
