//! What each way of doing a thing costs, feature by feature, to see which want a better way.
//! Nothing is compared with a record. The tables, as tab-separated lines that begin with `COST`:
//! `cargo test --lib eguitest_trial::cost -- --ignored --nocapture`.
//!
//! Every way begins with the same drawing and the pointer at the same place, and must leave the
//! drawing the feature is for ([`Way::ok`]). Two things are counted here that
//! [`Effort`](eguitest::Effort) leaves out: the aim of a pointer that only goes over an atom for
//! a key to work on ([`Way::over`]), and which part of the time goes to the window's own buttons.
//!
//! The ways named "idea" are not in the app: their input is played where it does nothing, so that
//! only its cost is told. Buttons they would have are stood in for by places of a given size.

use super::*;
use chembuider_rs::{BondOrder, BondStereo, Molecule};
use egui::PointerButton;
use eguitest::Effort;

const ATOM: [f32; 2] = [30.0, 30.0];
const BOND_SIZE: [f32; 2] = [45.0, 16.0];
/// Where a bond is dragged to, for a new atom.
const NEXT: [f32; 2] = [20.0, 20.0];

/// Where the next atom on the one at `on` goes, away from what is bonded to it.
fn beside(atoms: &[Pos2], on: Pos2) -> Pos2 {
    let far = |a: &Pos2| on.distance(*a);
    let length = atoms.iter().map(far).filter(|d| *d > 1.0);
    let length = length.fold(f32::INFINITY, f32::min);
    let bonded = atoms
        .iter()
        .filter(|a| (1.0..length * 1.2).contains(&far(a)));
    on - bonded
        .fold(egui::Vec2::ZERO, |sum, a| sum + (*a - on))
        .normalized()
        * length
}

/// Where the next atom goes after `from` and `on`, turned by this many degrees from straight on.
fn bent(from: Pos2, on: Pos2, degrees: f32) -> Pos2 {
    on + egui::emath::Rot2::from_angle(degrees.to_radians()) * (on - from)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// The window's own buttons and menus.
    Ui,
    Canvas,
    Key,
}

struct Step {
    kind: Kind,
    script: Script,
    /// Of a pointer that only rests there, in bits.
    over: f64,
}

/// The drawing as a way finds it: where things are on the screen.
struct Place {
    atoms: Vec<Pos2>,
    bonds: Vec<Pos2>,
    /// Where the pointer begins.
    start: Pos2,
    /// The two buttons called "3D".
    three_d: [Pos2; 2],
}

struct Way {
    steps: Vec<Step>,
    /// How many of them are the thing itself; the rest go back to the bond tool and carbon.
    done: Option<usize>,
    pointer: Pos2,
}

impl Way {
    fn new(p: &Place) -> Self {
        Self {
            steps: vec![],
            done: None,
            pointer: p.start,
        }
    }
    fn step(mut self, kind: Kind, script: Script, over: f64) -> Self {
        self.steps.push(Step {
            kind,
            script: script.wait(12),
            over,
        });
        self
    }
    fn ui(self, at: impl Into<At>) -> Self {
        self.step(Kind::Ui, Script::new().click(at), 0.0)
    }
    /// A menu and one of its items.
    fn menu(self, menu: &str, item: &str) -> Self {
        self.ui(At::role(Role::Button, menu))
            .ui(At::role(Role::Button, item))
    }
    fn click(mut self, at: Pos2, size: [f32; 2]) -> Self {
        self.pointer = at;
        self.step(
            Kind::Canvas,
            Script::new().click(At::from(at).within(size)),
            0.0,
        )
    }
    fn double(mut self, at: Pos2) -> Self {
        self.pointer = at;
        let at = At::from(at).within(ATOM);
        // Not so soon after the click before that egui takes it for a triple click.
        self.step(
            Kind::Canvas,
            Script::new().wait(40).click(at.clone()).click(at),
            0.0,
        )
    }
    fn right(mut self, at: Pos2, size: [f32; 2]) -> Self {
        self.pointer = at;
        let script = Script::new().move_to(At::from(at).within(size));
        let bits = self.aim(at, size[0].min(size[1]));
        self.pointer = at;
        // The press after a pause aims at nothing any more.
        self.step(
            Kind::Canvas,
            script.wait(2).click_button(PointerButton::Secondary),
            bits,
        )
    }
    fn drag(mut self, from: Pos2, to: Pos2, size: [f32; 2]) -> Self {
        self.pointer = to;
        let (from, to) = (At::from(from).within(ATOM), At::from(to).within(size));
        self.step(Kind::Canvas, Script::new().drag_to(from, to, 8), 0.0)
    }
    fn held(self, m: Modifiers, what: impl FnOnce(Self) -> Self) -> Self {
        let n = self.steps.len();
        let mut way = what(self);
        for step in &mut way.steps[n..] {
            let script = std::mem::replace(&mut step.script, Script::new());
            step.script = Script::new().hold(m).then(script).hold(Modifiers::NONE);
        }
        way
    }
    fn aim(&self, at: Pos2, width: f32) -> f64 {
        (f64::from(self.pointer.distance(at) / width) + 1.0).log2()
    }
    /// The pointer over this, for the keys that come next.
    fn over(mut self, at: Pos2, size: [f32; 2]) -> Self {
        let bits = self.aim(at, size[0].min(size[1]));
        self.pointer = at;
        self.step(Kind::Canvas, Script::new().move_to(at), bits)
    }
    fn keys(self, typed: &str) -> Self {
        self.step(Kind::Key, keys(typed), 0.0)
    }
    fn key(self, m: Modifiers, key: Key) -> Self {
        self.step(Kind::Key, chord(m, key), 0.0)
    }
    fn then(self, script: Script) -> Self {
        self.step(Kind::Key, script, 0.0)
    }
    /// The thing is done; what follows is the way back.
    fn back(mut self) -> Self {
        self.done = Some(self.steps.len());
        self
    }
    fn then_bond(self) -> Self {
        self.back().ui("Single bond")
    }
}

/// The time of a way, and where it goes.
#[derive(Default)]
struct Cost {
    ui: f64,
    canvas: f64,
    keys: f64,
    back: f64,
    presses: usize,
    clicks: usize,
    /// Clicks on the window's own buttons.
    trips: usize,
    switches: usize,
    smallest: f32,
    bits: f64,
    /// Whether the hand was last at the keyboard.
    hand: Option<bool>,
}

impl Cost {
    fn all(&self) -> f64 {
        self.ui + self.canvas + self.keys
    }
}

fn seconds(e: &Effort, over: f64) -> f64 {
    assert_eq!((e.unknown_aims(), e.switches), (0, 0), "{e:?}");
    e.seconds(&Pace::default()) + over / Pace::default().throughput
}

