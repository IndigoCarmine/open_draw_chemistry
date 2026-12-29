//! The keys of the drawing, and the mouse with a modifier held: sections 2.2, 2.6 and 2.7 of
//! `docs/KEYS.md`. The clipboard's keys are left out, since they are the real one's: see
//! [`copy_and_paste`](super::copy_and_paste).
//!
//! Each script is followed by what must have come of it, taken from the documentation: a key that
//! did nothing must not pass because its record says so too.

use std::collections::HashSet;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use chembuider_rs::molecule::BondStereo;
use chembuider_rs::molecule::cleanup::{CleanupEngine, CleanupJob, CleanupRun};
use chembuider_rs::widget::Tool;
use chembuider_rs::{BondOrder, ChemStructEditor, Molecule};
use egui::{Event, PointerButton};

use super::*;

/// More frames than the view takes to get to where Ctrl+0 sends it.
const GLIDE: usize = 60;

/// Off the canvas, where no key is meant for what is under the pointer.
const AWAY: &str = "Fit to window";

fn editor(app: &App) -> &ChemStructEditor {
    &app.state().docs[0].editor
}

/// [`see`], and what the keyboard is aimed at.
fn see_keys(app: &OpenDrawApp, seen: &mut Seen) {
    see(app, seen);
    let editor = &app.docs[0].editor;
    let molecule = &editor.molecule;
    let atom = |id: u32| molecule.atoms.iter().position(|a| a.id == id);
    let bond = |id: u32| molecule.bonds.iter().position(|b| b.id == id);
    let is = |what: Option<usize>| what.map_or("none".to_owned(), |n| format!("#{n}"));
    seen.set("hotspot", is(editor.hotspot_atom.and_then(atom)));
    seen.set("bond target", is(editor.hotspot_bond.and_then(bond)));
    let kinds: Vec<_> = molecule
        .bonds
        .iter()
        .map(|b| format!("{:?}", b.stereo))
        .collect();
    seen.set("kinds", kinds.join(" "));
    let texts = molecule.objects.iter().filter_map(|o| o.as_text());
    let texts: Vec<_> = texts.map(|t| format!("{:?}", t.text)).collect();
    seen.set("texts", texts.join(" "));
    seen.set(
        "objects",
        format!(
            "{} and {} selected",
            molecule.objects.len(),
            editor.selected_objects.len()
        ),
    );
    seen.set("box", open_box(editor));
    let ran = coverage::take_ran();
    if !ran.is_empty() {
        seen.set("ran", ran.join(" "));
    }
}

/// The input box that is open, and what is in it.
fn open_box(editor: &ChemStructEditor) -> String {
    if let Some((_, text)) = &editor.label_edit {
        format!("label {text:?}")
    } else if let Some(edit) = &editor.text_edit {
        format!("text {:?}", edit.text)
    } else if let Some(edit) = &editor.table_edit {
        format!("cell {:?}", edit.text)
    } else if editor.is_rotate_input_open() {
        "angle".to_owned()
    } else {
        "none".to_owned()
    }
}

fn keys_suite(file: &str) -> Suite<OpenDrawApp> {
    drawing_only(file).observe(see_keys)
}

/// The app as it first starts, with the right panel folded up. That grows when a structure is
/// selected, and again with what a thread finds out about it, and the canvas and all that is drawn
/// moves aside for it: no place on the page would hold for long.
fn start() -> App {
    let mut app = super::start();
    let fold = Script::new().click("Collapse panel");
    fold.expect_gone("Collapse panel").wait(20).run(&mut app);
    app
}

/// A new app in which these keys have been typed.
fn after(typed: &str) -> App {
    let mut app = start();
    keys(typed).wait(2).run(&mut app);
    app
}

/// The middle of the canvas, where the drawing's 0 0 is until the view is moved.
///
/// The app that tells runs in a thread of its own: the commands that a test has run are noted by
/// thread, and only the test that asks first would have those of this app among its own.
fn canvas_center() -> Pos2 {
    static CENTER: OnceLock<Pos2> = OnceLock::new();
    *CENTER.get_or_init(|| {
        let told = std::thread::spawn(|| page(&mut start())(0.0, 0.0));
        told.join().expect("the app starts")
    })
}

/// Where on the screen a place of the drawing is, without moving the pointer there as [`page`]
/// does.
fn on_screen(app: &App, place: [f32; 2]) -> Pos2 {
    editor(app).mol_to_screen(place, canvas_center())
}

fn places(app: &App) -> Vec<[f32; 2]> {
    editor(app).molecule.atoms.iter().map(|a| a.pos).collect()
}

fn atom(app: &App, n: usize) -> At {
    At::from(on_screen(app, places(app)[n])).within([20.0, 20.0])
}

/// The middle of a bond.
fn bond_at(app: &App, n: usize) -> At {
    let molecule = &editor(app).molecule;
    let bond = &molecule.bonds[n];
    let [a, b] = [bond.begin, bond.end].map(|id| molecule.atom_by_id(id).unwrap().pos);
    At::from(on_screen(app, middle(&[a, b]))).within([16.0, 16.0])
}

fn middle(places: &[[f32; 2]]) -> [f32; 2] {
    let n = places.len() as f32;
    [0, 1].map(|i| places.iter().map(|p| p[i]).sum::<f32>() / n)
}

fn over(at: At) -> Script {
    Script::new().move_to(at).wait(1)
}

fn away() -> Script {
    over(At::from(AWAY))
}

