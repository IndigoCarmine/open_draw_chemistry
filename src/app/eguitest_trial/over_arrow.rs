//! Placing things over and under an arrow, in a frame and out of one, drawn as a person draws: the
//! condensation of barbituric acid with benzaldehyde, and ethanol over its arrow.
//!
//! What must come of it is measured on the drawing: how far the box of what is there is from the
//! arrow's middle, and from its shaft.

use super::*;
use chembuider_rs::molecule::on_arrow::DEFAULT_ARROW_GAP;
use chembuider_rs::molecule::{ArrowSide, Molecule, OnArrow, PageObject};
use chembuider_rs::widget::scene::{MoleculeScene, RenderTransform};
use chembuider_rs::widget::{SCALE_FACTOR, fonts};
use std::collections::HashSet;

/// A point, in the drawing's own units.
const PT: f32 = BOND / 14.4;
/// Off the canvas, where no key is meant for what is under the pointer.
const AWAY: &str = "Fit to window";
/// Where the arrow is dragged from and to.
const ARROW: [[f32; 2]; 2] = [[2.5, 0.0], [6.5, 0.0]];

type Places<'a> = &'a dyn Fn(f32, f32) -> Pos2;

fn atom(at: Pos2) -> At {
    At::from(at).within([20.0, 20.0])
}

fn pick(element: &str, bond: &str) -> Script {
    Script::new()
        .click(At::role(Role::Button, element))
        .click(bond)
}

/// The ring of barbituric acid, its middle at `x` 0, with its four other atoms: what is at its lower
/// right is left to draw.
fn barbituric(at: Places, x: f32) -> Script {
    let to = |dx: f32, dy: f32| atom(at(x + dx, dy));
    let nh = |dx: f32, dy: f32| {
        Script::new()
            .move_to(to(dx, dy))
            .wait(2)
            .key(Key::N)
            .wait(2)
    };
    Script::new()
        .click("Cyclohexane")
        .click(At::from(at(x, 0.0)).within([40.0, 40.0]))
        .wait(20)
        .then(nh(BOND / 2.0, -RING))
        .then(nh(-BOND, 0.0))
        .then(pick("O", "Double bond"))
        .drag_to(to(BOND, 0.0), to(2.0 * BOND, 0.0), 6)
        .wait(20)
        .drag_to(to(-BOND / 2.0, -RING), to(-BOND, -2.0 * RING), 6)
        .wait(20)
        .drag_to(to(-BOND / 2.0, RING), to(-BOND, 2.0 * RING), 6)
        .wait(20)
}

fn benzene(at: Places, x: f32, y: f32) -> Script {
    Script::new()
        .click("Benzene ring")
        .click(At::from(at(x, y)).within([40.0, 40.0]))
        .wait(20)
}

/// `text` typed with the Text tool where the pointer is clicked.
fn text(at: Pos2, text: &str) -> Script {
    Script::new()
        .click("Text")
        .click(At::from(at).within([40.0, 40.0]))
        .wait(3)
        .type_text(text)
        .key(Key::Enter)
        .wait(3)
}

fn select(app: &mut App) {
    Script::new()
        .click("Select")
        .move_to(AWAY)
        .key(Key::Escape)
        .wait(3)
        .run(app);
}

/// The reaction as it is drawn, zoomed out for room, `frame`d in a row or not.
fn reaction(frame: bool) -> App {
    let mut app = start();
    Script::new().click("Collapse panel").wait(20).run(&mut app);
    zoom_out(&mut app, 6);
    let at = page(&mut app);
    let at: Places = &at;
    let (acid, aldehyde, product) = (-9.0, 0.0, 10.5);
    let draw = barbituric(at, acid)
        .then(text(at(-4.2, 0.2), "+"))
        .then(benzene(at, aldehyde, 0.0))
        .then(pick("C", "Single bond"))
        .drag_to(
            atom(at(aldehyde - BOND, 0.0)),
            atom(at(aldehyde - 2.0 * BOND, 0.0)),
            6,
        )
        .wait(20)
        .then(pick("O", "Double bond"))
        .drag_to(
            atom(at(aldehyde - 2.0 * BOND, 0.0)),
            atom(at(aldehyde - 2.5 * BOND, -RING)),
            6,
        )
        .wait(20)
        .click("Reaction arrow")
        .drag_to(
            At::from(at(ARROW[0][0], 0.0)).within([40.0, 40.0]),
            At::from(at(ARROW[1][0], 0.0)).within([40.0, 40.0]),
            6,
        )
        .wait(5)
        .then(barbituric(at, product))
        .then(benzene(at, product + 3.0 * BOND, 2.0 * RING))
        .then(pick("C", "Double bond"))
        .drag_to(
            atom(at(product + BOND / 2.0, RING)),
            atom(at(product + BOND, 2.0 * RING)),
            6,
        )
        .wait(20)
        .click("Single bond")
        .drag_to(
            atom(at(product + BOND, 2.0 * RING)),
            atom(at(product + 2.0 * BOND, 2.0 * RING)),
            6,
        )
        .wait(20);
    draw.run(&mut app);
    select(&mut app);
    let sides = {
        let mol = molecule(&app);
        mol.reaction_sides(Some(the_arrow(mol)))
    };
    let formula = |atoms: &Vec<u32>| {
        let mol = molecule(&app).substructure(atoms);
        chembuider_rs::reaction::MolecularFormula::of(&mol).plain()
    };
    let formulas = |side: &[Vec<u32>]| side.iter().map(formula).collect::<Vec<_>>();
    assert_eq!(formulas(&sides.reactants), ["C4H4N2O3", "C7H6O"]);
    assert_eq!(formulas(&sides.products), ["C11H8N2O3"]);
    if frame {
        // Everything there is, in a row.
        Script::new()
            .move_to(AWAY)
            .then(chord(scripts::CTRL, Key::A))
            .wait(2)
            .click("Arrange in a frame")
            .wait(3)
            .click("Row")
            .wait(5)
            .run(&mut app);
        assert_eq!(molecule(&app).layouts[0].cells.len(), 5);
        select(&mut app);
    }
    app
}