/// Play `way` and add it to `cost`. Whether the thing is `ok` is asked before the way back.
fn play(app: &mut App, way: Way, mut cost: Cost, ok: impl FnOnce(&App) -> bool) -> (Cost, bool) {
    let mut ok = Some(ok);
    let mut right = None;
    let done = way.done.unwrap_or(way.steps.len());
    for (n, step) in way.steps.into_iter().enumerate() {
        if n == done {
            right = ok.take().map(|ok| ok(app));
        }
        let e = step.script.run(app);
        let mut time = seconds(&e, step.over);
        // A pointer that only moves is no change of hands, as Effort has it.
        let keyboard = step.kind == Kind::Key;
        if keyboard || e.clicks + e.drags > 0 {
            if cost.hand.is_some_and(|was| was != keyboard) {
                time += Pace::default().switch;
                cost.switches += usize::from(n < done);
            }
            cost.hand = Some(keyboard);
        }
        if n >= done {
            cost.back += time;
            continue;
        }
        match step.kind {
            Kind::Ui => {
                cost.ui += time;
                cost.trips += e.clicks;
            }
            Kind::Canvas => cost.canvas += time,
            Kind::Key => cost.keys += time,
        }
        cost.bits += e.bits() + step.over;
        cost.presses += e.keys;
        cost.clicks += e.clicks + e.drags;
        cost.smallest = cost.smallest.min(e.smallest().unwrap_or(f32::INFINITY));
    }
    let right = right.unwrap_or_else(|| ok.take().unwrap()(app));
    (cost, right)
}

/// The drawing made by the keys `typed`, and all that is on it.
fn desk(typed: &str) -> (App, Place) {
    let mut app = start();
    // Folded up: it gets wider when something is selected, and moves the drawing (B5).
    Script::new().click("Collapse panel").wait(20).run(&mut app);
    keys(typed).wait(20).run(&mut app);
    Script::new().click("Fit to window").wait(30).run(&mut app);
    let place = place(&mut app);
    (app, place)
}

fn place(app: &mut App) -> Place {
    let three_d = three_d_buttons(app);
    let at = page(app);
    let m = mol(app.state());
    let atoms: Vec<Pos2> = m.atoms.iter().map(|a| at(a.pos[0], a.pos[1])).collect();
    let of = |id| atoms[m.atoms.iter().position(|a| a.id == id).unwrap()];
    let bonds = m
        .bonds
        .iter()
        .map(|b| of(b.begin) + (of(b.end) - of(b.begin)) / 2.0)
        .collect();
    // On empty canvas, about a bond and a half from what is worked on.
    let start = atoms.get(3).map_or(FREE, |a| *a + vec2(90.0, 90.0));
    Script::new().move_to(start).wait(3).run(app);
    Place {
        atoms,
        bonds,
        start,
        three_d,
    }
}

fn mol(app: &OpenDrawApp) -> &Molecule {
    &app.docs[app.active].editor.molecule
}

/// The structures drawn, each as a SMILES.
fn smiles(app: &OpenDrawApp) -> String {
    let m = mol(app);
    let mut all: Vec<String> = chembuider_rs::molecule::reaction_table::structures(m)
        .iter()
        .map(|a| {
            crate::smiles::compute(&m.substructure(a), &Config::default())
                .unwrap_or_else(|e| format!("{e:?}"))
        })
        .collect();
    all.sort();
    all.join("  ")
}

fn elements(app: &OpenDrawApp) -> String {
    let mut all: Vec<_> = mol(app).atoms.iter().map(|a| a.element.as_str()).collect();
    all.sort_unstable();
    all.join(" ")
}

fn texts(app: &OpenDrawApp) -> usize {
    mol(app)
        .objects
        .iter()
        .filter(|o| o.as_text().is_some())
        .count()
}

/// The texts on the page, and where they are.
fn condition_texts(app: &OpenDrawApp) -> Vec<(String, [f32; 2])> {
    let texts = mol(app).objects.iter().filter_map(|o| o.as_text());
    texts.map(|t| (t.text.clone(), t.pos)).collect()
}

/// What is over an arrow and what under it, typed with the pointer over the arrow.
fn conditions(above: &str, below: &str) -> Script {
    Script::new()
        .key(Key::Backtick)
        .wait(2)
        .type_text(above)
        .key(Key::Tab)
        .wait(2)
        .type_text(below)
        .key(Key::Tab)
        .wait(2)
}

fn arrows(app: &OpenDrawApp) -> usize {
    mol(app)
        .objects
        .iter()
        .filter(|o| o.as_arrow().is_some())
        .count()
}

/// Play a way of doing `feature` and tell what it costs.
fn cost(
    feature: &str,
    way: &str,
    typed: &str,
    does: impl FnOnce(&Place, Way) -> Way,
    ok: impl FnOnce(&OpenDrawApp) -> bool,
) {
    let (mut app, place) = desk(typed);
    tell(feature, way, &mut app, |p, w| does(p, w), place, ok);
}

fn tell(
    feature: &str,
    way: &str,
    app: &mut App,
    does: impl FnOnce(&Place, Way) -> Way,
    place: Place,
    ok: impl FnOnce(&OpenDrawApp) -> bool,
) {
    let script = does(&place, Way::new(&place));
    let idea = way.starts_with("idea");
    let mut seen = String::new();
    let start = Cost {
        smallest: f32::INFINITY,
        ..Cost::default()
    };
    let (c, right) = play(app, script, start, |app| {
        let e = &app.state().active_doc().unwrap().editor;
        seen = format!(
            "{} | {} | sel {} | {:?} | {}",
            smiles(app.state()),
            elements(app.state()),
            e.selected_atoms.len(),
            e.tool,
            app.state().status
        );
        ok(app.state())
    });
    let right = idea || right;
    println!(
        "COST\t{feature}\t{way}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{}\t{}\t{}\t{}\t{:.0}\t{:.2}\t{}",
        c.all(),
        c.ui,
        c.canvas,
        c.keys,
        c.back,
        c.trips,
        c.clicks,
        c.presses,
        c.switches,
        c.smallest,
        c.bits,
        if idea {
            "-"
        } else if right {
            "ok"
        } else {
            "WRONG"
        },
    );
    println!(
        "SEEN\t{}\t{feature} / {way}: {seen}",
        if idea {
            "-"
        } else if right {
            "ok"
        } else {
            "WRONG"
        }
    );
}

const CTRL: Modifiers = scripts::CTRL;
/// Toluene: the ring is atoms 0 to 5, the methyl 6.
const TOLUENE: &str = "ca1";
const METHOXYTOLUENE: &str = "C1=CC=C(C)C=C1OC";