fn elements(app: &App) -> String {
    let atoms = editor(app).molecule.atoms.iter();
    atoms
        .map(|a| a.element.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

fn history(app: &App) -> usize {
    editor(app).undo_stack.len()
}

/// Which atoms are selected, by their places in the drawing's list.
fn selected(app: &App) -> Vec<usize> {
    let editor = editor(app);
    let atoms = editor.molecule.atoms.iter().enumerate();
    atoms
        .filter(|(_, a)| editor.selected_atoms.contains(&a.id))
        .map(|(n, _)| n)
        .collect()
}

fn hotspot(app: &App) -> Option<usize> {
    let editor = editor(app);
    let id = editor.hotspot_atom?;
    editor.molecule.atoms.iter().position(|a| a.id == id)
}

/// Which bond the keyboard is aimed at.
fn target(app: &App) -> Option<usize> {
    let editor = editor(app);
    let id = editor.hotspot_bond?;
    editor.molecule.bonds.iter().position(|b| b.id == id)
}

fn texts(app: &App) -> Vec<String> {
    let objects = &editor(app).molecule.objects;
    let texts = objects.iter().filter_map(|o| o.as_text());
    texts.map(|t| t.text.clone()).collect()
}

/// A text put on the page with the Text tool, which stays chosen.
fn text(at: impl Into<At>, typed: &str) -> Script {
    Script::new()
        .click("Text")
        .click(at)
        .wait(2)
        .type_text(typed)
        .key(Key::Enter)
        .wait(20)
}

/// That the drawing is in the middle of the canvas, about as large as it is drawn at first.
#[track_caller]
fn assert_in_sight(app: &App) {
    let at = on_screen(app, middle(&places(app)));
    let off = at.distance(canvas_center());
    let zoom = editor(app).zoom;
    assert!(
        off < 30.0 && zoom > 0.99,
        "{off} from the middle, zoom {zoom}"
    );
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// That all have moved by this much, and nothing else.
#[track_caller]
fn assert_moved(before: &[[f32; 2]], after: &[[f32; 2]], by: [f32; 2]) {
    assert_eq!(before.len(), after.len());
    for (a, b) in before.iter().zip(after) {
        let moved = [b[0] - a[0], b[1] - a[1]];
        assert!(
            close(moved[0], by[0]) && close(moved[1], by[1]),
            "moved by {moved:?}, not {by:?}"
        );
    }
}

/// By how many degrees all have been turned about their middle, clockwise on the screen.
#[track_caller]
fn turned(before: &[[f32; 2]], after: &[[f32; 2]]) -> f32 {
    let (from, to) = (middle(before), middle(after));
    assert!(
        close(from[0], to[0]) && close(from[1], to[1]),
        "the middle has moved from {from:?} to {to:?}"
    );
    let direction = |p: &[f32; 2]| (p[1] - from[1]).atan2(p[0] - from[0]).to_degrees();
    let by = |(a, b): (&[f32; 2], &[f32; 2])| (direction(b) - direction(a)).rem_euclid(360.0);
    let mut turns = before.iter().zip(after).map(by);
    let first = turns.next().unwrap();
    assert!(turns.all(|turn| (turn - first).abs() < 0.2), "not a turn");
    first
}

/// The tools of the palette, one of each kind.
const TOOLS: [&str; 7] = [
    "Single bond",
    "Select",
    "Eraser",
    "Reaction arrow",
    "Curly arrow",
    "Text",
    "3D rotate",
];

/// The keys of docs/KEYS.md "Atom keys": the molecule that each makes of the second carbon of
/// ethane, and how many hydrogens it draws, which tells OH from O.
const ATOM_KEYS: [(char, &str, usize); 46] = [
    ('0', "CCC", 0),
    ('1', "CCC", 0),
    ('z', "CCCC", 0),
    ('Z', "CCCCCC", 0),
    ('v', "CC1CC1", 0),
    ('4', "CC1CCC1", 0),
    ('u', "CC1CCC1", 0),
    ('5', "CC1CCCC1", 0),
    ('6', "CC1CCCCC1", 0),
    ('7', "CC1CCCCCC1", 0),
    ('8', "CC1CCCCCCC1", 0),
    ('a', "CC1=CC=CC=C1", 0),
    ('3', "CC1=CC=CC=C1", 0),
    ('P', "CC1=CC=CC=C1", 0),
    ('2', "CC=O", 0),
    ('e', "CCC", 0),
    ('A', "CC(=O)C", 0),
    ('E', "CC(=O)OC", 0),
    ('F', "CC(F)(F)F", 0),
    ('Q', "CC(=O)OC(C)(C)C", 0),
    ('y', "CC(=O)OC(C)(C)C", 0),
    ('H', "CC(=O)OCC1=CC=CC=C1", 0),
    ('o', "CO", 1),
    ('O', "CO", 0),
    ('q', "COC", 0),
    ('n', "CN", 1),
    ('w', "CN", 1),
    ('N', "CN", 0),
    ('9', "CN=[N+]=[N-]", 0),
    ('s', "CS", 1),
    ('S', "C[SiH3]", 3),
    ('p', "CP", 2),
    ('f', "CF", 0),
    ('C', "CCl", 0),
    ('l', "CCl", 0),
    ('b', "CBr", 0),
    ('i', "CI", 0),
    ('I', "CI", 0),
    ('h', "C", 1),
    ('d', "C[2H]", 0),
    ('B', "CB", 2),
    ('L', "C[Li]", 0),
    ('M', "C[Mg]Br", 0),
    ('+', "C[CH2+]", 0),
    ('=', "C[CH2+]", 0),
    ('-', "C[CH2-]", 0),
];

/// The keys marked ● there, and the element of the atom each puts where the pointer is.
const ELEMENT_KEYS: [(char, &str); 23] = [
    ('c', "C"),
    ('m', "C"),
    ('o', "O"),
    ('O', "O"),
    ('q', "O"),
    ('n', "N"),
    ('w', "N"),
    ('N', "N"),
    ('9', "N"),
    ('s', "S"),
    ('S', "Si"),
    ('p', "P"),
    ('f', "F"),
    ('C', "Cl"),
    ('l', "Cl"),
    ('b', "Br"),
    ('i', "I"),
    ('I', "I"),
    ('h', "H"),
    ('d', "D"),
    ('B', "B"),
    ('L', "Li"),
    ('M', "Mg"),
];

/// Each key of the table on an atom, which is the hotspot.
#[test]
fn atom_keys() {
    let mut suite = keys_suite("keys_atoms");
    for (key, meant, hydrogens) in ATOM_KEYS {
        let app = after("c1");
        let steps = history(&app);
        let app = suite.play(format!("{key} on an atom"), app, keys(&key.to_string()));
        let molecule = &editor(&app).molecule;
        if key == 'd' {
            // What reads the texts of `assert_drawn` knows no isotopes.
            let drawn = crate::smiles::compute(molecule, &Config::default());
            assert_eq!(drawn.as_deref(), Ok(meant));
        } else {
            assert_drawn(molecule, &[meant]);
        }
        let drawn = molecule.atoms.iter().filter(|a| a.element == "H").count();
        assert_eq!(drawn, hydrogens, "{key}: hydrogens");
        assert_eq!(history(&app), steps + 1, "{key} is one step to undo");
    }
    // A carbon made a carbon shows nothing.
    for key in ["c", "m"] {
        let app = suite.play(format!("{key} on an O"), after("c1O"), keys(key));
        assert_drawn(&editor(&app).molecule, &["CC"]);
    }
    let app = suite.play("a on an N keeps it", after("N"), keys("a"));
    assert_drawn(&editor(&app).molecule, &["C1=CC=NC=C1"]);
    for (key, rings) in [("a", 3), ("6", 3), ("5", 2)] {
        let again = key.repeat(rings);
        let app = suite.play(format!("{again}: ring by ring"), after("c"), keys(&again));
        let molecule = &editor(&app).molecule;
        let (bonds, drawn) = (molecule.bonds.len(), molecule.atoms.len());
        assert_eq!(bonds + 1 - drawn, rings, "rings of {again}");
    }
    // With the pointer at rest on an atom, the keys build on what the last one drew.
    for (typed, meant) in [
        ("1q", "C1=CC=CC=C1OC"),
        ("Zz", "C1=CC=CC=C1CCCCCC"),
        ("11", "C1=CC=CC=C1CC"),
        ("1a", "C1=CC=CC=C1C1=CC=CC=C1"),
    ] {
        let app = after("ca");
        let script = over(atom(&app, 3)).then(keys(typed));
        let app = suite.play(format!("{typed}, the pointer still"), app, script);
        assert_drawn(&editor(&app).molecule, &[meant]);
        assert_eq!(history(&app), 4, "{typed}: a step for each");
    }
    let app = after("ca");
    let script = over(atom(&app, 3))
        .then(keys("1"))
        .key(Key::Backtick)
        .wait(2)
        .type_text("NO2")
        .key(Key::Enter)
        .wait(3);
    let app = suite.play("1 and a label, the pointer still", app, script);
    assert_eq!(elements(&app), "C C C C C C NO_2");
    suite.check();
}

/// Each key that puts an atom where the pointer is, and those that do not.
#[test]
fn element_keys() {
    let mut suite = keys_suite("keys_elements");
    for (key, element) in ELEMENT_KEYS {
        let script = over(At::from(FREE)).then(keys(&key.to_string()));
        let app = suite.play(format!("{key} on the empty page"), start(), script);
        assert_eq!(elements(&app), element, "{key}");
        let at = on_screen(&app, places(&app)[0]);
        assert!(at.distance(FREE) < 1.0, "{key} is at {at}, not {FREE}");
        assert_eq!(hotspot(&app), Some(0), "{key}");
    }
    let marked = |key: &char| ELEMENT_KEYS.iter().any(|(k, _)| k == key);
    let others = ATOM_KEYS.iter().map(|k| k.0).filter(|key| !marked(key));
    let others: String = others.collect();
    let script = over(At::from(FREE)).then(keys(&others));
    let app = suite.play("the other atom keys on the empty page", start(), script);
    assert_eq!(elements(&app), "", "{others}");
    assert_eq!(history(&app), 0);
    suite.check();
}

enum BondKey {
    Kind(BondStereo),
    Order(BondOrder),
    Ring(&'static str),
}

/// The keys of docs/KEYS.md "Bond keys": what each does to a bond.
fn bond_key_table() -> [(char, BondKey); 22] {
    use BondKey::{Kind, Order, Ring};
    [
        ('1', Order(BondOrder::Single)),
        ('2', Order(BondOrder::Double)),
        ('3', Order(BondOrder::Triple)),
        ('w', Kind(BondStereo::WedgeUp)),
        ('W', Kind(BondStereo::WedgeDown)),
        ('h', Kind(BondStereo::WedgeDown)),
        ('H', Kind(BondStereo::Bold)),
        ('b', Kind(BondStereo::Bold)),
        ('B', Kind(BondStereo::Bold)),
        ('d', Kind(BondStereo::Dashed)),
        ('D', Kind(BondStereo::Dashed)),
        ('y', Kind(BondStereo::Wavy)),
        ('a', Ring("C1=CC=CC=C1")),
        ('A', Ring("C1=CC=CC=C1")),
        ('v', Ring("C1CC1")),
        ('4', Ring("C1CCC1")),
        ('5', Ring("C1CCCC1")),
        ('6', Ring("C1CCCCC1")),
        ('7', Ring("C1CCCCCC1")),
        ('8', Ring("C1CCCCCCC1")),
        ('9', Ring("C1CCCCCCCC1")),
        ('0', Ring("C1CCCCCCCCC1")),
    ]
}

/// Each key of the table on the bond target, which Shift+arrow sets, and on the bond under the
/// pointer.
#[test]
fn bond_keys() {
    let mut suite = keys_suite("keys_bonds");
    for (key, meant) in bond_key_table() {
        let app = aimed();
        let app = suite.play(format!("{key} on the bond target"), app, press(key, &meant));
        assert_bond(&app, key, &meant);
        if let BondKey::Kind(_) = meant {
            let name = format!("{key} on the bond target, and again");
            let app = suite.play(name, app, keys(&key.to_string()));
            assert_bond(&app, key, &BondKey::Kind(BondStereo::None));
        }
    }
    for (key, meant) in bond_key_table() {
        let app = after("c1");
        let script = over(bond_at(&app, 0)).then(press(key, &meant));
        let app = suite.play(format!("{key} with the pointer on a bond"), app, script);
        assert_bond(&app, key, &meant);
    }
    suite.check();

    /// Ethane, its bond the target.
    fn aimed() -> App {
        let mut app = after("c1");
        let aim = chord(Modifiers::SHIFT, Key::ArrowLeft).wait(2);
        aim.run(&mut app);
        assert_eq!(target(&app), Some(0));
        app
    }

    /// The key; one for an order on a hashed wedge, which it is to remove, and which "1" would
    /// do nothing without.
    fn press(key: char, meant: &BondKey) -> Script {
        match meant {
            BondKey::Order(_) => keys(&format!("W{key}")),
            _ => keys(&key.to_string()),
        }
    }

    #[track_caller]
    fn assert_bond(app: &App, key: char, meant: &BondKey) {
        let molecule = &editor(app).molecule;
        let bond = &molecule.bonds[0];
        let (order, kind) = match meant {
            BondKey::Ring(ring) => return assert_drawn(molecule, &[ring]),
            BondKey::Order(order) => (order, &BondStereo::None),
            BondKey::Kind(kind) => (&BondOrder::Single, kind),
        };
        assert_eq!((&bond.order, &bond.stereo), (order, kind), "{key}");
        assert_eq!(molecule.bonds.len(), 1, "{key}");
    }
}

/// The hotspot, the bond target, and the place where the next atom goes.
#[test]
fn aiming() {
    let mut suite = keys_suite("keys_aiming");

    let mut app = after("ca");
    // Round the ring, which stands on a corner.
    for (step, (arrow, to)) in [('→', 4), ('↓', 3), ('↓', 2), ('←', 1), ('↑', 0)]
        .into_iter()
        .enumerate()
    {
        let name = format!("the hotspot moved {}: {arrow}", step + 1);
        app = suite.play(name, app, keys(&arrow.to_string()));
        assert_eq!(hotspot(&app), Some(to), "{arrow}");
    }

    let mut app = after("c_");
    for (arrow, by) in [
        ('→', [BOND, 0.0]),
        ('↓', [0.0, BOND]),
        ('←', [-BOND, 0.0]),
        ('↑', [0.0, -BOND]),
    ] {
        let from = editor(&app).last_mouse_mol;
        let name = format!("the place for the next atom moved: {arrow}");
        app = suite.play(name, app, keys(&arrow.to_string()));
        assert_moved(&[from], &[editor(&app).last_mouse_mol], by);
        assert_eq!(hotspot(&app), None);
    }
    let app = suite.play("an atom put there", app, keys("→→N"));
    assert_moved(&[[0.0, 0.0]], &places(&app)[1..], [2.0 * BOND, 0.0]);

    let shift = |arrow| chord(Modifiers::SHIFT, arrow).wait(2);
    let mut app = after("ca→");
    for (arrow, between) in [(Key::ArrowDown, [3, 4]), (Key::ArrowLeft, [4, 5])] {
        app = suite.play(
            format!("a bond aimed at: Shift+{arrow:?}"),
            app,
            shift(arrow),
        );
        assert_eq!(ends(&app), between);
        assert_eq!(hotspot(&app), Some(4), "the hotspot stays");
    }
    let mut app = after("ca→↓");
    app = suite.play("a bond aimed at: Shift+ArrowUp", app, shift(Key::ArrowUp));
    assert_eq!(ends(&app), [3, 4]);
    let app = suite.play("a bond aimed at: Shift+ArrowRight", after("ca"), {
        shift(Key::ArrowRight)
    });
    assert_eq!(ends(&app), [4, 5]);

    for key in [Key::Space, Key::Tab] {
        let mut app = after("c1");
        shift(Key::ArrowLeft).run(&mut app);
        assert!(hotspot(&app).is_some() && target(&app).is_some());
        let script = Script::new().key(key).wait(2);
        let app = suite.play(format!("{key:?} aims at nothing"), app, script);
        assert_eq!((hotspot(&app), target(&app)), (None, None));
    }

    let app = after("c11");
    let script = over(atom(&app, 0)).key(Key::Enter).wait(2);
    let app = suite.play("Enter: the atom under the pointer", app, script);
    assert_eq!(hotspot(&app), Some(0));
    assert_eq!(selected(&app), [0; 0]);

    for key in ["g", "G"] {
        let name = format!("{key}: the atom under the pointer, then the hotspot");
        let app = after("c11");
        let script = over(atom(&app, 0)).then(keys(key));
        let app = suite.play(
            name,
            app,
            script.then(away()).then(keys("→")).then(keys(key)),
        );
        assert_eq!(selected(&app), [0, 1]);
        assert_eq!(hotspot(&app), Some(1));
    }
    suite.check();

    /// The ends of the bond aimed at.
    fn ends(app: &App) -> [usize; 2] {
        let molecule = &editor(app).molecule;
        let bond = &molecule.bonds[target(app).expect("a bond aimed at")];
        let index = |id| molecule.atoms.iter().position(|a| a.id == id).unwrap();
        let mut ends = [index(bond.begin), index(bond.end)];
        ends.sort_unstable();
        ends
    }
}

/// docs/KEYS.md "What a key acts on", 1 to 4 in this order.
#[test]
fn what_a_key_acts_on() {
    let mut suite = keys_suite("keys_acts_on");
    let app = after("c1");
    let script = over(atom(&app, 0)).then(keys("O"));
    let app = suite.play("the atom under the pointer, not the hotspot", app, script);
    assert_eq!(elements(&app), "O C");

    let script = over(At::from(FREE)).then(keys("O"));
    let app = suite.play(
        "the page under the pointer, not the hotspot",
        after("c1"),
        script,
    );
    assert_eq!(elements(&app), "C C O");
    assert_eq!(editor(&app).molecule.bonds.len(), 1);

    let script = over(At::from(FREE)).then(away()).then(keys("O"));
    let app = suite.play(
        "the hotspot, with the pointer off the page",
        after("c1"),
        script,
    );
    assert_eq!(elements(&app), "C O");

    // "2" on an atom would put an O there.
    let app = after("c1");
    let script = over(bond_at(&app, 0)).then(keys("2"));
    let app = suite.play("the bond under the pointer, not the hotspot", app, script);
    assert_drawn(&editor(&app).molecule, &["C=C"]);

    let script = chord(Modifiers::SHIFT, Key::ArrowLeft).then(keys("2"));
    let app = suite.play("the bond target, not the hotspot", after("c1"), script);
    assert_drawn(&editor(&app).molecule, &["C=C"]);
    suite.check();
}

/// Letters do nothing with a modifier or when they repeat, arrows do repeat, and the keys are the
/// same in every tool.
#[test]
fn letters_and_repeats() {
    let mut suite = keys_suite("keys_letters");
    // Not those that are shortcuts, some of which open a dialog.
    let with = |held, keys: &[Key]| {
        let keys = keys.iter().fold(Script::new().hold(held), |s, k| s.key(*k));
        keys.hold(Modifiers::NONE).wait(2)
    };
    let letters = [Key::E, Key::H, Key::D, Key::L, Key::P, Key::Num5, Key::Num9];
    for (name, held) in [("Ctrl", scripts::CTRL), ("Alt", Modifiers::ALT)] {
        let name = format!("letters and digits with {name}");
        let app = suite.play(name, after("c1"), with(held, &letters));
        assert_eq!(elements(&app), "C C");
        assert_eq!(history(&app), 2);
    }

    let held_down = |key| {
        let event = |repeat| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: Modifiers::NONE,
        };
        let repeats = (0..3).fold(Script::new().events(vec![event(false)]), |s, _| {
            s.events(vec![event(true)])
        });
        repeats.wait(2)
    };
    let app = suite.play("1 held down", after("c"), held_down(Key::Num1));
    assert_eq!(elements(&app), "C C");
    let app = suite.play(
        "an arrow held down",
        after("c_"),
        held_down(Key::ArrowRight),
    );
    assert_moved(
        &[[0.0, 0.0]],
        &[editor(&app).last_mouse_mol],
        [4.0 * BOND, 0.0],
    );

    for tool in TOOLS {
        let script = Script::new().click(tool).then(keys("c1←N→1g"));
        let shifted = script.then(chord(Modifiers::SHIFT, Key::ArrowDown)).wait(2);
        let app = suite.play(format!("the same keys, tool: {tool}"), start(), shifted);
        assert_drawn(&editor(&app).molecule, &["NCC"]);
        assert_eq!(selected(&app), [2], "{tool}");
        assert_eq!(history(&app), 5, "{tool}: one step for each key that draws");
    }
    suite.check();
}

/// Delete and Backspace: what is selected, else what is under the pointer, else what the keys are
/// aimed at.
#[test]
fn deleting() {
    let mut suite = keys_suite("keys_deleting");
    for key in [Key::Delete, Key::Backspace] {
        let press = || Script::new().key(key).wait(2);
        let mut app = after("O11N");
        // The O and a bond further on, with the Select tool; the pointer on the N.
        keys("1").run(&mut app);
        let (o, n, bond) = (atom(&app, 0), atom(&app, 2), bond_at(&app, 1));
        let select = Script::new().click("Select").click(o).wait(20).click(bond);
        let script = select.wait(20).then(over(n)).then(press());
        let app = suite.play(format!("{key:?}: the selection"), app, script);
        assert_eq!(elements(&app), "C N C");
        assert_eq!(editor(&app).molecule.bonds.len(), 1);

        // O-C-N-C with a text over its first bond, the last bond the target.
        let mut app = after("O1");
        let written = text(bond_at(&app, 0), "text");
        written.then(away()).then(keys("1N1")).run(&mut app);
        chord(Modifiers::SHIFT, Key::ArrowLeft)
            .wait(2)
            .run(&mut app);
        assert_eq!((hotspot(&app), texts(&app).len()), (Some(3), 1));
        let at_bond = over(bond_at(&app, 0));
        let play = |suite: &mut Suite<_>, what: &str, app, script: Script| {
            suite.play(format!("{key:?}: {what}"), app, script.then(press()))
        };
        let bonds = |app: &App| editor(app).molecule.bonds.len();

        let app = play(&mut suite, "the text over a bond", app, at_bond);
        assert_eq!((texts(&app).len(), bonds(&app)), (0, 3));
        let app = play(&mut suite, "the bond", app, Script::new());
        assert_eq!((elements(&app).as_str(), bonds(&app)), ("O C N C", 2));
        let at_atom = over(atom(&app, 0));
        let app = play(&mut suite, "the atom", app, at_atom);
        assert_eq!((elements(&app).as_str(), bonds(&app)), ("C N C", 2));
        assert_eq!((hotspot(&app), target(&app)), (Some(2), Some(1)));
        let app = play(&mut suite, "the bond target", app, away());
        assert_eq!((elements(&app).as_str(), bonds(&app)), ("C N C", 1));
        let app = play(&mut suite, "the hotspot", app, Script::new());
        assert_eq!((elements(&app).as_str(), bonds(&app)), ("C N", 1));
    }
    suite.check();
}

/// Escape clears the selection, or gives up the drag under way and nothing else.
#[test]
fn escaping() {
    let mut suite = keys_suite("keys_escape");
    let escape = || Script::new().key(Key::Escape).wait(2);
    let mut app = after("c1N");
    text(FREE, "text").then(select_all()).run(&mut app);
    let bond = bond_at(&app, 0);
    let ready = Script::new().click("Select").click(bond).wait(20);
    ready.run(&mut app);
    let editor_ = editor(&app);
    let counts = [
        editor_.selected_atoms.len(),
        editor_.selected_bonds.len(),
        editor_.selected_objects.len(),
    ];
    assert_eq!(counts, [2, 1, 1], "all of it selected to begin with");
    let app = suite.play("the selection", app, escape());
    assert!(crate::ui::appearance::nothing_selected(editor(&app)));

    let half = |from: At, held: Modifiers| {
        let start = Script::new().move_to(from).hold(held);
        let start = start.press(PointerButton::Primary);
        (0..4).fold(start, |s, _| s.move_by(vec2(12.0, 9.0)))
    };
    // From an atom, or from nothing: what the drag is of depends on what is held too.
    for (what, held, from_atom) in [
        ("moving an atom", Modifiers::NONE, true),
        ("a lasso", Modifiers::NONE, false),
        ("a rectangle", scripts::CTRL, false),
        ("moving the selection", Modifiers::SHIFT, false),
        ("turning the selection", Modifiers::ALT, false),
    ] {
        let mut app = after("c1g");
        keys("←g").then(Script::new().click("Select")).run(&mut app);
        let before = places(&app);
        let from = match from_atom {
            true => atom(&app, 0),
            // Up and left of the drawing, so that a lasso or rectangle comes to it.
            false => atom(&app, 0).offset(vec2(-40.0, -30.0)),
        };
        let app = suite.play(format!("{what}: under way"), app, half(from, held));
        assert!(editor(&app).undo_stack.len() >= 2);
        let moves = held == Modifiers::SHIFT || held == Modifiers::ALT || from_atom;
        assert_eq!(places(&app) != before, moves, "{what} is under way");
        let script = escape()
            .move_by(vec2(12.0, 9.0))
            .release(PointerButton::Primary)
            .hold(Modifiers::NONE)
            .wait(2);
        let app = suite.play(format!("{what}: given up"), app, script);
        assert_eq!(places(&app), before, "{what}");
        assert_eq!(selected(&app), [0, 1], "{what}");
        assert_eq!(history(&app), 2, "{what} is no step to undo");
    }

    // A menu that is open takes the Escape.
    let mut app = after("c1g");
    let open = Script::new().click("Edit").wait(3).expect("Undo Ctrl+Z");
    open.run(&mut app);
    let script = escape().expect_gone("Undo Ctrl+Z").wait(2);
    let app = suite.play("a menu, not the selection", app, script);
    assert_eq!(selected(&app), [1]);
    let app = suite.play("the selection, once the menu is closed", app, escape());
    assert_eq!(selected(&app), [0; 0]);
    suite.check();
}

fn select_all() -> Script {
    chord(scripts::CTRL, Key::A).wait(2)
}

/// The arrows with a modifier, on what is selected.
#[test]
fn moving_the_selection() {
    let mut suite = keys_suite("keys_moving");
    let arrows = [
        (Key::ArrowRight, [BOND, 0.0]),
        (Key::ArrowLeft, [-BOND, 0.0]),
        (Key::ArrowUp, [0.0, -BOND]),
        (Key::ArrowDown, [0.0, BOND]),
    ];
    for (name, held) in [("Ctrl", scripts::CTRL), ("Shift", Modifiers::SHIFT)] {
        let mut app = after("c11g←g");
        for (arrow, by) in arrows {
            let (before, steps) = (places(&app), history(&app));
            let script = chord(held, arrow).wait(2);
            app = suite.play(format!("{name}+{arrow:?}"), app, script);
            let after = places(&app);
            assert_moved(&before[1..], &after[1..], by);
            assert_moved(&before[..1], &after[..1], [0.0, 0.0]);
            assert_eq!(history(&app), steps + 1);
        }
    }
    for (arrow, by) in [(Key::ArrowRight, 15.0), (Key::ArrowLeft, 345.0)] {
        let mut app = after("ca");
        select_all().run(&mut app);
        let (before, steps) = (places(&app), history(&app));
        let script = chord(Modifiers::ALT, arrow).wait(2);
        let app = suite.play(format!("Alt+{arrow:?}"), app, script);
        let turn = turned(&before, &places(&app));
        assert!((turn - by).abs() < 0.2, "turned by {turn}, not {by}");
        assert_eq!(history(&app), steps + 1);
    }
    suite.check();
}

/// Ctrl with a key, but for undo and redo ([`undo_three_ways`](super::undo_three_ways)) and what
/// needs a run of Clean up or a box.
#[test]
fn ctrl_keys() {
    let mut suite = keys_suite("keys_ctrl");
    let ctrl = |key| chord(scripts::CTRL, key).wait(2);
    let ctrl_shift = |key| chord(scripts::CTRL | Modifiers::SHIFT, key).wait(2);

    for (key, tool) in [
        (Key::Num1, Tool::Select),
        (Key::Num3, Tool::Eraser),
        (Key::Num4, Tool::Rotate3D),
        (Key::Num2, Tool::Bond),
    ] {
        let app = Script::new().click("Text");
        let app = suite.play(format!("Ctrl+{key:?}"), start(), app.then(ctrl(key)));
        assert_eq!(editor(&app).tool, tool);
    }

    for tool in TOOLS {
        let mut app = after("ca");
        text(FREE, "text").click(tool).run(&mut app);
        let app = suite.play(format!("Ctrl+A, tool: {tool}"), app, select_all());
        let editor = editor(&app);
        assert_eq!(editor.selected_atoms.len(), 6, "{tool}");
        assert_eq!(editor.selected_objects.len(), 1, "{tool}");
        assert_eq!(elements(&app), "C C C C C C", "{tool}");
    }

    let mut app = after("ca");
    zoom_out(&mut app, 3);
    let swipe = Script::new().move_to(FREE);
    let swipe = swipe.swipe(egui::MouseWheelSource::Trackpad, &[vec2(40.0, 30.0); 3]);
    swipe.wait(20).run(&mut app);
    let scale = app.ctx.zoom_factor();
    assert!(editor(&app).zoom < 0.9 && editor(&app).pan.length() > 50.0);
    let app = suite.play("Ctrl+0", app, ctrl(Key::Num0).wait(GLIDE));
    assert_in_sight(&app);
    assert_eq!(app.ctx.zoom_factor(), scale, "the scale of the UI");

    // A pentane whose last three atoms are selected, the last bond a wedge that begins there.
    let mut app = after("cZ");
    let wedge = chord(Modifiers::SHIFT, Key::ArrowDown).then(keys("wg↓g↓g"));
    wedge.run(&mut app);
    let kinds = |app: &App| -> Vec<BondStereo> {
        let bonds = editor(app).molecule.bonds.iter();
        bonds.map(|b| b.stereo.clone()).collect()
    };
    use BondStereo::{None as Plain, WedgeDown, WedgeUp};
    assert_eq!(kinds(&app), [Plain, Plain, Plain, WedgeUp]);
    assert_eq!(selected(&app), [2, 3, 4]);
    let (before, steps) = (places(&app), history(&app));
    let app = suite.play("Ctrl+Shift+F", app, ctrl_shift(Key::F));
    let flipped = places(&app);
    assert_moved(&before[..3], &flipped[..3], [0.0, 0.0]);
    let apart = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
    for n in [3, 4] {
        assert!(apart(before[n], flipped[n]) > 0.5, "atom {n} has not moved");
        for on_axis in [1, 2] {
            let [a, b] = [&before, &flipped].map(|all| apart(all[n], all[on_axis]));
            assert!(close(a, b), "atom {n} is not mirrored");
        }
    }
    assert_eq!(kinds(&app), [Plain, Plain, Plain, WedgeDown]);
    assert_eq!(history(&app), steps + 1);
    let app = suite.play("Ctrl+Shift+F again", app, ctrl_shift(Key::F));
    assert_moved(&before, &places(&app), [0.0, 0.0]);
    assert_eq!(kinds(&app), [Plain, Plain, Plain, WedgeUp]);
    let from_menu = menu("Structure", "Flip over the connecting bond Ctrl+Shift+F");
    let app = suite.play("Flip, from the menu", app, from_menu.wait(3));
    assert_moved(&flipped, &places(&app), [0.0, 0.0]);
    for (what, typed) in [
        ("no bond leaves", "cZg↓g↓g←g↑g"),
        ("two bonds leave", "cZ↓g↓g"),
        ("one atom", "cZg"),
    ] {
        let app = after(typed);
        let (before, steps) = (places(&app), history(&app));
        let app = suite.play(format!("Ctrl+Shift+F, {what}"), app, ctrl_shift(Key::F));
        assert_eq!((places(&app), history(&app)), (before, steps), "{what}");
    }
    suite.check();
}

/// Ctrl+B and Ctrl+I on labels and texts.
#[test]
fn bold_and_italic() {
    let mut suite = keys_suite("keys_bold").observe(|app, seen| {
        see_keys(app, seen);
        let labels = app.docs[0].editor.molecule.atoms.iter().map(|a| {
            let style = &a.label_style;
            format!("{}{}", style.bold as u8, style.italic as u8)
        });
        seen.set("labels bold italic", labels.collect::<Vec<_>>().join(" "));
    });
    type Styled = fn(&App) -> Vec<bool>;
    let bold: Styled = |app| styles(app).map(|s| s.bold).collect();
    let italic: Styled = |app| styles(app).map(|s| s.italic).collect();
    for (name, key, styled, mark) in [
        ("Ctrl+B", Key::B, bold, "**"),
        ("Ctrl+I", Key::I, italic, "//"),
    ] {
        let press = || chord(scripts::CTRL, key).wait(2);
        // One of the two first, then both: on for all of it, and off.
        let app = after("O1Ng");
        let steps = history(&app);
        let app = suite.play(format!("{name}: a label"), app, press());
        assert_eq!(styled(&app), [false, true]);
        assert_eq!(history(&app), steps + 1);
        let script = keys("←g").then(press());
        let app = suite.play(format!("{name}: two labels, one of them so"), app, script);
        assert_eq!(styled(&app), [true, true]);
        let app = suite.play(format!("{name}: both so"), app, press());
        assert_eq!(styled(&app), [false, false]);

        let mut app = start();
        text(FREE, "text")
            .click("Select")
            .then(select_all())
            .run(&mut app);
        let app = suite.play(format!("{name}: a text"), app, press());
        assert_eq!(texts(&app), [format!("{mark}text{mark}")]);
        let app = suite.play(format!("{name}: the text again"), app, press());
        assert_eq!(texts(&app), ["text"]);

        // Nothing selected: the texts to come.
        let script = press().then(text(FREE, "new"));
        let app = suite.play(format!("{name}: new texts"), start(), script);
        assert_eq!(texts(&app), [format!("{mark}new{mark}")]);

        // In the box, for its whole text.
        let open = Script::new().click("Text").click(FREE).wait(2);
        let script = open.type_text("box").then(press()).key(Key::Enter).wait(2);
        let app = suite.play(format!("{name}: the text box"), start(), script);
        assert_eq!(texts(&app), [format!("{mark}box{mark}")]);
    }
    suite.check();

    fn styles(app: &App) -> impl Iterator<Item = chembuider_rs::molecule::LabelStyle> {
        let atoms = editor(app).molecule.atoms.iter();
        atoms.map(|a| a.label_style).collect::<Vec<_>>().into_iter()
    }
}

/// The app's own Clean up, but what it shows does not depend on how quick its thread is: nothing
/// moves until it is done, which it never is in the first `frames`.
struct Paced {
    frames: usize,
}

struct PacedRun {
    job: CleanupJob,
    begun: Vec<(u32, [f32; 2])>,
    left: AtomicUsize,
    done: AtomicBool,
    cancelled: AtomicBool,
}

impl Paced {
    fn run(&self, molecule: &Molecule, movable: Option<&HashSet<u32>>) -> CleanupJob {
        let moves = |id: &u32| movable.is_none_or(|movable| movable.contains(id));
        let atoms = molecule.atoms.iter().filter(|a| moves(&a.id));
        CleanupJob::from_run(PacedRun {
            begun: atoms.map(|a| (a.id, a.pos)).collect(),
            job: match movable {
                Some(movable) => CleanupJob::start_partial(molecule, movable),
                None => CleanupJob::start(molecule),
            },
            left: AtomicUsize::new(self.frames),
            done: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
        })
    }
}

impl CleanupEngine for Paced {
    fn start(&self, molecule: &Molecule) -> CleanupJob {
        self.run(molecule, None)
    }

    fn start_partial(&self, molecule: &Molecule, movable: &HashSet<u32>) -> CleanupJob {
        self.run(molecule, Some(movable))
    }
}

impl CleanupRun for PacedRun {
    fn cancel(&self) {
        self.job.cancel();
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Asked once a frame, before [`CleanupRun::latest`].
    fn is_done(&self) -> bool {
        let left = self.left.load(Ordering::Relaxed);
        self.left.store(left.saturating_sub(1), Ordering::Relaxed);
        let done = left == 0 && self.job.is_done() || self.cancelled.load(Ordering::Relaxed);
        self.done.store(done, Ordering::Relaxed);
        done
    }

    fn latest(&self) -> Vec<(u32, [f32; 2])> {
        match self.done.load(Ordering::Relaxed) && !self.cancelled.load(Ordering::Relaxed) {
            true => self.job.latest(),
            false => self.begun.clone(),
        }
    }

    fn join(self: Box<Self>) {
        self.job.join();
    }
}

/// `typed`, with a [`Paced`] Clean up.
fn paced(typed: &str, frames: usize) -> App {
    let mut app = after(typed);
    let editor = &mut app.state_mut().docs[0].editor;
    editor.set_cleanup_engine(Paced { frames });
    app
}

/// Longer than any script here.
const FOR_EVER: usize = usize::MAX;

/// Ctrl+K and Ctrl+Shift+K, and what is off while Clean up runs.
#[test]
fn cleaning_up() {
    let mut suite = keys_suite("keys_clean_up");
    let ctrl = |key| chord(scripts::CTRL, key).wait(2);
    let run = || ctrl(Key::K).wait_until_gone("Stop cleanup").wait(2);
    let longest = |app: &App| {
        let molecule = &editor(app).molecule;
        let place = |id| molecule.atom_by_id(id).unwrap().pos;
        let bonds = molecule.bonds.iter();
        let lengths = bonds.map(|b| {
            let (p, q) = (place(b.begin), place(b.end));
            (p[0] - q[0]).hypot(p[1] - q[1])
        });
        lengths.fold(0.0, f32::max)
    };

    // A chain whose last atom is a bond too far off.
    let far = || {
        let mut app = paced("c11g", 6);
        let script =
            chord(Modifiers::SHIFT, Key::ArrowRight).then(chord(Modifiers::NONE, Key::Escape));
        script.wait(2).run(&mut app);
        assert!(longest(&app) > 1.5 * BOND);
        app
    };
    let app = far();
    let steps = history(&app);
    let app = suite.play("Ctrl+K: all of it", app, run());
    assert!(!editor(&app).is_cleaning());
    assert!((longest(&app) - BOND).abs() < 0.05, "{}", longest(&app));
    assert_eq!(history(&app), steps + 1);

    let app = far();
    let before = places(&app);
    let app = suite.play("Ctrl+K: an atom selected", app, keys("g").then(run()));
    let after_ = places(&app);
    assert_moved(&before[..2], &after_[..2], [0.0, 0.0]);
    assert_ne!(before[2], after_[2]);
    assert!((longest(&app) - BOND).abs() < 0.05, "{}", longest(&app));

    // How a chain is turned: the bond nearest to level is level, or as chosen in the menu the one
    // nearest to upright is upright; the one selected is one of both.
    let chain = || paced("cZ_", 6);
    let height = |app: &App, n: usize, side: usize| {
        let bond = &editor(app).molecule.bonds[n];
        let ends = [bond.begin, bond.end];
        let [p, q] = ends.map(|id| editor(app).molecule.atom_by_id(id).unwrap().pos);
        (p[side] - q[side]).abs()
    };
    let straight = |app: &App, side: usize| {
        let bonds = 0..editor(app).molecule.bonds.len();
        bonds.filter(|n| height(app, *n, side) < 1e-4).count()
    };
    let app = suite.play("Ctrl+K: a bond is level after", chain(), run());
    assert!(straight(&app, 1) > 0 && straight(&app, 0) == 0);
    let choose = menu("Structure", "Straighten a bond when cleaning up").wait(3);
    let choose = choose.click("The most vertical bond").wait(5);
    let app = suite.play(
        "the most vertical bond, from the menu",
        chain(),
        choose.then(over(At::from(FREE))).then(run()),
    );
    assert!(straight(&app, 0) > 0 && straight(&app, 1) == 0);
    let app = chain();
    let select = Script::new().click("Select").click(bond_at(&app, 2));
    let app = suite.play("Ctrl+K: a bond selected", app, select.wait(5).then(run()));
    assert!(height(&app, 2, 1) < 1e-4 || height(&app, 2, 0) < 1e-4);

    let running = |typed: &str| {
        let mut app = paced(typed, FOR_EVER);
        ctrl(Key::K).run(&mut app);
        assert!(editor(&app).is_cleaning());
        app
    };
    let app = suite.play("Ctrl+K again stops it", running("ca"), ctrl(Key::K));
    assert!(!editor(&app).is_cleaning());

    let app = running("ca");
    let steps = history(&app);
    let app = suite.play("Ctrl+Z gives it up", app, ctrl(Key::Z));
    assert!(!editor(&app).is_cleaning());
    assert_eq!(
        (history(&app), elements(&app).as_str()),
        (steps - 1, "C C C C C C")
    );

    // What is off: a click that would draw, keys, both ways to move the page.
    let app = running("ca");
    let (before, steps) = (places(&app), history(&app));
    let drag = |button| {
        let steps = [vec2(20.0, 10.0); 4];
        Script::new().move_to(FREE).drag(button, &steps).wait(2)
    };
    let script = Script::new()
        .click(FREE)
        .wait(20)
        .then(keys("Oa"))
        .key(Key::Delete)
        .then(drag(PointerButton::Primary))
        .then(drag(PointerButton::Secondary))
        .then(drag(PointerButton::Middle));
    let app = suite.play("running: off are the mouse and the keys", app, script);
    assert!(editor(&app).is_cleaning());
    assert_eq!((places(&app), history(&app)), (before, steps));
    assert_eq!(editor(&app).pan, egui::Vec2::ZERO);

    // And what is on: the keys with Ctrl, the wheel and the swipe.
    let app = suite.play(
        "running: Ctrl+1 and Ctrl+A",
        app,
        ctrl(Key::Num1).then(select_all()),
    );
    assert_eq!(editor(&app).tool, Tool::Select);
    assert_eq!(editor(&app).selected_atoms.len(), 6);
    let (wheel, line) = (egui::MouseWheelSource::Wheel, egui::MouseWheelUnit::Line);
    let notch = Script::new().move_to(FREE);
    let notch = notch.wheel(wheel, line, egui::TouchPhase::Move, vec2(0.0, 1.0));
    let app = suite.play("running: the wheel", app, notch.wait(20));
    assert!(editor(&app).zoom > 1.0);
    let pan = editor(&app).pan;
    let swipe = Script::new().move_to(FREE);
    let swipe = swipe.swipe(egui::MouseWheelSource::Trackpad, &[vec2(10.0, 5.0); 3]);
    let app = suite.play("running: a swipe", app, swipe.wait(20));
    assert_ne!(editor(&app).pan, pan);
    let app = suite.play("running: Ctrl+0", app, ctrl(Key::Num0).wait(GLIDE));
    assert!(editor(&app).is_cleaning());
    assert_in_sight(&app);

    // Two structures at other heights than the arrow between them.
    let mut app = after("c1_→→→→→→→↑↑ca");
    let at = |x: f32, y: f32| canvas_center() + vec2(x, y) * 50.0;
    let arrow = Script::new().click("Reaction arrow");
    let arrow = arrow.drag_to(at(3.5, -1.0), at(7.0, -1.0), 6).wait(20);
    arrow.then(away()).run(&mut app);
    let line = |app: &App| {
        let objects = &editor(app).molecule.objects;
        let arrow = objects.iter().find_map(|o| o.as_arrow()).expect("an arrow");
        (arrow.tail, arrow.head)
    };
    let heights = |app: &App| {
        let all = places(app);
        let middle = |places: &[[f32; 2]]| {
            let ys = places.iter().map(|p| p[1]);
            (ys.clone().fold(f32::MAX, f32::min) + ys.fold(f32::MIN, f32::max)) / 2.0
        };
        [middle(&all[..2]), middle(&all[2..])]
    };
    let (before, steps) = (line(&app), history(&app));
    let off = heights(&app).map(|y| (y - before.0[1]).abs());
    assert!(off.iter().any(|off| *off > 0.5), "{off:?}");
    let script = chord(scripts::CTRL | Modifiers::SHIFT, Key::K).wait(2);
    let app = suite.play("Ctrl+Shift+K", app, script);
    assert_eq!(line(&app), before, "the arrow stays");
    for y in heights(&app) {
        assert!((y - before.0[1]).abs() < 0.2, "{y} is not at the arrow");
    }
    assert_eq!(history(&app), steps + 1);

    // Phenol, and anisole turned by 45 degrees; the menu turns that back, and only that.
    let mut app = after("_←←←←←←←ca1O_→→→→→→→→→→→→→ca1q");
    let ends = [0, 7].map(|n| on_screen(&app, places(&app)[n]));
    let atoms: Vec<Pos2> = places(&app)[7..]
        .iter()
        .map(|place| on_screen(&app, *place))
        .collect();
    let product = egui::Rect::from_points(&atoms);
    let product = product.expand(45.0);
    let turn = |script: Script, _| script.then(chord(Modifiers::ALT, Key::ArrowRight)).wait(2);
    let turned = Script::new()
        .hold(scripts::CTRL)
        .drag_to(product.left_top(), product.right_bottom(), 6)
        .hold(Modifiers::NONE)
        .wait(5);
    let turned = (0..3).fold(turned, turn).key(Key::Escape).wait(2);
    let line = pos2(0.0, ends[0].y);
    let arrow = Script::new().click("Reaction arrow").drag_to(
        pos2(ends[0].x + 260.0, line.y),
        pos2(product.left() - 30.0, line.y),
        6,
    );
    turned
        .then(arrow.wait(20))
        .click("Single bond")
        .then(away())
        .run(&mut app);
    // From the first corner of the ring to the oxygen.
    let way = |app: &App, first: usize| {
        let [p, q] = [first, first + 6].map(|n| places(app)[n]);
        (q[1] - p[1]).atan2(q[0] - p[0]).to_degrees()
    };
    let off = |app: &App| (way(app, 7) - way(app, 0) + 180.0).rem_euclid(360.0) - 180.0;
    assert!((off(&app) - 45.0).abs() < 0.5, "{}", off(&app));
    let (steps, first) = (history(&app), way(&app, 0));
    let align = menu("Reaction", "Align structures with the product").wait(5);
    let app = suite.play("structures laid alike, from the menu", app, align);
    assert!(off(&app).abs() < 0.1, "{}", off(&app));
    assert_eq!((history(&app), way(&app, 0)), (steps + 1, first));
    assert_eq!(app.state().status, "Structures aligned: 1");

    // Of o-cresol and its mirror image it is said that no turn will do, and none is made.
    let cresols = || {
        let mut app = after("_←←←←←←←ca1O↓→1_→→→→→→→→→→→→→ca1O↓↓1");
        let line = on_screen(&app, places(&app)[0]).y;
        let script = Script::new().click("Reaction arrow").drag_to(
            pos2(FREE.x - 60.0, line),
            pos2(FREE.x + 60.0, line),
            6,
        );
        script
            .wait(20)
            .click("Single bond")
            .then(away())
            .run(&mut app);
        app
    };
    let align = || menu("Reaction", "Align structures with the product").wait(5);
    let app = cresols();
    let drawn = places(&app);
    let app = suite.play("a mirror image is said to be one", app, align());
    assert_eq!(
        app.state().status,
        "Cannot be aligned by turning (drawn mirrored or in another shape): 1"
    );
    assert_eq!(places(&app), drawn);
    suite.check();
}

/// The curly arrows suggested for a reaction, put in by Ctrl+Enter.
#[test]
fn applying_a_mechanism() {
    let mut suite = keys_suite("keys_mechanism");
    // Bromomethane and hydroxide to methanol and bromide.
    let mut app = after("_←←←←←c1b_→→O-_→→→→c1O_→→b-");
    let ends = [2, 3].map(|n| on_screen(&app, places(&app)[n]));
    let [tail, head] = [ends[0] + vec2(45.0, 0.0), ends[1] - vec2(45.0, 0.0)];
    let arrow = Script::new().click("Reaction arrow");
    let arrow = arrow.drag_to(tail, head, 6).wait(20).click("Select");
    arrow
        .click(tail + (head - tail) / 2.0)
        .then(away())
        .run(&mut app);
    assert_eq!(editor(&app).selected_objects.len(), 1);
    let (steps, objects) = (history(&app), editor(&app).molecule.objects.len());
    let script = chord(scripts::CTRL, Key::Enter).wait(2);

    // Off while a field has the keys, though the arrow is selected.
    menu("Tools", "Manage fragments ")
        .wait(20)
        .click(name_field())
        .wait(2)
        .run(&mut app);
    assert!(app.ctx.text_edit_focused());
    assert_eq!(editor(&app).selected_objects.len(), 1);
    let mut app = suite.play("Ctrl+Enter in a field", app, script.clone());
    assert_eq!(history(&app), steps);
    assert_eq!(editor(&app).molecule.curly_arrows().count(), 0);
    Script::new()
        .click("Close window")
        .wait(20)
        .then(away())
        .run(&mut app);

    let app = suite.play("Ctrl+Enter", app, script);
    let curly = editor(&app).molecule.curly_arrows().count();
    assert_eq!(curly, 2, "{} (of {objects})", app.state().status);
    assert_eq!(history(&app), steps + 1);
    suite.check();
}

/// Where the curved arrow over the selection is, which turns it.
fn handle(app: &App) -> Pos2 {
    let chosen = selected(app);
    let all = places(app);
    let on_screen = chosen.iter().map(|n| on_screen(app, all[*n]));
    let bounds = egui::Rect::from_points(&on_screen.collect::<Vec<_>>());
    bounds.center_top() - vec2(0.0, 26.0)
}

/// Where the round knob is, which moves the selection: right of the curved arrow.
fn knob(app: &App) -> Pos2 {
    handle(app) + vec2(24.0, 0.0)
}

/// A drag that turns by this angle about `pivot`, from `from`.
fn round(from: Pos2, pivot: Pos2, degrees: f32, held: Modifiers) -> Script {
    let at = |n: usize| {
        let turn = egui::emath::Rot2::from_angle(degrees.to_radians() * n as f32 / 24.0);
        pivot + turn * (from - pivot)
    };
    let start = Script::new().move_to(from).hold(held);
    let start = start.press(PointerButton::Primary);
    // A little at first: a turn with Alt is counted from where it is known to be a drag.
    let turned = [2, 4, 8, 12, 16, 20, 24]
        .into_iter()
        .fold(start, |s, n| s.events(vec![Event::PointerMoved(at(n))]));
    turned
        .release(PointerButton::Primary)
        .hold(Modifiers::NONE)
        .wait(20)
}

/// The mouse with a modifier held, in every tool, and the handle over the selection.
#[test]
fn modifiers_with_the_mouse() {
    let mut suite = keys_suite("keys_mouse");
    let held_drag = |held, from: At, to: Pos2| {
        let drag = Script::new().hold(held).drag_to(from, to, 6);
        drag.hold(Modifiers::NONE).wait(20)
    };
    for tool in TOOLS {
        let ready = |typed: &str| {
            let mut app = after(typed);
            Script::new().click(tool).run(&mut app);
            app
        };
        // Propane, its last atom selected; the rectangle is round the other two, from an atom, a
        // bond or nothing.
        let app = ready("c11g");
        let corner = atom(&app, 0).offset(vec2(-30.0, -60.0));
        let end = on_screen(&app, places(&app)[1]) + vec2(30.0, 60.0);
        let script = held_drag(scripts::CTRL, corner, end);
        let app = suite.play(format!("Ctrl+drag, {tool}"), app, script);
        assert_eq!(selected(&app), [0, 1, 2], "{tool}");
        assert_eq!(history(&app), 3, "{tool}");

        let mut app = ready("ca");
        select_all().run(&mut app);
        let before = places(&app);
        let steps = history(&app);
        let script = held_drag(Modifiers::SHIFT, At::from(FREE), FREE + vec2(50.0, 25.0));
        let app = suite.play(format!("Shift+drag, {tool}"), app, script);
        let arrows = ["Reaction arrow", "Curly arrow"].contains(&tool);
        let by = if arrows { [0.0, 0.0] } else { [1.0, 0.5] };
        assert_moved(&before, &places(&app), by);
        // The curly arrow is one between two free ends: the documentation has none that starts on
        // the empty page, but does not say what comes of it.
        let drawn = usize::from(arrows);
        assert_eq!(editor(&app).molecule.objects.len(), drawn, "{tool}");
        assert_eq!(history(&app), steps + 1, "{tool}");

        let mut app = ready("ca");
        select_all().run(&mut app);
        let before = places(&app);
        let pivot = on_screen(&app, middle(&before));
        let script = round(FREE, pivot, 37.0, Modifiers::ALT);
        let app = suite.play(format!("Alt+drag, {tool}"), app, script);
        let turn = turned(&before, &places(&app));
        assert!((33.0..37.5).contains(&turn), "{tool}: turned by {turn}");
        assert_eq!(history(&app), steps + 1, "{tool}");
    }

    let app = after("c1");
    let (from, to) = (
        atom(&app, 0).offset(vec2(-4.0, -4.0)),
        at_offset(&app, 1, 30.0),
    );
    let app = suite.play(
        "Ctrl+drag from an atom",
        app,
        held_drag(scripts::CTRL, from, to),
    );
    assert_eq!(selected(&app), [0, 1]);
    assert_eq!(elements(&app), "C C");
    let app = after("c1");
    let (from, to) = (bond_at(&app, 0), at_offset(&app, 1, 30.0));
    let app = suite.play(
        "Ctrl+drag from a bond",
        app,
        held_drag(scripts::CTRL, from, to),
    );
    assert_eq!(selected(&app), [1]);

    let mut app = after("c1");
    Script::new().click("Select").run(&mut app);
    let before = places(&app);
    let (from, to) = (atom(&app, 0), at_offset(&app, 0, 50.0));
    let script = held_drag(Modifiers::SHIFT, from, to);
    let app = suite.play("Shift+drag of an atom, nothing selected", app, script);
    assert_moved(&before[..1], &places(&app)[..1], [1.0, 1.0]);
    assert_moved(&before[1..], &places(&app)[1..], [0.0, 0.0]);

    let ring = || {
        let mut app = after("ca");
        select_all().run(&mut app);
        app
    };
    for (what, held, turn) in [
        ("Dragging the handle", Modifiers::NONE, 45.0),
        ("Shift+dragging the handle", Modifiers::SHIFT, 41.0),
        ("Ctrl+dragging the handle", scripts::CTRL, 45.0),
    ] {
        let app = ring();
        let (before, steps) = (places(&app), history(&app));
        let pivot = on_screen(&app, middle(&before));
        let script = round(handle(&app), pivot, 41.0, held);
        let app = suite.play(what, app, script);
        let by = turned(&before, &places(&app));
        assert!(
            (by - turn).abs() < 1.0,
            "{what}: turned by {by}, not {turn}"
        );
        assert_eq!(history(&app), steps + 1);
    }
    // The round knob does what a Shift+drag does, also where Shift is the tool's own.
    for tool in TOOLS {
        let mut app = ring();
        Script::new().click(tool).run(&mut app);
        let (before, steps) = (places(&app), history(&app));
        let from = At::from(knob(&app)).within([14.0, 14.0]);
        let to = knob(&app) + vec2(50.0, 25.0);
        let script = held_drag(Modifiers::NONE, from, to);
        let app = suite.play(format!("Dragging the round knob, {tool}"), app, script);
        assert_moved(&before, &places(&app), [1.0, 0.5]);
        assert_eq!(editor(&app).molecule.objects.len(), 0, "{tool}");
        assert_eq!(history(&app), steps + 1, "{tool}");
        let mut app = app;
        chord(scripts::CTRL, Key::Z).wait(2).run(&mut app);
        assert_moved(&before, &places(&app), [0.0, 0.0]);
    }
    let app = ring();
    let (before, steps) = (places(&app), history(&app));
    let script = Script::new().click(knob(&app)).wait(3).click(knob(&app));
    let app = suite.play("Clicking the round knob", app, script.wait(20));
    assert_moved(&before, &places(&app), [0.0, 0.0]);
    assert_eq!((history(&app), selected(&app).len()), (steps, before.len()));

    let script = |app: &App| Script::new().click(handle(app)).click(handle(app)).wait(3);
    let app = ring();
    let script = script(&app);
    let app = suite.play("Double-clicking the handle", app, script);
    assert!(editor(&app).is_rotate_input_open());

    // The last three of five atoms.
    let app = after("cZg↓g↓g");
    let before = places(&app);
    let button = handle(&app) - vec2(24.0, 0.0);
    let app = suite.play(
        "Clicking the flip button",
        app,
        Script::new().click(button).wait(3),
    );
    let by_button = places(&app);
    let mut app = after("cZg↓g↓g");
    let key = chord(scripts::CTRL | Modifiers::SHIFT, Key::F).wait(2);
    key.run(&mut app);
    assert_ne!(before, by_button);
    assert_moved(&places(&app), &by_button, [0.0, 0.0]);
    suite.check();

    /// Right of and below an atom.
    fn at_offset(app: &App, n: usize, by: f32) -> Pos2 {
        on_screen(app, places(app)[n]) + vec2(by, by)
    }
}

/// Opens the label box on the hotspot.
fn label_box() -> Script {
    Script::new().key(Key::Backtick).wait(2)
}

fn enter() -> Script {
    Script::new().key(Key::Enter).wait(2)
}

/// The box for the label of an atom, what is written in it, and what `x` makes of that.
#[test]
fn the_label_box() {
    let mut suite = keys_suite("keys_label_box");
    let label = |app: &App, n: usize| editor(app).molecule.atoms[n].element.clone();

    let app = suite.play("on the hotspot", after("c1"), label_box());
    assert_eq!(open_box(editor(&app)), "label \"C\"");
    let app = suite.play(
        "written over, and Enter",
        app,
        Script::new().type_text("Ph").then(enter()),
    );
    assert_eq!(
        (open_box(editor(&app)).as_str(), label(&app, 1).as_str()),
        ("none", "Ph")
    );
    let app = suite.play("x writes it out", app, keys("x"));
    assert_drawn(&editor(&app).molecule, &["CC1=CC=CC=C1"]);
    assert_eq!(editor(&app).molecule.atoms.len(), 7);

    let app = after("c1");
    let script = over(atom(&app, 0)).then(label_box()).type_text("MeOPh");
    let app = suite.play("on the atom under the pointer", app, script.then(enter()));
    assert_eq!(label(&app, 0), "MeOPh");
    assert_eq!(label(&app, 1), "C");
    let app = suite.play("X writes out a chain of names", app, keys("X"));
    assert_eq!(editor(&app).molecule.atoms.len(), 9);
    assert_eq!(elements(&app).matches('O').count(), 1);

    // Left as it is, and said so.
    let script = label_box().type_text("Qqq").then(enter()).then(keys("x"));
    let app = suite.play("x on what is no name", after("c1"), script);
    assert_eq!(elements(&app), "C Qqq");

    for (what, typed, shown) in [
        ("a subscript", "CH_2", "CH_2"),
        ("a superscript", "R^+", "R^+"),
        ("bold", "**R**", "**R**"),
        ("italic", "//t//Bu", "//t//Bu"),
        ("digits, which are subscripts", "CH2OH", "CH_2OH"),
    ] {
        let script = label_box().type_text(typed).then(enter());
        let app = suite.play(what, after("c1"), script);
        assert_eq!(label(&app, 1), shown, "{what}");
    }
    let script = label_box().type_text("Fe2+").then(enter());
    let app = suite.play("an ion", after("c1"), script);
    let iron = &editor(&app).molecule.atoms[1];
    assert_eq!((iron.element.as_str(), iron.charge), ("Fe", 2));

    let script = label_box().type_text("Ph").key(Key::Escape).wait(2);
    let app = suite.play("Escape leaves it as it was", after("c1g"), script);
    assert_eq!(
        (open_box(editor(&app)).as_str(), label(&app, 1).as_str()),
        ("none", "C")
    );
    assert_eq!(selected(&app), [1], "the selection stays");
    assert_eq!(history(&app), 2);

    let script = label_box().type_text("Ph").click(FREE).wait(2);
    let app = suite.play(
        "a click elsewhere takes it and draws nothing",
        after("c1g"),
        script,
    );
    assert_eq!(elements(&app), "C Ph");
    assert_eq!(selected(&app), [1], "the selection stays");

    // On an atom, "O" would be an O, and a digit a chain.
    let script = label_box().then(keys("Oa1")).key(Key::Delete).wait(2);
    let app = suite.play("the keys are the box's", after("c1"), script);
    assert_eq!(elements(&app), "C C");
    suite.check();
}

/// The box for a text on the page.
#[test]
fn the_text_box() {
    let mut suite = keys_suite("keys_text_box");
    let open = || Script::new().click("Text").click(FREE).wait(2);

    let app = suite.play(
        "typed, and Enter",
        start(),
        open().type_text("H_2O").then(enter()),
    );
    assert_eq!(texts(&app), ["H_2O"]);
    assert_eq!(history(&app), 1);
    let app = suite.play("typed, and a click elsewhere", start(), {
        open()
            .type_text("25")
            .click(FREE + vec2(-200.0, 150.0))
            .wait(2)
    });
    assert_eq!(texts(&app), ["25"]);
    // The documentation has this click do nothing else, but the Text tool opens the next box
    // with it: not asserted, one way or the other.
    let app = suite.play("typed, and Escape", start(), {
        open().type_text("no").key(Key::Escape).wait(2)
    });
    assert_eq!((texts(&app).len(), history(&app)), (0, 0));

    let line = chord(Modifiers::SHIFT, Key::Enter).wait(2);
    let script = open().type_text("one").then(line).type_text("two");
    let app = suite.play("Shift+Enter begins a line", start(), script.then(enter()));
    assert_eq!(texts(&app), ["one\ntwo"]);

    let symbol = || chord(scripts::CTRL, Key::G).wait(2);
    let script = open().then(symbol()).type_text("D").then(symbol());
    let app = suite.play(
        "Ctrl+G, Greek and back",
        start(),
        script.type_text("H").then(enter()),
    );
    let texts_ = texts(&app);
    let shown = chembuider_rs::widget::rich_text::RichText::parse(&texts_[0]);
    let fonts: Vec<_> = shown.styles_in(0..2);
    assert_eq!(
        fonts.iter().map(|s| s.is_symbol()).collect::<Vec<_>>(),
        [true, false]
    );

    let arrow = || {
        let mut app = start();
        let from = FREE + vec2(-100.0, 0.0);
        let script = Script::new().click("Reaction arrow");
        let script = script.drag_to(from, FREE + vec2(100.0, 0.0), 6).wait(20);
        script.then(away()).run(&mut app);
        app
    };
    let both = || {
        let above = Script::new().type_text("K_2CO_3").key(Key::Tab).wait(2);
        above.type_text("dioxane").key(Key::Tab).wait(2)
    };
    let backtick = || Script::new().key(Key::Backtick).wait(2);
    let single = || Script::new().click("Single bond").wait(2);
    let select = || Script::new().click("Select").click(FREE).then(away());
    for (what, open, steps) in [
        (
            "conditions over and under an arrow",
            single().then(over(At::from(FREE))).then(backtick()),
            3,
        ),
        (
            "conditions by a double-click",
            // Not so soon after the click on the button that it makes a triple click of them.
            Script::new()
                .click("Select")
                .wait(40)
                .click(FREE)
                .click(FREE)
                .wait(2),
            3,
        ),
        (
            "conditions from the menu",
            select().then(menu("Reaction", "Reaction conditions text `").wait(3)),
            3,
        ),
        (
            "conditions from the menu, for the arrow just drawn",
            menu("Reaction", "Reaction conditions text `").wait(3),
            3,
        ),
    ] {
        let app = suite.play(what, arrow(), open.then(both()));
        assert_eq!(texts(&app), ["K_2CO_3", "dioxane"], "{what}");
        assert_eq!(open_box(editor(&app)), "none", "{what}");
        assert_eq!(history(&app), steps, "{what}: the arrow and each text");
        let objects = editor(&app).molecule.objects.iter();
        let arrow = the_arrow(&editor(&app).molecule);
        let (middle, line) = ((arrow.tail[0] + arrow.head[0]) / 2.0, arrow.tail[1]);
        let at: Vec<_> = objects.filter_map(|o| o.as_text()).map(|t| t.pos).collect();
        assert!(close(at[0][0], middle) && close(at[1][0], middle), "{what}");
        assert!(at[0][1] < line && line < at[1][1], "{what}: over and under");
        assert_ne!(editor(&app).tool, chembuider_rs::Tool::Text, "{what}");
    }

    // Of two arrows the one just drawn; another thing done since, it is the Text tool.
    let second = |then: Script| {
        let down = vec2(0.0, 160.0);
        let script = Script::new().drag_to(
            FREE + vec2(-100.0, 0.0) + down,
            FREE + vec2(100.0, 0.0) + down,
            6,
        );
        let script = script.wait(20).then(away()).then(then);
        script.then(menu("Reaction", "Reaction conditions text `").wait(3))
    };
    let app = suite.play(
        "conditions from the menu, for the later of two arrows",
        arrow(),
        second(Script::new()).then(both()),
    );
    let arrows = editor(&app).molecule.objects.iter();
    let lines: Vec<_> = arrows
        .filter_map(|o| o.as_arrow())
        .map(|a| a.tail[1])
        .collect();
    let texts_at = editor(&app).molecule.objects.iter();
    let at: Vec<_> = texts_at
        .filter_map(|o| o.as_text())
        .map(|t| t.pos[1])
        .collect();
    assert_eq!((lines.len(), at.len()), (2, 2));
    assert!(at[0] < lines[1] && lines[1] < at[1] && at[0] > lines[0] + 1.0);
    let app = suite.play(
        "of two arrows none is meant",
        arrow(),
        second(
            Script::new()
                .click("Single bond")
                .click(FREE + vec2(0.0, 60.0))
                .then(away()),
        ),
    );
    assert_eq!(open_box(editor(&app)), "none");
    assert_eq!(editor(&app).tool, chembuider_rs::Tool::Text);

    let script = open().type_text("wide").click(At::from("Bold")).wait(2);
    let app = suite.play("the format section is part of the typing", start(), script);
    assert_eq!(open_box(editor(&app)), "text \"**wide**\"");
    let app = suite.play("the format section, and Enter", app, enter());
    assert_eq!(texts(&app), ["**wide**"]);

    let again = |app: &App| {
        let at = on_screen(app, editor(app).molecule.objects[0].as_text().unwrap().pos);
        At::from(at + vec2(8.0, -4.0)).within([20.0, 14.0])
    };
    let mut app = start();
    text(FREE, "old").run(&mut app);
    let at = again(&app);
    let script = Script::new().click(at.clone()).wait(2);
    let script = script.then(select_all()).type_text("new").then(enter());
    let app = suite.play("one there is, with the Text tool", app, script);
    assert_eq!(texts(&app), ["new"]);
    for tool in TOOLS {
        let mut app = start();
        text(FREE, "old").run(&mut app);
        let at = again(&app);
        let ready = Script::new().click(tool).wait(20);
        let app = suite.play(format!("a double-click on it, {tool}"), app, {
            ready.click(at.clone()).click(at).wait(3)
        });
        let opens = !["Eraser", "Reaction arrow"].contains(&tool);
        let shown = if opens { "text \"old\"" } else { "none" };
        assert_eq!(open_box(editor(&app)), shown, "{tool}");
    }

    let script = open().then(keys("Oa1")).key(Key::Delete).wait(2);
    let app = suite.play("the keys are the box's", start(), script);
    assert_eq!(elements(&app), "");
    suite.check();
}

/// The box for the angle to turn the selection by.
#[test]
fn the_angle_box() {
    let mut suite = keys_suite("keys_angle_box");
    let ring = || {
        let mut app = after("ca");
        select_all().run(&mut app);
        app
    };
    let ask = || chord(scripts::CTRL, Key::R).wait(2);
    for (name, typed, turn) in [
        ("30°", "30", 30.0),
        ("-45°", "-45", 315.0),
        ("12.5°", "12.5", 12.5),
        ("90° in full-width digits", "\u{ff19}\u{ff10}", 90.0),
    ] {
        let app = ring();
        let (before, steps) = (places(&app), history(&app));
        let script = ask().type_text(typed).then(enter());
        let app = suite.play(name, app, script);
        let by = turned(&before, &places(&app));
        assert!((by - turn).abs() < 0.2, "{typed}: turned by {by}");
        assert_eq!(open_box(editor(&app)), "none");
        assert_eq!(selected(&app).len(), 6, "the selection stays");
        assert_eq!(history(&app), steps + 1);
    }

    let app = ring();
    let before = places(&app);
    let app = suite.play(
        "no number, and Enter",
        app,
        ask().type_text("abc").then(enter()),
    );
    assert_eq!(open_box(editor(&app)), "angle");
    let app = suite.play("Escape", app, Script::new().key(Key::Escape).wait(2));
    assert_eq!(open_box(editor(&app)), "none");
    assert_eq!((places(&app), selected(&app).len()), (before.clone(), 6));
    let app = suite.play(
        "a click elsewhere",
        app,
        ask().type_text("30").click(FREE).wait(2),
    );
    assert_eq!(open_box(editor(&app)), "none");
    assert_eq!((places(&app), selected(&app).len()), (before, 6));

    let app = suite.play(
        "from the menu",
        app,
        menu("Structure", "Rotate… Ctrl+R").wait(3),
    );
    assert_eq!(open_box(editor(&app)), "angle");
    let app = suite.play("one atom is not turned", after("cag"), ask());
    assert_eq!(open_box(editor(&app)), "none");
    suite.check();
}

/// The box for a value of the reaction table.
#[test]
fn the_cell_box() {
    let mut suite = keys_suite("keys_cell_box").observe(|app, seen| {
        see_keys(app, seen);
        for (what, values) in table_rows(app) {
            seen.set(&what, values);
        }
    });
    let ready = || {
        let mut app = after("_←←←c1_→→→→→c1");
        let ends = [1, 2].map(|n| on_screen(&app, places(&app)[n]));
        let arrow = Script::new().click("Reaction arrow");
        let arrow = arrow.drag_to(ends[0] + vec2(40.0, 0.0), ends[1] - vec2(40.0, 0.0), 6);
        let table = arrow.wait(20).click("Insert reaction table").wait(20);
        let table = table.click(AWAY).wait(20);
        table.click("Select").wait(20).run(&mut app);
        app
    };
    let mass = |app: &App| {
        let rows = table_rows(app.state());
        let row = rows.iter().find(|(what, _)| what.ends_with("Sample Mass"));
        row.expect("the row").1.clone()
    };
    let app = ready();
    let cell = reactant_cell(&app, 0, "Sample Mass");
    let open = Script::new().click(cell.clone()).click(cell).wait(2);
    let empty = mass(&app);

    let app = suite.play(
        "typed, and Enter",
        app,
        open.clone().type_text("1.00g").then(enter()),
    );
    assert_eq!(open_box(editor(&app)), "none");
    assert!(mass(&app).contains("1.00"), "{:?}", mass(&app));

    let script = open.clone().type_text("2.00g").key(Key::Escape).wait(2);
    let app = suite.play("typed, and Escape", ready(), script);
    assert_eq!(
        (open_box(editor(&app)), mass(&app)),
        ("none".to_owned(), empty.clone())
    );

    let script = open.clone().type_text("3.00g").click(FREE).wait(2);
    let app = suite.play("typed, and a click elsewhere", ready(), script);
    assert_eq!(open_box(editor(&app)), "none");
    assert!(mass(&app).contains("3.00"), "{:?}", mass(&app));

    let app = suite.play(
        "no value, and Enter",
        ready(),
        open.clone().type_text("abc").then(enter()),
    );
    assert!(open_box(editor(&app)).starts_with("cell"));
    assert_eq!(mass(&app), empty);

    // Over the end of a row, past cells left alone, back, and out before the first.
    let tab = |held| chord(held, Key::Tab).wait(2);
    let next = || tab(Modifiers::NONE);
    let app = ready();
    let cell = reactant_cell(&app, 0, "Equivalents");
    let steps = history(&app);
    let script = Script::new().click(cell.clone()).click(cell).wait(2);
    let script = script.type_text("2").then(next()).type_text("5.00g");
    let script = script.then(next()).then(next()).then(tab(Modifiers::SHIFT));
    let app = suite.play("Tab from cell to cell", app, script);
    let value = |app: &App, name: &str| {
        let rows = table_rows(app.state());
        let row = rows
            .iter()
            .find(|(what, _)| *what == format!("Reactants {name}"));
        row.expect("the row").1.clone()
    };
    assert!(value(&app, "Equivalents").starts_with('2'));
    assert!(value(&app, "Sample Mass").starts_with("5.00"));
    assert_eq!(history(&app), steps + 2, "a step for each value");
    let edit = editor(&app).table_edit.as_ref().expect("a box is open");
    assert_eq!(REACTANT_ROWS[edit.cell.row], "%Weight");
    let back = tab(Modifiers::SHIFT)
        .then(tab(Modifiers::SHIFT))
        .then(tab(Modifiers::SHIFT));
    let app = suite.play("Shift+Tab, out before the first", app, back);
    assert_eq!(open_box(editor(&app)), "none");
    assert_eq!(history(&app), steps + 2);

    let mut app = ready();
    let opened = open.type_text("4.00g").wait(90);
    opened.run(&mut app);
    let (steps, typed) = (history(&app), open_box(editor(&app)));
    let undo = chord(scripts::CTRL, Key::Z).wait(2);
    let app = suite.play("Ctrl+Z undoes the typing", app, undo);
    assert_eq!(history(&app), steps, "the drawing is as it was");
    assert!(open_box(editor(&app)).starts_with("cell"));
    assert_ne!(open_box(editor(&app)), typed);
    suite.check();
}

/// What the keys with Ctrl do while something is being typed: the column "While typing".
#[test]
fn ctrl_keys_while_typing() {
    let mut suite = keys_suite("keys_typing");
    let ctrl = |key| chord(scripts::CTRL, key).wait(2);
    let ctrl_shift = |key| chord(scripts::CTRL | Modifiers::SHIFT, key).wait(2);

    // Three atoms selected of a pentane, which could be turned and flipped, and moved out of the
    // middle, which Ctrl+0 would take it back to.
    let ready = || {
        let mut app = after("cZg↓g↓g");
        app.state_mut().docs[0].editor.pan = vec2(-60.0, 40.0);
        app
    };
    let field = || {
        menu("Tools", "Manage fragments ")
            .wait(20)
            .click(name_field())
            .wait(2)
    };
    let boxes: [(&str, Script); 3] = [
        ("label", label_box()),
        ("text", Script::new().click("Text").click(FREE).wait(2)),
        ("field of a window", field()),
    ];
    for (name, open) in boxes {
        let mut app = ready();
        app.state_mut().docs[0]
            .editor
            .set_cleanup_engine(Paced { frames: FOR_EVER });
        open.run(&mut app);
        let is_field = name.starts_with("field");
        let shown = |app: &App| open_box(editor(app)).split(' ').next().unwrap().to_owned();
        let kind = if is_field { "none" } else { name };
        assert_eq!(shown(&app), kind);
        assert!(app.ctx.text_edit_focused());

        let (before, steps, pan) = (places(&app), history(&app), editor(&app).pan);
        let off = ctrl(Key::Num0).then(ctrl(Key::R)).then(ctrl_shift(Key::F));
        let off = match name {
            // There they are for the text in the box.
            "text" => off,
            _ => off.then(ctrl(Key::B)).then(ctrl(Key::I)),
        };
        let app = suite.play(format!("{name}: what is off"), app, off.then(select_all()));
        assert_eq!((places(&app), history(&app)), (before, steps), "{name}");
        assert_eq!(editor(&app).pan, pan, "{name}");
        assert_eq!(selected(&app), [2, 3, 4], "{name}");
        assert_eq!(shown(&app), kind);

        let app = suite.play(format!("{name}: Ctrl+3 is on"), app, ctrl(Key::Num3));
        assert_eq!(editor(&app).tool, Tool::Eraser);
        let app = suite.play(format!("{name}: Ctrl+K is on"), app, ctrl(Key::K));
        assert!(editor(&app).is_cleaning());
        let app = suite.play(format!("{name}: Ctrl+K stops it too"), app, ctrl(Key::K));
        assert!(!editor(&app).is_cleaning());
    }

    // Undo: the typing in a text and an angle (and in a cell: `the_cell_box`), the drawing in a label and other fields.
    let undo = || ctrl(Key::Z);
    let app = after("c11←");
    let script = label_box().type_text("Ph").then(undo());
    let app = suite.play("label: Ctrl+Z undoes the drawing", app, script);
    assert_eq!(elements(&app), "C C");
    let app = suite.play("label: Ctrl+Y does it again", app, ctrl(Key::Y));
    assert_eq!(elements(&app), "C C C");

    let mut app = after("c11");
    let open = Script::new().click("Text").click(FREE).wait(2);
    open.type_text("text").wait(90).run(&mut app);
    let app = suite.play("text: Ctrl+Z undoes the typing", app, undo());
    assert_eq!(elements(&app), "C C C");
    assert_ne!(open_box(editor(&app)), "text \"text\"");
    assert!(open_box(editor(&app)).starts_with("text"));

    let mut app = after("ca");
    let ask = select_all().then(ctrl(Key::R));
    ask.type_text("30").wait(90).run(&mut app);
    let app = suite.play("angle: Ctrl+Z undoes the typing", app, undo());
    assert_eq!(elements(&app), "C C C C C C");
    assert_eq!(open_box(editor(&app)), "angle");

    let mut app = after("c11");
    field().type_text("ab").run(&mut app);
    let app = suite.play("field: Ctrl+Z undoes the drawing", app, undo());
    assert_eq!(elements(&app), "C C");
    suite.check();
}

/// A field of another part of the window has the keys, but not the mouse, and a click on the
/// canvas gives them back.
#[test]
fn a_field_has_the_keys() {
    let mut suite = keys_suite("keys_field");
    let mut app = after("c1");
    let field = menu("Tools", "Manage fragments ")
        .wait(20)
        .click(name_field());
    field.wait(2).run(&mut app);
    let app = suite.play("the keys are the field's", app, {
        keys("Oa1").key(Key::Delete).wait(2)
    });
    assert_eq!((elements(&app).as_str(), history(&app)), ("C C", 2));

    let free = canvas_center() + vec2(-200.0, 280.0);
    let app = suite.play(
        "a click on the page draws",
        app,
        Script::new().click(free).wait(20),
    );
    assert_eq!(elements(&app), "C C C");
    assert!(!app.ctx.text_edit_focused());
    let app = suite.play("and the keys are the page's again", app, keys("O"));
    assert_eq!(elements(&app), "C C O");
    suite.check();
}

/// The field for the name of a new fragment. It has no name of its own, only a label beside it.
fn name_field() -> At {
    At::from("Name").offset(vec2(80.0, 0.0))
}