fn molecule(app: &App) -> &Molecule {
    &app.state().docs[0].editor.molecule
}

/// Puts what the keys and the pointer have done behind, for a drag to begin afresh.
fn drag(app: &mut App, from: [f32; 2], to: [f32; 2]) {
    let at = page(app);
    let place = |p: [f32; 2]| At::from(at(p[0], p[1])).within([12.0, 12.0]);
    Script::new()
        .drag_to(place(from), place(to), 10)
        .wait(5)
        .run(app);
}

fn text_id(app: &App, what: &str) -> u32 {
    let texts = molecule(app).objects.iter().filter_map(|o| o.as_text());
    let mut texts = texts.filter(|t| t.text == what);
    texts.next().unwrap_or_else(|| panic!("{what}")).id
}

/// The boxes of the drawing, as it is shown: from left, top, right to bottom.
fn room(app: &App, id: u32) -> [f32; 4] {
    let mol = molecule(app);
    let mut fonts = fonts::standalone_fonts();
    let mut view = fonts.with_pixels_per_point(1.0);
    let xf = RenderTransform {
        coord_scale: SCALE_FACTOR,
        offset: egui::Vec2::ZERO,
        visual_scale: 1.0,
    };
    let style = &app.state().docs[0].editor.config.style;
    let scene = MoleculeScene::build(mol, style, xf, |job| view.layout_job(job));
    let mut all = egui::Rect::NOTHING;
    let mut own = scene.objects.iter().filter(|o| o.object_id == id);
    if let Some(object) = own.next() {
        all = object.rect;
    }
    for atoms in mol.structures().into_iter().filter(|s| s.contains(&id)) {
        for id in atoms {
            let [x, y] = mol.atom_by_id(id).unwrap().pos;
            all.extend_with(pos2(x, y) * SCALE_FACTOR);
            if let Some(label) = scene.labels.get(&id) {
                all |= label.rect;
            }
        }
    }
    [all.min.x, all.min.y, all.max.x, all.max.y].map(|v| v / SCALE_FACTOR)
}

/// `ids` are one after the other on `side` of the arrow, in the middle of it and `gap` points clear.
#[track_caller]
fn assert_on(app: &App, ids: &[u32], side: ArrowSide, gap: f32) {
    let mol = molecule(app);
    let arrow = the_arrow(mol);
    let on: Vec<&OnArrow> = mol.on_arrow(arrow.id).filter(|o| o.side == side).collect();
    assert_eq!(on.len(), ids.len(), "{side:?}: {on:?}");
    let d = [arrow.head[0] - arrow.tail[0], arrow.head[1] - arrow.tail[1]];
    let long = d[0].hypot(d[1]);
    let u = d.map(|v| v / long);
    let mut n = [u[1], -u[0]];
    let up = if n[1].abs() > 1e-3 { n[1] } else { n[0] } < 0.0;
    if up != (side == ArrowSide::Above) {
        n = n.map(|v| -v);
    }
    let middle = [0, 1].map(|k| (arrow.tail[k] + arrow.head[k]) / 2.0);
    let mut from = 0.0;
    for &id in ids {
        let [x0, y0, x1, y1] = room(app, id);
        let along =
            |p: [f32; 2], n: [f32; 2]| ((p[0] - middle[0]) * n[0] + (p[1] - middle[1]) * n[1]) / PT;
        let off = along([(x0 + x1) / 2.0, (y0 + y1) / 2.0], u);
        assert!(off.abs() < 0.05, "{id}: {off} pt off the middle");
        let far = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|p| along(p, n));
        let near = far.iter().copied().fold(f32::INFINITY, f32::min);
        assert!((near - from - gap).abs() < 0.05, "{id}: {near} pt out");
        from = far.iter().copied().fold(0.0, f32::max);
    }
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// None of the structures, nor the "+", is under another or under what is at the arrow.
#[track_caller]
fn assert_apart(app: &App, ids: &[u32]) {
    let mol = molecule(app);
    let on: HashSet<u32> = mol
        .on_arrow(the_arrow(mol).id)
        .flat_map(|on| on.what.atoms.clone())
        .collect();
    let mut rooms: Vec<[f32; 4]> = mol
        .structures()
        .iter()
        .filter(|s| !on.contains(&s[0]))
        .map(|s| room(app, s[0]))
        .collect();
    rooms.extend(ids.iter().map(|&id| room(app, id)));
    rooms.push(room(app, text_id(app, "+")));
    for (k, a) in rooms.iter().enumerate() {
        for b in &rooms[k + 1..] {
            assert!(!overlap(*a, *b), "{a:?} {b:?}");
        }
    }
}