#[test]
#[ignore]
fn cost_of_atoms() {
    let nitrogen = |a: &OpenDrawApp| elements(a) == "C C C C C C N";
    cost(
        "ring C to N",
        "mouse: Select, atom, N",
        TOLUENE,
        |p, w| {
            w.ui("Select")
                .click(p.atoms[3], ATOM)
                .ui(At::role(Role::Button, "N"))
                .back()
                .ui(At::role(Role::Button, "C"))
                .ui("Single bond")
        },
        nitrogen,
    );
    cost(
        "ring C to N",
        "mouse: N, atom",
        TOLUENE,
        |p, w| {
            w.ui(At::role(Role::Button, "N"))
                .click(p.atoms[3], ATOM)
                .back()
                .ui(At::role(Role::Button, "C"))
        },
        nitrogen,
    );
    cost(
        "ring C to N",
        "key N",
        TOLUENE,
        |p, w| w.over(p.atoms[3], ATOM).keys("N"),
        nitrogen,
    );
    cost(
        "ring C to N",
        "label box",
        TOLUENE,
        |p, w| {
            w.over(p.atoms[3], ATOM).then(
                Script::new()
                    .key(Key::Backtick)
                    .wait(2)
                    .type_text("N")
                    .key(Key::Enter),
            )
        },
        nitrogen,
    );
    cost(
        "ring C to N",
        "idea: right-click, N",
        TOLUENE,
        |p, w| {
            w.right(p.atoms[3], ATOM)
                .ui(At::from(p.atoms[3] + vec2(60.0, 20.0)).within([28.0, 28.0]))
        },
        |_| true,
    );

    let ketone = |a: &OpenDrawApp| {
        elements(a) == "C C C C C C C O" && mol(a).bonds.last().unwrap().order == BondOrder::Double
    };
    cost(
        "=O on an atom",
        "mouse",
        "ca11",
        |p, w| {
            w.ui(At::role(Role::Button, "O"))
                .ui("Double bond")
                .drag(p.atoms[6], beside(&p.atoms, p.atoms[6]), NEXT)
                .back()
                .ui(At::role(Role::Button, "C"))
                .ui("Single bond")
        },
        |a| elements(a) == "C C C C C C C C O",
    );
    cost(
        "=O on an atom",
        "key 2",
        TOLUENE,
        |p, w| w.over(p.atoms[6], ATOM).keys("2"),
        ketone,
    );

    let methoxy = |a: &OpenDrawApp| smiles(a) == METHOXYTOLUENE;
    cost(
        "OMe on a ring",
        "mouse",
        TOLUENE,
        |p, w| {
            let o = beside(&p.atoms, p.atoms[3]);
            w.ui(At::role(Role::Button, "O"))
                .drag(p.atoms[3], o, NEXT)
                .ui(At::role(Role::Button, "C"))
                .drag(o, bent(p.atoms[3], o, 60.0), NEXT)
        },
        methoxy,
    );
    let next = |p: &Place| p.atoms[3] + (p.atoms[3] - p.atoms[0]) / 2.0;
    cost(
        "OMe on a ring",
        "keys 1 q, the pointer still",
        TOLUENE,
        |p, w| w.over(p.atoms[3], ATOM).keys("1q"),
        methoxy,
    );
    cost(
        "OMe on a ring",
        "key 1, over the new one, key q",
        TOLUENE,
        |p, w| {
            w.over(p.atoms[3], ATOM)
                .keys("1")
                .over(next(p), ATOM)
                .keys("q")
        },
        methoxy,
    );

    let nitro = |a: &OpenDrawApp| mol(a).atoms.last().unwrap().element == "NO_2";
    cost(
        "NO2 on a ring",
        "key 1, over the new one, ` NO2",
        TOLUENE,
        |p, w| {
            w.over(p.atoms[3], ATOM).keys("1").over(next(p), ATOM).then(
                Script::new()
                    .key(Key::Backtick)
                    .wait(2)
                    .type_text("NO2")
                    .key(Key::Enter),
            )
        },
        nitro,
    );
    cost(
        "NO2 on a ring",
        "key 1, ` NO2, the pointer still",
        TOLUENE,
        |p, w| {
            w.over(p.atoms[3], ATOM).keys("1").then(
                Script::new()
                    .key(Key::Backtick)
                    .wait(2)
                    .type_text("NO2")
                    .key(Key::Enter),
            )
        },
        nitro,
    );
    cost(
        "NO2 on a ring",
        "mouse, N O O",
        TOLUENE,
        |p, w| {
            let n = beside(&p.atoms, p.atoms[3]);
            w.ui(At::role(Role::Button, "N"))
                .drag(p.atoms[3], n, NEXT)
                .ui(At::role(Role::Button, "O"))
                .drag(n, bent(p.atoms[3], n, 60.0), NEXT)
                .ui("Double bond")
                .drag(n, bent(p.atoms[3], n, -60.0), NEXT)
                .back()
                .ui(At::role(Role::Button, "C"))
                .ui("Single bond")
        },
        |a| elements(a) == "C C C C C C C N O O",
    );

    let charged = |a: &OpenDrawApp| mol(a).atoms.iter().any(|x| x.charge != 0);
    cost(
        "charge +1",
        "key +",
        "ca1n",
        |p, w| w.over(p.atoms[6], ATOM).then(Script::new().key(Key::Plus)),
        charged,
    );
    cost(
        "charge +1",
        "mouse: Symbols, Circled plus",
        "ca1n",
        |p, w| {
            w.ui("Symbols")
                .ui(At::role(Role::Button, "Circled plus"))
                .click(p.atoms[6], ATOM)
                .then_bond()
        },
        charged,
    );
    cost(
        "charge +1",
        "mouse: Symbols, Plus",
        "ca1n",
        |p, w| {
            w.ui("Symbols")
                .ui(At::role(Role::Button, "Plus +"))
                .click(p.atoms[6], ATOM)
                .then_bond()
        },
        charged,
    );

    let palladium = |a: &OpenDrawApp| elements(a).contains("Pd");
    cost(
        "rare element",
        "label box",
        TOLUENE,
        |p, w| {
            w.over(p.atoms[6], ATOM).then(
                Script::new()
                    .key(Key::Backtick)
                    .wait(2)
                    .type_text("Pd")
                    .key(Key::Enter),
            )
        },
        palladium,
    );
    cost(
        "rare element",
        "mouse: Select, atom, table",
        TOLUENE,
        |p, w| {
            w.ui("Select")
                .click(p.atoms[6], ATOM)
                .ui("Periodic table…")
                .ui(At::role(Role::Button, "Pd"))
                .back()
                .ui(At::role(Role::Button, "C"))
                .ui("Single bond")
        },
        palladium,
    );
    cost(
        "rare element",
        "mouse: table, atom",
        TOLUENE,
        |p, w| {
            w.ui("Periodic table…")
                .ui(At::role(Role::Button, "Pd"))
                .click(p.atoms[6], ATOM)
                .back()
                .ui(At::role(Role::Button, "C"))
        },
        palladium,
    );

    let gone = |a: &OpenDrawApp| mol(a).atoms.len() == 6;
    cost(
        "delete an atom",
        "mouse: Eraser",
        TOLUENE,
        |p, w| w.ui("Eraser").click(p.atoms[6], ATOM).then_bond(),
        gone,
    );
    cost(
        "delete an atom",
        "key Delete",
        TOLUENE,
        |p, w| w.over(p.atoms[6], ATOM).key(Modifiers::NONE, Key::Delete),
        gone,
    );
    cost(
        "delete an atom",
        "Ctrl+3, click, Ctrl+2",
        TOLUENE,
        |p, w| {
            w.key(CTRL, Key::Num3)
                .click(p.atoms[6], ATOM)
                .back()
                .key(CTRL, Key::Num2)
        },
        gone,
    );
}

#[test]
#[ignore]
fn cost_of_bonds() {
    // Bond 2 is a single one of the ring, 6 that to the methyl.
    let order = |n: usize, o: BondOrder| move |a: &OpenDrawApp| mol(a).bonds[n].order == o;
    let double = || order(6, BondOrder::Double);
    cost(
        "bond to double",
        "mouse: click (bond tool on)",
        TOLUENE,
        |p, w| w.click(p.bonds[6], BOND_SIZE),
        double(),
    );
    cost(
        "bond to double",
        "mouse: Double bond, click",
        TOLUENE,
        |p, w| w.ui("Double bond").click(p.bonds[6], BOND_SIZE).then_bond(),
        double(),
    );
    cost(
        "bond to double",
        "key 2",
        TOLUENE,
        |p, w| w.over(p.bonds[6], BOND_SIZE).keys("2"),
        double(),
    );

    let wedge = |a: &OpenDrawApp| mol(a).bonds[6].stereo == BondStereo::WedgeUp;
    cost(
        "wedge",
        "mouse: Wedge bond, click",
        TOLUENE,
        |p, w| w.ui("Wedge bond").click(p.bonds[6], BOND_SIZE).then_bond(),
        wedge,
    );
    cost(
        "wedge",
        "key w",
        TOLUENE,
        |p, w| w.over(p.bonds[6], BOND_SIZE).keys("w"),
        wedge,
    );
    let dative = |a: &OpenDrawApp| mol(a).bonds[6].stereo == BondStereo::Dative;
    cost(
        "dative bond",
        "mouse",
        TOLUENE,
        |p, w| w.ui("Dative bond").click(p.bonds[6], BOND_SIZE).then_bond(),
        dative,
    );
    cost(
        "dative bond",
        "idea: a key",
        TOLUENE,
        |p, w| w.over(p.bonds[6], BOND_SIZE).key(Modifiers::NONE, Key::F9),
        |_| true,
    );

    let fused = |a: &OpenDrawApp| mol(a).atoms.len() == 11;
    cost(
        "fused benzene",
        "mouse",
        TOLUENE,
        |p, w| {
            w.ui("Benzene ring")
                .click(p.bonds[2], BOND_SIZE)
                .then_bond()
        },
        fused,
    );
    cost(
        "fused benzene",
        "key a",
        TOLUENE,
        |p, w| w.over(p.bonds[2], BOND_SIZE).keys("a"),
        fused,
    );
    let phenyl = |a: &OpenDrawApp| mol(a).atoms.len() == 13 || mol(a).atoms.len() == 12;
    cost(
        "phenyl on an atom",
        "mouse",
        TOLUENE,
        |p, w| w.ui("Benzene ring").click(p.atoms[6], ATOM).then_bond(),
        phenyl,
    );
    cost(
        "phenyl on an atom",
        "key a",
        TOLUENE,
        |p, w| w.over(p.atoms[6], ATOM).keys("a"),
        phenyl,
    );
    let cyclopropane = |a: &OpenDrawApp| mol(a).atoms.len() == 9;
    cost(
        "cyclopropane on an atom",
        "key v",
        TOLUENE,
        |p, w| w.over(p.atoms[6], ATOM).keys("v"),
        cyclopropane,
    );
    cost(
        "cyclopropane on an atom",
        "mouse, bond by bond",
        TOLUENE,
        |p, w| {
            let a = p.atoms[6];
            let (b, c) = (a + vec2(-37.5, -65.0), a + vec2(37.5, -65.0));
            w.drag(a, b, [20.0, 20.0])
                .drag(b, c, [20.0, 20.0])
                .drag(c, a, [20.0, 20.0])
        },
        |_| true,
    );

    let chain = |n: usize| move |a: &OpenDrawApp| mol(a).atoms.len() == 7 + n;
    cost(
        "hexyl chain",
        "mouse: Chain, drag",
        TOLUENE,
        |p, w| {
            let u = (p.atoms[1] - p.atoms[0]).length();
            w.ui("Chain")
                .drag(
                    p.atoms[6],
                    p.atoms[6] + vec2(0.866 * 6.0 * u, 0.0),
                    [40.0, 40.0],
                )
                .then_bond()
        },
        |a| mol(a).atoms.len() > 10,
    );
    let straight = |a: &OpenDrawApp| chain(6)(a) && smiles(a).contains("CCCCCCC");
    cost(
        "hexyl chain",
        "keys Z z, the pointer still",
        TOLUENE,
        |p, w| w.over(p.atoms[6], ATOM).keys("Zz"),
        straight,
    );
}