fn places(app: &App) -> Vec<[f32; 2]> {
    let mol = molecule(app);
    let objects = mol.objects.iter().flat_map(|o| o.key_points());
    mol.atoms.iter().map(|a| a.pos).chain(objects).collect()
}

#[track_caller]
fn assert_same_places(a: &[[f32; 2]], b: &[[f32; 2]]) {
    assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(b) {
        assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 0.02, "{a:?} {b:?}");
    }
}

fn clean_up(app: &mut App) {
    let keys = Modifiers::SHIFT | scripts::CTRL;
    Script::new()
        .move_to(AWAY)
        .then(chord(keys, Key::K))
        .wait(5)
        .run(app);
}

fn key(app: &mut App, modifiers: Modifiers, key: Key) {
    Script::new()
        .move_to(AWAY)
        .then(chord(modifiers, key))
        .wait(5)
        .run(app);
}

const GAP: f32 = DEFAULT_ARROW_GAP;
use ArrowSide::{Above, Below};

/// The picture asked for: the reaction in a frame, EtOH written far over it and dragged over the
/// arrow, and then "reflux" under it. Neither is in the row, both stay where they belong, and each is a
/// step to undo.
#[test]
fn a_text_dragged_over_the_arrow_of_a_frame() {
    let mut app = reaction(true);
    let at = page(&mut app);
    text(at(8.0, -7.0), "EtOH").run(&mut app);
    text(at(-4.0, 7.0), "reflux").run(&mut app);
    select(&mut app);
    let (etoh, reflux) = (text_id(&app, "EtOH"), text_id(&app, "reflux"));

    // Cleaned up as it is, what is outside the frame is left outside it.
    let was = [room(&app, etoh), room(&app, reflux)];
    clean_up(&mut app);
    clean_up(&mut app);
    assert_eq!([room(&app, etoh), room(&app, reflux)], was);

    let before = places(&app);
    for (id, by, on) in [(etoh, -1.0, Above), (reflux, 1.1, Below)] {
        let r = room(&app, id);
        let arrow = the_arrow(molecule(&app)).clone();
        let to = [
            (arrow.tail[0] + arrow.head[0]) / 2.0 + 0.6,
            arrow.tail[1] + by,
        ];
        drag(&mut app, [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0], to);
        assert_on(&app, &[id], on, GAP);
    }
    assert_eq!(
        molecule(&app).layouts[0].cells.len(),
        5,
        "none is in the row"
    );
    assert_apart(&app, &[etoh, reflux]);
    key(&mut app, scripts::CTRL, Key::Z);
    assert_on(&app, &[etoh], Above, GAP);
    assert_on(&app, &[], Below, GAP);
    key(&mut app, scripts::CTRL, Key::Z);
    assert_same_places(&places(&app), &before);
    key(&mut app, scripts::CTRL, Key::Y);
    key(&mut app, scripts::CTRL, Key::Y);

    let check = |app: &App| {
        assert_on(app, &[etoh], Above, GAP);
        assert_on(app, &[reflux], Below, GAP);
        assert_apart(app, &[etoh, reflux]);
    };
    check(&app);
    clean_up(&mut app);
    check(&app);
    let once = places(&app);
    clean_up(&mut app);
    check(&app);
    assert_same_places(&places(&app), &once);
    menu("Reaction", "Align structures with the product")
        .wait(4)
        .run(&mut app);
    check(&app);
    key(&mut app, scripts::CTRL, Key::K);
    for _ in 0..2000 {
        if !app.state().docs[0].editor.is_cleaning() {
            break;
        }
        app.run_steps(1);
    }
    app.run_steps(3);
    check(&app);

    // Saved as a file and opened again, and then changed.
    let name = format!("odc-over-arrow-{}.cdx", std::process::id());
    let path = std::env::temp_dir().join(name);
    let doc = &mut app.state_mut().docs[0];
    doc.save_as(&path, crate::io::Format::Cdx).expect("saved");
    let mut again = start();
    let read = crate::io::load(&path).expect("read").molecule;
    std::fs::remove_file(&path).unwrap();
    again.state_mut().docs[0].editor.molecule = read;
    again.run_steps(3);
    check(&again);
    clean_up(&mut again);
    check(&again);

    // Dragged away it is off the arrow, and the other one is not.
    let r = room(&app, etoh);
    drag(
        &mut app,
        [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0],
        [r[0], r[1] - 7.0],
    );
    assert_on(&app, &[], Above, GAP);
    assert_on(&app, &[reflux], Below, GAP);
}