#[test]
#[ignore]
fn cost_of_selecting() {
    // Two toluenes, the second to the right.
    const TWO: &str = "ca1_→→→→→→ca1";
    let one = |a: &OpenDrawApp| a.docs[0].editor.selected_atoms.len() == 7;
    let round = |p: &Place| {
        let r = egui::Rect::from_points(&p.atoms[..7]).expand(24.0);
        (r.left_top(), r.right_bottom())
    };
    cost(
        "select a molecule",
        "mouse: Select, double click",
        TWO,
        |p, w| w.ui("Select").double(p.atoms[3]).then_bond(),
        one,
    );
    cost(
        "select a molecule",
        "Ctrl+drag",
        TWO,
        |p, w| {
            let (a, b) = round(p);
            w.held(CTRL, |w| w.drag(a, b, [40.0, 40.0]))
        },
        one,
    );
    cost(
        "select a molecule",
        "Ctrl+1, double click",
        TWO,
        |p, w| {
            w.key(CTRL, Key::Num1)
                .double(p.atoms[3])
                .back()
                .key(CTRL, Key::Num2)
        },
        one,
    );
    cost(
        "select a molecule",
        "idea: a key over it",
        TWO,
        |p, w| w.over(p.atoms[3], ATOM).key(Modifiers::NONE, Key::F9),
        |_| true,
    );

    let by = vec2(0.0, 150.0);
    let moved = |a: &OpenDrawApp| {
        a.docs[0].editor.selected_atoms.len() == 7 && !a.docs[0].editor.undo_stack.is_empty()
    };
    cost(
        "move a molecule",
        "mouse: Select, double click, drag",
        TWO,
        |p, w| {
            w.ui("Select")
                .double(p.atoms[3])
                .drag(p.atoms[3], p.atoms[3] + by, [20.0, 20.0])
                .then_bond()
        },
        moved,
    );
    cost(
        "move a molecule",
        "Ctrl+drag, Shift+drag",
        TWO,
        |p, w| {
            let (a, b) = round(p);
            w.held(CTRL, |w| w.drag(a, b, [40.0, 40.0]))
                .held(Modifiers::SHIFT, |w| w.drag(b, b + by, [20.0, 20.0]))
        },
        moved,
    );

    let copied = |a: &OpenDrawApp| {
        // All of the copy went along: it is a ring still.
        let m = mol(a);
        let [p, q] = [14, 17].map(|n| m.atoms[n].pos);
        m.atoms.len() == 21
            && (p[0] - q[0]).hypot(p[1] - q[1]) < 3.1
            && p[1] - m.atoms[0].pos[1] > 3.0
    };
    for (way, mouse) in [
        ("mouse: Select, double click, Ctrl+C, Ctrl+V, drag", true),
        ("Ctrl+drag, Ctrl+C, Ctrl+V, Shift+drag", false),
    ] {
        // Ctrl+C itself writes to the real clipboard: Ctrl+J, which is nothing, stands in for it.
        let (mut app, p) = desk(TWO);
        let text = {
            let (mut other, _) = desk(TOLUENE);
            chord(CTRL, Key::A).wait(5).run(&mut other);
            other.state().docs[0].editor.copy_to_string().unwrap()
        };
        let paste = Script::new().events(vec![egui::Event::Paste(text)]);
        tell(
            "duplicate a molecule and place it",
            way,
            &mut app,
            |p, w| {
                let w = if mouse {
                    w.ui("Select").double(p.atoms[3])
                } else {
                    let (a, b) = round(p);
                    w.held(CTRL, |w| w.drag(a, b, [40.0, 40.0]))
                };
                let w = w.key(CTRL, Key::J).then(paste);
                // The paste is a bond further right and down.
                let u = (p.atoms[1] - p.atoms[0]).length();
                let at = p.atoms[3] + vec2(u, u);
                if mouse {
                    w.drag(at, at + by, [20.0, 20.0]).then_bond()
                } else {
                    w.held(Modifiers::SHIFT, |w| w.drag(at, at + by, [20.0, 20.0]))
                }
            },
            p,
            copied,
        );
    }
    cost(
        "duplicate a molecule and place it",
        "idea: a key over it, Ctrl+Shift+drag",
        TWO,
        |p, w| {
            w.over(p.atoms[3], ATOM)
                .key(Modifiers::NONE, Key::F9)
                .held(Modifiers::SHIFT, |w| {
                    w.drag(p.atoms[3], p.atoms[3] + by, [20.0, 20.0])
                })
        },
        |_| true,
    );

    let turned = |a: &OpenDrawApp| (mol(a).atoms[3].pos[0] - mol(a).atoms[0].pos[0]).abs() < 0.1;
    cost(
        "turn by 90°",
        "Ctrl+A, Ctrl+R 90",
        TOLUENE,
        |_, w| {
            w.key(CTRL, Key::A)
                .then(chord(CTRL, Key::R).wait(3).type_text("90").key(Key::Enter))
        },
        turned,
    );
    cost(
        "turn by 90°",
        "Ctrl+A, menu, 90",
        TOLUENE,
        |_, w| {
            w.key(CTRL, Key::A)
                .menu("Structure", "Rotate… Ctrl+R")
                .then(Script::new().type_text("90").key(Key::Enter))
        },
        turned,
    );
    let flipped = |a: &OpenDrawApp| a.docs[0].editor.undo_stack.len() > 3;
    cost(
        "flip a substituent",
        "box, Ctrl+Shift+F",
        "ca11",
        |p, w| {
            let r = egui::Rect::from_points(&p.atoms[..6]).expand(20.0);
            w.held(CTRL, |w| {
                w.drag(r.left_bottom(), r.right_top(), [40.0, 40.0])
            })
            .key(CTRL | Modifiers::SHIFT, Key::F)
        },
        flipped,
    );
}

#[test]
#[ignore]
fn cost_of_schemes() {
    const TWO: &str = "ca1_→→→→→→→→→ca1o";
    // The arrow goes between the two, its text over and under it.
    let gap = |p: &Place| {
        let (l, r) = p.atoms.split_at(7);
        let l = egui::Rect::from_points(l);
        let r = egui::Rect::from_points(r);
        let y = l.center().y;
        (pos2(l.right() + 25.0, y), pos2(r.left() - 25.0, y))
    };
    let middle = |p: &Place| {
        let (a, b) = gap(p);
        a + (b - a) / 2.0
    };
    let one = |a: &OpenDrawApp| arrows(a) == 1;
    const END: [f32; 2] = [30.0, 30.0];
    cost(
        "reaction arrow",
        "mouse",
        TWO,
        |p, w| {
            let (a, b) = gap(p);
            w.ui("Reaction arrow").drag(a, b, END).then_bond()
        },
        one,
    );
    cost(
        "reaction arrow",
        "menu",
        TWO,
        |p, w| {
            let (a, b) = gap(p);
            w.menu("Reaction", "Add reaction arrow ")
                .drag(a, b, END)
                .then_bond()
        },
        one,
    );
    cost(
        "reaction arrow",
        "Reaction ▸ Arrange as scheme",
        TWO,
        |_, w| w.menu("Reaction", "Arrange as reaction scheme"),
        one,
    );
    cost(
        "reaction arrow",
        "idea: a tool key",
        TWO,
        |p, w| {
            let (a, b) = gap(p);
            w.key(CTRL, Key::F9)
                .drag(a, b, END)
                .back()
                .key(CTRL, Key::F9)
        },
        |_| true,
    );

    let (above, below) = ("Pd(PPh3)4, K2CO3", "dioxane, 90 C");
    let enter = || Script::new().key(Key::Enter);
    let line = |t: &str| Script::new().type_text(t);
    for (name, a, b) in [
        ("conditions over and under an arrow", above, below),
        ("the same without the typing", "x", "y"),
    ] {
        // The arrow is there already.
        let ready = || {
            let (mut app, p) = desk(TWO);
            let (from, to) = gap(&p);
            Script::new()
                .click("Reaction arrow")
                .drag_to(from, to, 8)
                .wait(5)
                .click("Single bond")
                .wait(5)
                .run(&mut app);
            let place = place(&mut app);
            (app, place)
        };
        let (mut app, place) = ready();
        let by_mouse = |p: &Place, w: Way| {
            let m = middle(p);
            w.ui("Text")
                .click(m - vec2(0.0, 22.0), END)
                .then(line(a).then(enter()))
                .click(m + vec2(0.0, 22.0), END)
                .then(line(b).then(enter()))
                .then_bond()
        };
        tell(name, "mouse", &mut app, by_mouse, place, |a| texts(a) == 2);

        let (mut app, place) = ready();
        let by_key = |p: &Place, w: Way| w.over(middle(p), [60.0, 16.0]).then(conditions(a, b));
        let ok = |app: &OpenDrawApp| {
            let [over, under] = &condition_texts(app)[..] else {
                return false;
            };
            let arrow = the_arrow(mol(app));
            let middle = (arrow.tail[0] + arrow.head[0]) / 2.0;
            let y = arrow.tail[1];
            [&over.0, &under.0] == [a, b]
                && [over, under].iter().all(|t| (t.1[0] - middle).abs() < 0.01)
                && over.1[1] < y
                && y < under.1[1]
        };
        let way = "` over the arrow, Tab between";
        tell(name, way, &mut app, by_key, place, ok);
    }
    cost(
        "+ between structures",
        "mouse: Text, click, +",
        TWO,
        |p, w| {
            w.ui("Text")
                .click(middle(p), END)
                .then(line("+").then(enter()))
                .then_bond()
        },
        |a| texts(a) == 1,
    );
    cost(
        "reaction table",
        "mouse",
        TWO,
        |_, w| w.menu("Reaction", "Arrange as reaction scheme"),
        |a| reaction_table(a).is_some(),
    );

    // Curly arrows: two in a row, from the O to a carbon.
    let curly = |a: &OpenDrawApp| mol(a).objects.len() == 2;
    cost(
        "two curly arrows",
        "mouse",
        "ca1o",
        |p, w| {
            w.ui("Curly arrow")
                .drag(p.atoms[6], p.atoms[1], ATOM)
                .drag(p.bonds[2], p.atoms[3], ATOM)
                .then_bond()
        },
        curly,
    );
    cost(
        "two curly arrows",
        "idea: a tool key",
        "ca1o",
        |p, w| {
            w.key(CTRL, Key::F9)
                .drag(p.atoms[6], p.atoms[1], ATOM)
                .drag(p.bonds[2], p.atoms[3], ATOM)
                .back()
                .key(CTRL, Key::F9)
        },
        |_| true,
    );
    let object = |a: &OpenDrawApp| !mol(a).objects.is_empty();
    cost(
        "lone pair",
        "mouse: Symbols",
        "ca1o",
        |p, w| {
            w.ui("Symbols")
                .ui(At::role(Role::Button, "Lone pair (dots)"))
                .click(p.atoms[6], ATOM)
                .then_bond()
        },
        object,
    );
    cost(
        "lone pair",
        "idea: a key",
        "ca1o",
        |p, w| w.over(p.atoms[6], ATOM).key(Modifiers::NONE, Key::F9),
        |_| true,
    );
    cost(
        "n brackets",
        "Ctrl+A, Bracket, n",
        TOLUENE,
        |_, w| {
            w.key(CTRL, Key::A)
                .ui("Bracket")
                .ui(At::role(Role::Button, "Repeat unit (n)"))
        },
        object,
    );
    cost(
        "n brackets",
        "menu",
        TOLUENE,
        |_, w| {
            w.key(CTRL, Key::A)
                .menu("Structure", "Enclose in brackets (repeating unit) ")
        },
        object,
    );
}

/// The table's cells, filled in one after the other.
#[test]
#[ignore]
fn cost_of_cells() {
    for cells in [2_usize, 6] {
        for way in [
            "double click on each",
            "Tab to the next",
            "idea: click on each",
        ] {
            let (mut app, _) = desk("ca1n_→→→→ca1o_→→→→→→→→ca1");
            Script::new()
                .click(At::role(Role::Button, "Reaction"))
                .wait(5)
                .click(At::role(Role::Button, "Arrange as reaction scheme"))
                .wait(60)
                .run(&mut app);
            Script::new().click("Fit to window").wait(30).run(&mut app);
            // Those of the two reactants in rows that are one under the other, which is the way
            // Tab goes.
            let rows = ["Equivalents", "Sample Mass", "%Weight"];
            let places = (0..cells).map(|n| (n % 2, rows[n / 2]));
            let places: Vec<_> = places.collect();
            let at: Vec<At> = places
                .iter()
                .map(|(column, row)| reactant_cell(&app, *column, row))
                .collect();
            // A value of its own in each, to tell that it is there and not next to it.
            let value = |n: usize| format!("{}.5", n + 1);
            let mut p = place(&mut app);
            p.start = FREE;
            Script::new().move_to(FREE).run(&mut app);
            tell(
                &format!("{cells} cells of the table"),
                way,
                &mut app,
                |_, mut w| {
                    for (n, cell) in at.into_iter().enumerate() {
                        let typed = Script::new().type_text(&value(n));
                        w = match way {
                            "Tab to the next" if n > 0 => {
                                let last = n + 1 == cells;
                                let typed = Script::new().key(Key::Tab).wait(2).then(typed);
                                w.then(if last { typed.key(Key::Enter) } else { typed })
                            }
                            "double click on each" => w
                                .step(
                                    Kind::Canvas,
                                    Script::new().click(cell.clone()).click(cell),
                                    0.0,
                                )
                                .then(typed.key(Key::Enter)),
                            "Tab to the next" => w
                                .step(
                                    Kind::Canvas,
                                    Script::new().click(cell.clone()).click(cell),
                                    0.0,
                                )
                                .then(typed),
                            _ => w
                                .step(Kind::Canvas, Script::new().click(cell), 0.0)
                                .then(typed.key(Key::F9)),
                        };
                    }
                    w
                },
                p,
                |a| {
                    let table = reaction_table(a).unwrap();
                    let entered = |(n, (column, row)): (usize, &(usize, &str))| {
                        let entry = &table.reactants[*column];
                        let number = match *row {
                            "Equivalents" => entry.equivalents,
                            "Sample Mass" => entry.sample_mass,
                            _ => entry.percent_weight,
                        };
                        number == value(n).parse().ok()
                    };
                    places.iter().enumerate().all(entered)
                },
            );
        }
    }
}