/// The same by the menu, with ethanol drawn as a structure and a wide one under the arrow: the row makes
/// room for them, the arrow stays as long as it was, and the gap set is the gap there is.
#[test]
fn structures_placed_by_the_menu_in_a_frame() {
    let mut app = reaction(true);
    let at = page(&mut app);
    let (x, y) = (2.0, -7.0);
    Script::new()
        .then(pick("C", "Single bond"))
        .click(atom(at(x, y)))
        .wait(20)
        .drag_to(
            atom(at(x, y)),
            atom(at(x + 2.0 * RING / 2.0, y - BOND / 2.0)),
            6,
        )
        .wait(20)
        .click(At::role(Role::Button, "O"))
        .drag_to(
            atom(at(x + RING, y - BOND / 2.0)),
            atom(at(x + 2.0 * RING, y)),
            6,
        )
        .wait(20)
        .then(benzene(&at, 0.0, 7.0))
        .then(pick("C", "Single bond"))
        .drag_to(atom(at(BOND, 7.0)), atom(at(2.0 * BOND, 7.0)), 6)
        .wait(20)
        .then(benzene(&at, 4.0 * BOND, 7.0))
        .run(&mut app);
    select(&mut app);
    let long = |app: &App| {
        let a = the_arrow(molecule(app));
        a.head[0] - a.tail[0]
    };
    let was = long(&app);
    let with = |app: &App, p: [f32; 2]| {
        let near = |a: &&chembuider_rs::Atom| (a.pos[0] - p[0]).hypot(a.pos[1] - p[1]) < 0.4;
        molecule(app).atoms.iter().find(near).expect("an atom").id
    };
    let (ethanol, wide) = (with(&app, [x, y]), with(&app, [BOND, 7.0]));
    for (p, item) in [
        ([x, y], "Place above the arrow"),
        ([BOND, 7.0], "Place below the arrow"),
    ] {
        let at = page(&mut app);
        let on = atom(at(p[0], p[1]));
        Script::new()
            .wait(40)
            .click(on.clone())
            .click(on)
            .wait(3)
            .then(menu("Reaction", item))
            .wait(4)
            .run(&mut app);
        assert_eq!(app.state().status, "Placed on the arrow");
        select(&mut app);
    }
    let check = |app: &App, gap: f32| {
        assert_on(app, &[ethanol], Above, gap);
        assert_on(app, &[wide], Below, gap);
        assert_apart(app, &[ethanol, wide]);
        assert!((long(app) - was).abs() < 1e-3, "the arrow is as it was");
    };
    check(&app, GAP);
    clean_up(&mut app);
    check(&app, GAP);
    let once = places(&app);
    clean_up(&mut app);
    assert_same_places(&places(&app), &once);

    // Another gap, typed into the menu's field: for these too, and as one step.
    set_gap(&mut app, "8");
    check(&app, 8.0);
    select(&mut app);
    key(&mut app, scripts::CTRL, Key::Z);
    check(&app, GAP);
    key(&mut app, scripts::CTRL, Key::Y);
    check(&app, 8.0);

    let sides = {
        let mol = molecule(&app);
        mol.reaction_sides(Some(the_arrow(mol)))
    };
    assert_eq!((sides.reactants.len(), sides.products.len()), (4, 1));
}

/// The backtick in a frame, with a structure over the arrow already: the text goes out beyond that and
/// is opened again, and the row moves with them.
#[test]
fn conditions_typed_over_a_structure_in_a_frame() {
    let mut app = reaction(true);
    let at = page(&mut app);
    // A ring dropped right over the arrow in the frame, by a click there.
    let arrow = the_arrow(molecule(&app)).clone();
    let middle = (arrow.tail[0] + arrow.head[0]) / 2.0;
    benzene(&at, middle + 0.3, -7.5).run(&mut app);
    select(&mut app);
    let ring = molecule(&app).atoms.last().unwrap().id;
    let double = atom(at(middle + 0.3 + BOND, -7.5));
    Script::new()
        .wait(40)
        .click(double.clone())
        .click(double)
        .wait(3)
        .run(&mut app);
    drag(&mut app, [middle + 0.3 + BOND, -7.5], [middle + 1.4, -2.0]);
    assert_on(&app, &[ring], Above, GAP);
    select(&mut app);

    let over = |app: &mut App| {
        let a = the_arrow(molecule(app)).clone();
        let at = page(app);
        Script::new()
            .move_to(At::from(at(a.tail[0] + 0.3, a.tail[1])).within([12.0, 8.0]))
            .wait(2)
            .key(Key::Backtick)
            .wait(3)
            .run(app);
    };
    over(&mut app);
    Script::new()
        .type_text("EtOH, piperidine")
        .key(Key::Tab)
        .wait(3)
        .type_text("reflux")
        .key(Key::Enter)
        .wait(5)
        .run(&mut app);
    let (etoh, reflux) = (text_id(&app, "EtOH, piperidine"), text_id(&app, "reflux"));
    let check = |app: &App| {
        assert_on(app, &[ring, etoh], Above, GAP);
        assert_on(app, &[reflux], Below, GAP);
        assert_apart(app, &[etoh, reflux, ring]);
    };
    check(&app);
    clean_up(&mut app);
    check(&app);
    over(&mut app);
    let open = app.state().docs[0].editor.text_edit.as_ref();
    assert_eq!(open.expect("the box").text, "EtOH, piperidine");
    Script::new()
        .key(Key::End)
        .wait(1)
        .type_text(" 5 mol%")
        .key(Key::Enter)
        .wait(5)
        .run(&mut app);
    let etoh = text_id(&app, "EtOH, piperidine 5 mol%");
    assert_on(&app, &[ring, etoh], Above, GAP);
    assert_apart(&app, &[etoh, reflux, ring]);
}