#[test]
#[ignore]
fn cost_of_looks() {
    cost(
        "colour a structure",
        "Ctrl+A, Line color, red",
        TOLUENE,
        |_, w| w.key(CTRL, Key::A).ui("Line color").ui("#DC2626"),
        |a| a.docs[0].editor.undo_stack.len() > 3,
    );
    cost(
        "colour a structure",
        "menu, red",
        TOLUENE,
        |_, w| {
            w.key(CTRL, Key::A)
                .ui("Format")
                .ui(At::from(pos2(494.0, 95.0)).within([213.0, 20.0]))
                .ui("#DC2626")
        },
        |a| a.docs[0].editor.undo_stack.len() > 3,
    );
    cost(
        "fill a ring",
        "Ctrl+A, More formatting",
        TOLUENE,
        |_, w| {
            w.key(CTRL, Key::A)
                .ui("More formatting")
                .ui(At::role(Role::Button, "Fill ring"))
                .ui("#DC2626")
        },
        |a| a.docs[0].editor.undo_stack.len() > 3,
    );
    cost(
        "bold label",
        "Ctrl+A, Bold",
        "ca1o",
        |_, w| w.key(CTRL, Key::A).ui("Bold"),
        |a| a.docs[0].editor.undo_stack.len() > 3,
    );
    cost(
        "bold label",
        "Ctrl+A, Ctrl+B",
        "ca1o",
        |_, w| w.key(CTRL, Key::A).key(CTRL, Key::B),
        |a| a.docs[0].editor.undo_stack.len() > 3,
    );

    // The window: views and tabs.
    cost(
        "2D to 3D view and back",
        "mouse",
        TOLUENE,
        |p, w| {
            w.ui(p_button(p.three_d[1]))
                .ui(At::role(Role::Button, "2D"))
        },
        |_| true,
    );
    cost(
        "2D to 3D view and back",
        "idea: a key each",
        TOLUENE,
        |_, w| w.key(CTRL, Key::F9).key(CTRL, Key::F9),
        |_| true,
    );
    cost(
        "3D model of the drawing",
        "menu",
        TOLUENE,
        |p, w| {
            w.ui(At::from(p.three_d[0]).within([21.0, 20.0]))
                .ui("Generate 3D from 2D ")
        },
        |_| true,
    );
    let two = |a: &OpenDrawApp| a.docs.len() == 2;
    cost("new document", "mouse: +", TOLUENE, |_, w| w.ui("+"), two);
    cost(
        "new document",
        "mouse: New",
        TOLUENE,
        |_, w| w.ui("New (Ctrl+N)"),
        two,
    );
    cost(
        "new document",
        "Ctrl+N",
        TOLUENE,
        |_, w| w.key(CTRL, Key::N),
        two,
    );
    cost(
        "the other tab",
        "mouse",
        TOLUENE,
        |_, w| {
            // As wide as the tab is without its ×.
            w.ui(At::from("Close (unsaved changes)")
                .offset(vec2(-60.0, 0.0))
                .within([100.0, 24.0]))
        },
        |_| true,
    );
    cost(
        "the other tab",
        "idea: Ctrl+Tab",
        TOLUENE,
        |_, w| w.key(CTRL, Key::F9),
        |_| true,
    );
    cost(
        "panel tab: Design",
        "mouse",
        TOLUENE,
        |_, w| {
            w.ui("Open the 2D structure panel")
                .ui(At::role(Role::Tab, "Design"))
        },
        |_| true,
    );
}

fn p_button(at: Pos2) -> At {
    At::from(at).within([52.0, 30.0])
}

/// A whole drawing, stage by stage: 4-bromoanisole + phenylboronic acid -> 4-methoxybiphenyl.
#[derive(Clone, Copy, PartialEq)]
enum Hand {
    /// Buttons and menus, as one who knows no key.
    Mouse,
    /// The keys there are, the mouse where there are none.
    Keys,
    /// With the keys and boxes that the app does not have.
    Idea,
}

struct Sheet {
    app: App,
    cost: Cost,
    pointer: Pos2,
}

impl Sheet {
    fn stage(&mut self, name: &str, hand: Hand, does: impl FnOnce(&Place, Way) -> Way) {
        let mut p = place(&mut self.app);
        p.start = self.pointer;
        Script::new()
            .move_to(self.pointer)
            .wait(2)
            .run(&mut self.app);
        let way = does(&p, Way::new(&p));
        let before = self.cost.all();
        let (ui, canvas, keys) = (self.cost.ui, self.cost.canvas, self.cost.keys);
        let end = way.pointer;
        let last_ui = way.steps.last().is_some_and(|s| s.kind == Kind::Ui);
        let (cost, _) = play(&mut self.app, way, std::mem::take(&mut self.cost), |_| true);
        self.pointer = if last_ui {
            self.app
                .ctx
                .input(|i| i.pointer.latest_pos())
                .unwrap_or(end)
        } else {
            end
        };
        self.cost = cost;
        let c = &self.cost;
        let who = match hand {
            Hand::Mouse => "mouse",
            Hand::Keys => "keys",
            Hand::Idea => "idea",
        };
        println!(
            "STAGE\t{who}\t{name}\t{:.2}\t{:.2}\t{:.2}\t{:.2}",
            c.all() - before,
            c.ui - ui,
            c.canvas - canvas,
            c.keys - keys
        );
    }
}

/// The atoms furthest left and right of the last `n` drawn.
fn ends(p: &Place, n: usize) -> [Pos2; 2] {
    let last = &p.atoms[p.atoms.len() - n..];
    let by = |a: &&Pos2, b: &&Pos2| a.x.total_cmp(&b.x);
    [
        *last.iter().min_by(by).unwrap(),
        *last.iter().max_by(by).unwrap(),
    ]
}

fn suzuki(hand: Hand) {
    const PAGE: [f32; 2] = [60.0, 60.0];
    const END: [f32; 2] = [30.0, 30.0];
    let mut app = start();
    Script::new().click("Collapse panel").wait(20).run(&mut app);
    zoom_out(&mut app, 3);
    let mut s = Sheet {
        app,
        cost: Cost {
            smallest: f32::INFINITY,
            ..Cost::default()
        },
        pointer: FREE,
    };
    let y = 480.0;
    let element = |e: &str| At::role(Role::Button, e);
    let label = |t: &str| {
        Script::new()
            .key(Key::Backtick)
            .wait(2)
            .type_text(t)
            .key(Key::Enter)
    };
    let enter = |t: &str| Script::new().type_text(t).key(Key::Enter);
    let mouse = hand == Hand::Mouse;
    // A carbon on the ring atom at `on`, and what the key makes of it.
    let substituent = |w: Way, on: Pos2, key: &str| w.over(on, ATOM).keys("1").keys(key);
    let ring = |s: &mut Sheet, name: &str, x: f32| {
        s.stage(name, hand, |_, w| {
            if mouse {
                w.ui("Benzene ring").click(pos2(x, y), PAGE)
            } else {
                w.over(pos2(x - 40.0, y), PAGE).keys("ca")
            }
        })
    };
    let methoxy = |s: &mut Sheet, atoms: usize, name: &str| {
        s.stage(name, hand, |p, w| {
            let [l, r] = ends(p, atoms);
            if mouse {
                let o = l + (l - r) / 2.0;
                w.ui(element("O"))
                    .drag(l, o, NEXT)
                    .ui(element("C"))
                    .drag(o, bent(l, o, 60.0), NEXT)
            } else {
                substituent(w, l, "q")
            }
        })
    };
    ring(&mut s, "ring 1", 230.0);
    methoxy(&mut s, 6, "OMe");
    let drawn = mol(s.app.state()).atoms.len();
    s.stage("Br", hand, |p, w| {
        let [_, r] = ends(p, drawn);
        if mouse {
            w.ui(element("Br")).drag(r, beside(&p.atoms, r), NEXT)
        } else {
            substituent(w, r, "b")
        }
    });
    ring(&mut s, "ring 2", 480.0);
    s.stage("B(OH)2", hand, |p, w| {
        let [l, r] = ends(p, 6);
        if mouse {
            let b = r + (r - l) / 2.0;
            // Boron, and the two oxygens on it.
            w.ui("Periodic table…")
                .ui(element("B"))
                .drag(r, b, NEXT)
                .ui(element("O"))
                .drag(b, bent(r, b, 60.0), NEXT)
                .drag(b, bent(r, b, -60.0), NEXT)
        } else {
            w.over(r, ATOM).keys("1").then(label("B(OH)2"))
        }
    });
    s.stage("arrow", hand, |_, w| {
        let (a, b) = (pos2(640.0, y), pos2(800.0, y));
        match hand {
            Hand::Idea => w.key(CTRL, Key::F9).drag(a, b, END),
            _ => w.ui("Reaction arrow").drag(a, b, END),
        }
    });
    s.stage("conditions, +", hand, |_, w| {
        let (m, plus) = (pos2(720.0, y), pos2(365.0, y));
        let (above, below) = ("Pd(PPh3)4, K2CO3", "dioxane, 90 C");
        match hand {
            Hand::Idea => w
                .over(m, [120.0, 16.0])
                .then(
                    Script::new()
                        .type_text("`")
                        .type_text(above)
                        .key(Key::F9)
                        .type_text(below)
                        .key(Key::F9),
                )
                .over(plus, END)
                .then(Script::new().key(Key::F9)),
            Hand::Keys => w
                .over(m, [120.0, 16.0])
                .then(conditions(above, below))
                .ui("Text")
                .click(plus, END)
                .then(enter("+")),
            Hand::Mouse => w
                .ui("Text")
                .click(m - vec2(0.0, 24.0), END)
                .then(enter(above))
                .click(m + vec2(0.0, 24.0), END)
                .then(enter(below))
                .click(plus, END)
                .then(enter("+")),
        }
    });
    // The keys draw with any tool; the ring button changes it back by itself.
    if hand == Hand::Idea {
        chord(CTRL, Key::Num2).run(&mut s.app);
    }
    ring(&mut s, "product: ring", 930.0);
    methoxy(&mut s, 6, "product: OMe");
    s.stage("product: phenyl", hand, |p, w| {
        let [_, r] = ends(p, 8);
        let far = p.atoms[p.atoms.len() - 8..]
            .iter()
            .copied()
            .filter(|a| (a.y - r.y).abs() < 8.0 && a.x < r.x - 20.0)
            .max_by(|a, b| a.x.total_cmp(&b.x))
            .unwrap();
        // On an atom of a ring a ring is fused: a carbon first, and the ring on that.
        if mouse {
            w.ui("Single bond")
                .click(r, ATOM)
                .ui("Benzene ring")
                .click(r + (r - far) / 2.0, ATOM)
        } else {
            substituent(w, r, "a")
        }
    });
    let state = s.app.state();
    let who = match hand {
        Hand::Mouse => "mouse",
        Hand::Keys => "keys",
        Hand::Idea => "idea",
    };
    let c = &s.cost;
    println!(
        "WHOLE\t{who}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\ttrips {} clicks {} keys {} switches {}\t{} arrows, {} texts\t{}",
        c.all(),
        c.ui,
        c.canvas,
        c.keys,
        c.trips,
        c.clicks,
        c.presses,
        c.switches,
        arrows(state),
        texts(state),
        elements(state)
    );
    println!("WHOLE\t{who}\t{}", smiles(state));
}

#[test]
#[ignore]
fn cost_of_a_scheme_by_mouse() {
    suzuki(Hand::Mouse);
}
#[test]
#[ignore]
fn cost_of_a_scheme_by_keys() {
    suzuki(Hand::Keys);
}
#[test]
#[ignore]
fn cost_of_a_scheme_by_ideas() {
    suzuki(Hand::Idea);
}

/// A document that has something of every kind to write to a file: toluene drawn, a 3D model with
/// its conformers and a scan, and an assembly; shown in `view`.
fn files(view: ViewMode, tab: ui::view3d::Tab3d) -> (App, Place) {
    let mut app = start();
    keys(TOLUENE).wait(20).run(&mut app);
    let ctx = app.ctx.clone();
    let state = app.state_mut();
    let done = crate::document::tests::with_results();
    let doc = &mut state.docs[0];
    doc.three_d = done.three_d;
    doc.conformers = done.conformers;
    doc.scan = done.scan;
    state.run(&ctx, Command::CreateAssembly);
    state.view = view;
    state.view3d.tab = tab;
    app.run_steps(20);
    let place = place(&mut app);
    (app, place)
}

/// What it costs to write each thing to a file, up to where the dialog opens ([`dialogs`] opens
/// none in a test, and notes what it was to ask).
#[test]
#[ignore]
fn cost_of_files() {
    use ui::view3d::Tab3d::{Conformers, Edit, Scan};
    let ask = |what: &str, way: &str, view, tab, name: &str, does: &dyn Fn(Way) -> Way| {
        let (mut app, place) = files(view, tab);
        dialogs::answers::asked();
        tell(
            what,
            way,
            &mut app,
            |_, w| does(w),
            place,
            |_| {
                let asked = dialogs::answers::asked();
                asked.len() == 1 && asked[0].name.ends_with(name)
            },
        );
    };
    fn export(w: Way, row: &'static str) -> Way {
        let button = |name: &'static str| At::role(Role::Button, name);
        w.ui(button("File")).ui(button("Export")).ui(row)
    }
    let shortcut = |w: Way| w.key(CTRL | Modifiers::SHIFT, Key::E);
    use ViewMode::{Assembly, ThreeD, TwoD};
    let menu = "mouse: menu";
    let keys = "keys: Ctrl+Shift+E";
    for (what, view, tab, name, row) in [
        ("export the 3D model", ThreeD, Edit, ".mol", "3D model…"),
        ("export the assembly", Assembly, Edit, ".pdb", "Assembly…"),
        ("save the assembly", Assembly, Edit, ".pdb", "Assembly…"),
        (
            "export the conformers",
            ThreeD,
            Conformers,
            ".sdf",
            "Conformer search results…",
        ),
        ("export the scan", ThreeD, Scan, ".csv", "Scan results…"),
        ("export the 2D figure", TwoD, Edit, ".smi", "2D figure…"),
    ] {
        ask(what, menu, view, tab, name, &|w| export(w, row));
    }
    ask("export the 3D model", keys, ThreeD, Edit, ".mol", &shortcut);
    ask(
        "export the assembly",
        keys,
        Assembly,
        Edit,
        ".pdb",
        &shortcut,
    );
    ask("save the assembly", keys, Assembly, Edit, ".pdb", &shortcut);
    ask("export the 2D figure", keys, TwoD, Edit, ".smi", &shortcut);
    let tab = "mouse: tab, button";
    ask(
        "export the conformers",
        "mouse: button",
        ThreeD,
        Conformers,
        ".sdf",
        &|w| w.ui("Save SDF…"),
    );
    ask("export the conformers", tab, ThreeD, Edit, ".sdf", &|w| {
        w.ui("Conformers").ui("Save SDF…")
    });
    ask(
        "export the scan",
        "mouse: button",
        ThreeD,
        Scan,
        ".csv",
        &|w| w.ui("Export CSV…"),
    );
    ask("export the scan", tab, ThreeD, Edit, ".csv", &|w| {
        w.ui("Scan").ui("Export CSV…")
    });
    ask(
        "save the 3D picture",
        "mouse: toolbar",
        ThreeD,
        Edit,
        ".png",
        &|w| w.ui("Save image"),
    );
}