/// The gap typed into the menu's field.
fn set_gap(app: &mut App, points: &str) {
    Script::new()
        .click(At::role(Role::Button, "Reaction"))
        .wait(3)
        .click("Gap from the arrow")
        .wait(5)
        .click(At::role(Role::Slider, "Gap from the arrow"))
        .wait(3)
        .type_text(points)
        .key(Key::Enter)
        .wait(5)
        .key(Key::Escape)
        .wait(5)
        .run(app);
}

/// An arrow with "EtOH" typed over it, by itself on the page.
fn arrow_with_etoh(app: &mut App) {
    let at = page(app);
    let arrow = |x: f32| At::from(at(x, 0.0)).within([40.0, 40.0]);
    Script::new()
        .click("Reaction arrow")
        .drag_to(arrow(-3.0), arrow(3.0), 6)
        .wait(5)
        .run(app);
    select(app);
    let at = page(app);
    Script::new()
        .move_to(At::from(at(-2.0, 0.0)).within([12.0, 8.0]))
        .wait(2)
        .key(Key::Backtick)
        .wait(3)
        .type_text("EtOH")
        .key(Key::Enter)
        .wait(5)
        .run(app);
}

/// The gap set in one drawing is not another's: gone back to, that is as it was, the menu shows its own
/// gap, and what is placed there next has it.
#[test]
fn each_drawing_keeps_its_own_gap() {
    let mut app = start();
    arrow_with_etoh(&mut app);
    set_gap(&mut app, "8");
    assert_on(&app, &[text_id(&app, "EtOH")], Above, 8.0);
    let was = molecule(&app).clone();

    key(&mut app, scripts::CTRL, Key::N);
    assert_eq!((app.state().docs.len(), app.state().active), (2, 1));
    assert_eq!(app.state().menu_state().arrow_gap, 8.0, "the one last set");
    set_gap(&mut app, "3");
    assert_eq!(app.state().menu_state().arrow_gap, 3.0);

    app.state_mut().active = 0;
    app.run_steps(5);
    assert_eq!(*molecule(&app), was);
    assert_eq!(app.state().menu_state().arrow_gap, 8.0);
    let at = page(&mut app);
    text(at(0.0, 4.0), "reflux").run(&mut app);
    select(&mut app);
    let reflux = text_id(&app, "reflux");
    let r = room(&app, reflux);
    drag(
        &mut app,
        [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0],
        [0.3, 1.2],
    );
    assert_on(&app, &[reflux], Below, 8.0);
    set_gap(&mut app, "6");
    assert_on(&app, &[text_id(&app, "EtOH")], Above, 6.0);
    assert_on(&app, &[reflux], Below, 6.0);
}

/// The reaction in a frame with its conditions typed, copied by the frame and pasted: the copy has them on
/// its own arrow. Taken off the arrow by the menu they are places in the row, under nothing.
#[cfg(not(windows))]
#[test]
fn a_frame_is_copied_with_its_conditions() {
    let mut app = reaction(true);
    let a = the_arrow(molecule(&app)).clone();
    let at = page(&mut app);
    Script::new()
        .move_to(At::from(at(a.tail[0] + 0.3, a.tail[1])).within([12.0, 8.0]))
        .wait(2)
        .key(Key::Backtick)
        .wait(3)
        .type_text("EtOH")
        .key(Key::Tab)
        .wait(3)
        .type_text("reflux")
        .key(Key::Enter)
        .wait(5)
        .run(&mut app);
    let (etoh, reflux) = (text_id(&app, "EtOH"), text_id(&app, "reflux"));
    let alone = molecule(&app).clone();
    let frame = alone.layouts[0].id;
    assert!(app.state_mut().docs[0].editor.select_layout(frame));
    let paste = paste_copied(&app);
    paste.wait(5).run(&mut app);
    {
        let mol = molecule(&app);
        assert_eq!(mol.layouts.len(), 2);
        let arrows = mol.objects.iter().filter_map(|o| o.as_arrow());
        let on: Vec<Vec<&OnArrow>> = arrows.map(|a| mol.on_arrow(a.id).collect()).collect();
        assert_eq!(on.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
        assert_ne!(on[0][0].what.objects, on[1][0].what.objects);
        assert_eq!(mol.atoms.len(), 2 * alone.atoms.len());
        assert_eq!(mol.objects.len(), 2 * alone.objects.len());
    }
    key(&mut app, scripts::CTRL, Key::Z);
    assert_same_places(&places(&app), &{
        let objects = alone.objects.iter().flat_map(|o| o.key_points());
        alone
            .atoms
            .iter()
            .map(|a| a.pos)
            .chain(objects)
            .collect::<Vec<_>>()
    });

    select(&mut app);
    let r = room(&app, etoh);
    let at = page(&mut app);
    let on = At::from(at((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0)).within([12.0, 8.0]);
    Script::new()
        .click(on)
        .wait(3)
        .then(menu("Reaction", "Take off the arrow"))
        .wait(4)
        .run(&mut app);
    assert_on(&app, &[], Above, GAP);
    assert_on(&app, &[reflux], Below, GAP);
    assert_eq!(molecule(&app).layouts[0].cells.len(), 6);
    assert_apart(&app, &[etoh, reflux]);
    let arrow = the_arrow(molecule(&app)).clone();
    let r = room(&app, etoh);
    assert!(r[2] < arrow.tail[0].min(arrow.head[0]), "beside its tail");
}

/// Without a frame, two texts on one side: they stay on the arrow that is moved, turned slantwise and
/// upright, and copied they are on the copy.
#[test]
fn a_stack_on_an_arrow_that_is_turned() {
    let mut app = start();
    Script::new().click("Collapse panel").wait(20).run(&mut app);
    zoom_out(&mut app, 6);
    let at = page(&mut app);
    let arrow = |x: f32, y: f32| At::from(at(x, y)).within([40.0, 40.0]);
    Script::new()
        .click("Reaction arrow")
        .drag_to(arrow(-3.0, 0.0), arrow(3.0, 0.0), 6)
        .wait(5)
        .then(text(at(-3.0, -6.0), "EtOH"))
        .then(text(at(3.0, -6.0), "reflux"))
        .run(&mut app);
    select(&mut app);
    let ids = [text_id(&app, "EtOH"), text_id(&app, "reflux")];
    for (id, y) in ids.into_iter().zip([-0.9, -2.2]) {
        let r = room(&app, id);
        drag(
            &mut app,
            [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0],
            [0.5, y],
        );
    }
    assert_on(&app, &ids, Above, GAP);

    // Away by the round knob over it, and back by it: over the arrow as by any other drag.
    let knob = |app: &App| {
        let r = room(app, ids[1]);
        let zoom = app.state().docs[0].editor.zoom * SCALE_FACTOR;
        [(r[0] + r[2]) / 2.0, r[1] - 26.0 / zoom]
    };
    let r = room(&app, ids[1]);
    let at = page(&mut app);
    let text = At::from(at((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0)).within([12.0, 8.0]);
    Script::new().click(text).wait(3).run(&mut app);
    let from = knob(&app);
    drag(&mut app, from, [from[0], from[1] - 5.0]);
    assert_on(&app, &ids[..1], Above, GAP);
    let up = knob(&app);
    drag(&mut app, up, from);
    assert_on(&app, &ids, Above, GAP);
    select(&mut app);

    drag(&mut app, [-2.0, 0.0], [-1.5, 2.0]);
    assert_on(&app, &ids, Above, GAP);
    assert!((the_arrow(molecule(&app)).tail[1] - 2.0).abs() < 0.3);
    for to in [[3.0, -1.5], [2.5, 6.0], [-2.5, 7.5]] {
        let [x, y] = the_arrow(molecule(&app)).tail;
        let head = the_arrow(molecule(&app)).head;
        let at = page(&mut app);
        let shaft = [x + (head[0] - x) * 0.2, y + (head[1] - y) * 0.2];
        Script::new()
            .click(At::from(at(shaft[0], shaft[1])).within([12.0, 8.0]))
            .wait(3)
            .run(&mut app);
        drag(&mut app, head, to);
        assert_ne!(the_arrow(molecule(&app)).head, head);
        assert_on(&app, &ids, Above, GAP);
        select(&mut app);
    }
    // The arrow selected alone: all that is on it is taken off, and nothing moves.
    let mol = molecule(&app);
    let (tail, head) = (the_arrow(mol).tail, the_arrow(mol).head);
    let was = places(&app);
    let at = page(&mut app);
    let near = [0, 1].map(|k| tail[k] + (head[k] - tail[k]) * 0.2);
    Script::new()
        .click(At::from(at(near[0], near[1])).within([12.0, 8.0]))
        .wait(3)
        .then(menu("Reaction", "Take off the arrow"))
        .wait(4)
        .run(&mut app);
    assert_eq!(app.state().status, "Taken off the arrow");
    assert_on(&app, &[], Above, GAP);
    assert_same_places(&places(&app), &was);
    let objects = |app: &App| molecule(app).objects.iter().map(PageObject::id).count();
    assert_eq!(objects(&app), 3);
}

/// The menu's commands, with what comes of them recorded.
#[test]
fn from_the_menu() {
    let mut suite = drawing_only("over_arrow").observe(|app, seen| {
        see(app, seen);
        let mol = &app.docs[0].editor.molecule;
        let on = mol.objects.iter().flat_map(|o| mol.on_arrow(o.id()));
        let on: Vec<_> = on
            .map(|on| format!("{:?} {} pt", on.side, on.gap))
            .collect();
        seen.set("on the arrow", on.join(", "));
        let ran = coverage::take_ran();
        if !ran.is_empty() {
            seen.set("ran", ran.join(" "));
        }
    });
    let mut app = start();
    Script::new().click("Collapse panel").wait(20).run(&mut app);
    let at = page(&mut app);
    let arrow = |x: f32| At::from(at(x, 0.0)).within([40.0, 40.0]);
    Script::new()
        .click("Reaction arrow")
        .drag_to(arrow(-2.0), arrow(2.0), 6)
        .wait(5)
        .then(benzene(&at, 0.0, -4.0))
        .run(&mut app);
    select(&mut app);
    let on = atom(at(BOND, -4.0));
    let twice = Script::new().wait(40).click(on.clone()).click(on);
    twice.wait(3).run(&mut app);
    for (name, item) in [
        ("above, from the menu", "Place above the arrow"),
        ("below, from the menu", "Place below the arrow"),
        ("taken off, from the menu", "Take off the arrow"),
    ] {
        app = suite.play(name, app, menu("Reaction", item).wait(20));
    }

    // And by a drag, all of the ring selected.
    let on = |app: &App| molecule(app).on_arrow(the_arrow(molecule(app)).id).count();
    let far = {
        let [x, y] = molecule(&app).atoms[2].pos;
        let at = page(&mut app);
        Script::new().drag_to(atom(at(x, y)), atom(at(x + 0.5, -4.0)), 8)
    };
    far.wait(5).run(&mut app);
    assert_eq!(on(&app), 0);
    let dragged = |app: &mut App, y: f32| {
        let [x, from] = molecule(app).atoms[2].pos;
        let at = page(app);
        Script::new()
            .drag_to(atom(at(x, from)), atom(at(x, y)), 8)
            .wait(20)
    };
    let script = dragged(&mut app, -1.8);
    app = suite.play("dropped over the arrow", app, script);
    assert_eq!(on(&app), 1);
    let was = places(&app);
    let nudge = Script::new()
        .move_to(AWAY)
        .then(chord(Modifiers::SHIFT, Key::ArrowUp))
        .wait(20);
    app = suite.play("Shift+arrow, on the arrow", app, nudge);
    assert_same_places(&places(&app), &was);
    assert_eq!(on(&app), 1);
    let script = dragged(&mut app, -4.2);
    app = suite.play("dragged away from it", app, script);
    assert_eq!(on(&app), 0);
    suite.check();
}

/// Types `what` in the box that the backtick opens over the arrow, in place of what is there.
fn conditions(app: &mut App, what: &str) {
    let a = the_arrow(molecule(app)).clone();
    let at = page(app);
    Script::new()
        .move_to(At::from(at(a.tail[0] + 0.3, a.tail[1])).within([12.0, 8.0]))
        .wait(2)
        .key(Key::Backtick)
        .wait(3)
        .then(chord(scripts::CTRL, Key::A))
        .type_text(what)
        .key(Key::Enter)
        .wait(5)
        .run(app);
}

/// The values of a row of the reactants, a string for each column.
fn values(app: &App, row: &str) -> Vec<String> {
    let rows = table_rows(app.state());
    let row = rows
        .iter()
        .find(|(what, _)| *what == format!("Reactants {row}"));
    let values = &row.expect("a table with the row").1;
    values.split('|').map(|v| v.trim().to_owned()).collect()
}

/// Shows all of the drawing, table included, and waits until the view has come to rest.
fn fit(app: &mut App) {
    key(app, scripts::CTRL, Key::Num0);
    app.run_steps(60);
}

/// Conditions typed at the arrow are in the reaction table: a column for each substance, none for
/// "reflux". What is typed in the table stays with its substance when the text is changed, and Tab goes
/// through the new cells as through the others.
#[test]
fn what_is_written_over_the_arrow_is_in_the_table() {
    let mut app = reaction(false);
    conditions(&mut app, "K2CO3, EtOH, reflux");
    Script::new()
        .click("Insert reaction table")
        .wait(5)
        .run(&mut app);
    assert_eq!(
        app.state().status,
        "Inserted a reaction table, with K2CO3; EtOH from the text at the arrow"
    );
    select(&mut app);
    fit(&mut app);
    let drawn = ["C4H4N2O3", "C7H6O"];
    let with = |more: &[&'static str]| [&drawn[..], more].concat();
    assert_eq!(values(&app, "Formula"), with(&["CK2O3", "C2H6O"]));
    assert_eq!(values(&app, "MW")[2..], ["138.20", "46.07"]);
    assert_eq!(values(&app, "Limiting?"), ["Yes", "No", "No", "No"]);
    assert_eq!(values(&app, "Equivalents"), ["1.00", "", "", ""]);

    // 1 g of the first reactant, and by Tab from the second one's equivalents on.
    let open = |app: &App, column: usize, row: &str| {
        let cell = reactant_cell(app, column, row);
        // Not a third click after the two before.
        let still = Script::new().wait(40);
        still.click(cell.clone()).click(cell).wait(2)
    };
    let script = open(&app, 0, "Sample Mass").type_text("1 g");
    script.key(Key::Enter).wait(5).run(&mut app);
    let tab = || Script::new().key(Key::Tab).wait(2);
    let script = open(&app, 1, "Equivalents").type_text("1.1").then(tab());
    let script = script.type_text("2").then(tab()).then(tab());
    script.run(&mut app);
    let editor = &app.state().docs[0].editor;
    let cell = editor.table_edit.as_ref().expect("a box is open").cell;
    assert_eq!((cell.column, REACTANT_ROWS[cell.row]), (0, "Sample Mass"));
    Script::new().key(Key::Escape).wait(5).run(&mut app);
    assert_eq!(values(&app, "Equivalents"), ["1.00", "1.10", "2.00", ""]);
    let moles = values(&app, "Reactant Moles");
    assert_eq!(
        moles,
        ["7.81mmol", "8.59mmol", "15.61mmol", ""],
        "a solvent is not one equivalent"
    );

    // The text changed: the 2 equivalents are the carbonate's still.
    select(&mut app);
    let steps = app.state().docs[0].editor.undo_stack.len();
    conditions(
        &mut app,
        "10 mol% Pd(OAc)2, dioxane/H2O (4:1), K2CO3, 80 °C, 12 h",
    );
    let changed = with(&["C4H6O4Pd", "C4H8O2", "H2O", "CK2O3"]);
    assert_eq!(values(&app, "Formula"), changed);
    let equivalents = ["1.00", "1.10", "0.10", "", "", "2.00"];
    assert_eq!(values(&app, "Equivalents"), equivalents);
    assert_eq!(app.state().docs[0].editor.undo_stack.len(), steps + 1);
    key(&mut app, scripts::CTRL, Key::Z);
    assert_eq!(values(&app, "Formula"), with(&["CK2O3", "C2H6O"]));
    assert_eq!(values(&app, "Equivalents"), ["1.00", "1.10", "2.00", ""]);
    key(&mut app, scripts::CTRL, Key::Y);
    assert_eq!(values(&app, "Formula"), changed);

    // Saved and opened again, in the app's file and in ChemDraw's.
    for (extension, format) in [
        ("odchem", crate::io::Format::Package),
        ("cdx", crate::io::Format::Cdx),
        ("cdxml", crate::io::Format::Cdxml),
    ] {
        let name = format!("odc-reagents-{}.{extension}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let was = molecule(&app).objects.clone();
        let doc = &mut app.state_mut().docs[0];
        doc.save_as(&path, format).expect("saved");
        let read = crate::io::load(&path).expect("read").molecule;
        std::fs::remove_file(&path).unwrap();
        let table = |objects: &[PageObject]| {
            let mut tables = objects.iter().filter_map(|o| o.as_table());
            tables.next().expect("a table").written.clone()
        };
        assert_eq!(table(&read.objects), table(&was), "{extension}");
        let mut again = start();
        again.state_mut().docs[0].editor.molecule = read;
        again.run_steps(3);
        assert_eq!(table_rows(again.state()), table_rows(app.state()));
    }

    // Dragged off the arrow it is no part of the reaction, and undone it is as it was.
    let arrow = the_arrow(molecule(&app)).id;
    let on = molecule(&app).on_arrow(arrow).next().expect("the text");
    let id = on.what.objects[0];
    let r = room(&app, id);
    let from = [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0];
    drag(&mut app, from, [from[0], from[1] - 5.0]);
    assert_eq!(values(&app, "Formula"), drawn);
    key(&mut app, scripts::CTRL, Key::Z);
    assert_eq!(values(&app, "Equivalents"), equivalents);
}

/// A text written elsewhere counts once it is put on the arrow, by a drag as from the menu, and
/// a table that is there already shows it.
#[test]
fn a_text_put_on_the_arrow_comes_into_the_table() {
    let mut app = reaction(false);
    let at = page(&mut app);
    text(at(-6.0, -7.0), "NaH (2 eq); DMF").run(&mut app);
    text(at(-6.0, 5.0), "FooCat, rt").run(&mut app);
    Script::new()
        .click("Insert reaction table")
        .wait(5)
        .run(&mut app);
    select(&mut app);
    assert_eq!(values(&app, "Formula"), ["C4H4N2O3", "C7H6O"]);
    let middle = |app: &App, what: &str| {
        let r = room(app, text_id(app, what));
        [(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0]
    };
    let from = middle(&app, "NaH (2 eq); DMF");
    let to = [(ARROW[0][0] + ARROW[1][0]) / 2.0, -1.2];
    drag(&mut app, from, to);
    assert_eq!(values(&app, "Formula")[2..], ["HNa", "C3H7NO"]);
    let [x, y] = middle(&app, "FooCat, rt");
    let at = page(&mut app);
    Script::new()
        .wait(40)
        .click(At::from(at(x, y)).within([12.0, 12.0]))
        .wait(3)
        .then(menu("Reaction", "Place below the arrow"))
        .wait(4)
        .run(&mut app);
    // A name that is not known has no mass.
    assert_eq!(values(&app, "Formula")[2..], ["HNa", "C3H7NO", "FooCat"]);
    assert_eq!(values(&app, "MW")[2..], ["24.00", "73.09", ""]);
    assert_eq!(values(&app, "Equivalents")[2..], ["2.00", "", ""]);
}
