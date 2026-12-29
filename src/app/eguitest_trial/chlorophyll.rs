//! Chlorophyll a, drawn as one would at the desk: a quarter of the macrocycle is drawn, copied and
//! turned until the ring is closed, tidied up by the app, and only then given its double bonds and
//! its magnesium. The side chains and ring E follow, then the phytyl, a third of which is drawn and
//! copied twice, and at last the stereo bonds.
//!
//! Every step is a function that takes the [`Desk`]. Where atoms are is not remembered from one
//! step to the next, since "Clean up" moves them: [`core`] finds those of the macrocycle again, by
//! their IUPAC numbers, and [`named`] all of them.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::f32::consts::{SQRT_2, TAU};
use std::rc::Rc;

use chembuider_rs::molecule::canonical::is_isomorphic;
use chembuider_rs::{BondOrder, BondStereo, Molecule};

use super::*;

/// The middle of the macrocycle, in the drawing's own units.
const MIDDLE: [f32; 2] = [3.0, -3.5];
/// How far a corner of a five-membered ring is from its middle.
const PENTAGON: f32 = BOND * 0.850_650_8;
/// How far the nitrogens are from the middle when all bonds are [`BOND`] long and the meso carbons
/// have 120°.
const NITROGEN: f32 = 2.17;

/// The magnesium among the numbers of [`core`]: it has none of its own.
const MG: usize = 0;
/// The nitrogens of the rings A to D.
const N: [usize; 4] = [21, 22, 23, 24];
/// The double bonds of the macrocycle, as PubChem has them (CID 12085802).
const DOUBLE_BONDS: [(usize, usize); 10] = [
    (1, 20),
    (2, 3),
    (4, 5),
    (6, 22),
    (7, 8),
    (9, 10),
    (11, 12),
    (13, 14),
    (15, 16),
    (19, 24),
];
/// The macrocycle with nothing on it. The two dative bonds are left out, as SMILES has none.
const CHLORIN: &str = "C1=C2C=CC(N2[Mg]3)=CC4=NC(C=C4)=CC5=CC=C(N53)C=C6CCC1=N6";

/// Chlorophyll a without its phytyl, an acid: that of PubChem with the magnesium on the two
/// nitrogens that have a charge there, and its double bonds as they are there.
const CHLOROPHYLLIDE: &str = "CCC1=C(C2=NC1=CC3=C(C4=C(N3[Mg]7)C(=C5C(C(C(=N5)C=C6C(=C(C(=C2)N67)\
    C=C)C)C)CCC(=O)O)C(C4=O)C(=O)OC)C)C";

/// Chlorophyll a itself, the ester of that acid.
const CHLOROPHYLL: &str = "CCC1=C(C2=NC1=CC3=C(C4=C(N3[Mg]7)C(=C5C(C(C(=N5)C=C6C(=C(C(=C2)N67)\
    C=C)C)C)CCC(=O)OCC=C(C)CCCC(C)CCCC(C)CCCC(C)C)C(C4=O)C(=O)OC)C)C";
const FORMULA: &str = "C55H72MgN4O5";

/// The stereo bonds by the names of [`named`], the narrow end first. With the atoms where they are
/// here they say 13^2 R, 17 S, 18 S, P7 R and P11 R, as PubChem has it.
const STEREO: [(&str, &str, BondStereo); 5] = [
    ("13^2", "13^3", BondStereo::WedgeDown),
    ("17", "17^1", BondStereo::WedgeUp),
    ("18", "18^1", BondStereo::WedgeDown),
    ("P7", "P7a", BondStereo::WedgeDown),
    ("P11", "P11a", BondStereo::WedgeDown),
];

/// What is drawn on, and what is noted of it.
struct Desk {
    suite: Suite<OpenDrawApp>,
    /// Only away while a script plays.
    app: Option<App>,
    /// Whether "Clean up" is at work, which moves the atoms from a thread: how far they are in a
    /// frame is another each time.
    moving: Rc<Cell<bool>>,
}

impl Desk {
    fn new(file: &str) -> Self {
        let moving = Rc::new(Cell::new(false));
        let still = Rc::clone(&moving);
        // "Clean up" gives places that differ in the fourth decimal from run to run, and what
        // follows from them in pixels ("pan") differs some forty times as much.
        let suite = drawing_only(file)
            .tolerance(0.02)
            .observe(move |app, seen| {
                if !still.get() {
                    see(app, seen);
                }
            });
        let mut app = start();
        zoom_out(&mut app, 2);
        Self {
            suite,
            app: Some(app),
            moving,
        }
    }

    fn app(&mut self) -> &mut App {
        self.app.as_mut().expect("no script plays")
    }

    fn molecule(&self) -> &Molecule {
        let app = self.app.as_ref().expect("no script plays");
        &app.state().docs[0].editor.molecule
    }

    fn play(&mut self, name: &str, script: Script) {
        let app = self.app.take().expect("no script plays");
        self.app = Some(self.suite.play(name, app, script));
    }

    /// "Clean up", of what is selected or else of all. Where it has put the atoms is compared in
    /// the first frame of the script that comes next.
    fn clean_up(&mut self, name: &str) {
        self.moving.set(true);
        self.play(name, settled(Script::new().click("Clean up")).wait(5));
        self.moving.set(false);
    }

    /// Where on the screen the atoms are now, by their ids.
    fn atoms(&mut self) -> impl Fn(u32) -> At + use<> {
        let on_page = page(self.app());
        let atoms = self.molecule().atoms.iter();
        let places: BTreeMap<u32, Pos2> = atoms
            .map(|atom| (atom.id, on_page(atom.pos[0], atom.pos[1])))
            .collect();
        move |id| At::from(places[&id]).within([30.0, 30.0])
    }

    /// The atom at this place, told from [`MIDDLE`].
    #[track_caller]
    fn atom_at(&self, [x, y]: [f32; 2]) -> u32 {
        atom_near(self.molecule(), [MIDDLE[0] + x, MIDDLE[1] + y])
    }

    fn check(self) {
        table("chlorophyll", &self.suite);
        self.suite.check();
    }
}

/// The atom at this place of the drawing, or not far from it.
#[track_caller]
fn atom_near(molecule: &Molecule, [x, y]: [f32; 2]) -> u32 {
    let far = |pos: [f32; 2]| (pos[0] - x).hypot(pos[1] - y);
    let atoms = molecule.atoms.iter();
    let nearest = atoms.min_by(|a, b| far(a.pos).total_cmp(&far(b.pos)));
    let nearest = nearest.expect("atoms");
    assert!(far(nearest.pos) < 0.5, "no atom at {x} {y}");
    nearest.id
}

/// `[x, y]` turned about the origin by this many quarters, clockwise on the page.
fn turned([x, y]: [f32; 2], quarters: i32) -> [f32; 2] {
    match quarters.rem_euclid(4) {
        0 => [x, y],
        1 => [-y, x],
        2 => [-x, -y],
        _ => [y, -x],
    }
}

fn nothing_selected() -> Script {
    Script::new().key(Key::Escape).wait(20)
}

/// The atoms of the macrocycle by their IUPAC numbers, and [`MG`] when it is there: found by what
/// they are bonded to, and only the first ring by where it is. It must be the right way round, with
/// ring A at the upper left and B at the upper right.
#[track_caller]
fn core(molecule: &Molecule) -> BTreeMap<usize, u32> {
    let pos = |id: u32| molecule.atom_by_id(id).expect("an atom").pos;
    let is = |id: u32, element: &str| molecule.atom_by_id(id).unwrap().element == element;
    let ids = molecule.atoms.iter().map(|atom| atom.id);
    let nitrogens: Vec<u32> = ids.filter(|id| is(*id, "N")).collect();
    assert_eq!(nitrogens.len(), 4);
    let middle = [0, 1].map(|i| nitrogens.iter().map(|id| pos(*id)[i]).sum::<f32>() / 4.0);
    // How far round from the left, clockwise, 0 to 1.
    let round = |id: u32| {
        let [x, y] = pos(id);
        (middle[1] - y).atan2(middle[0] - x).rem_euclid(TAU) / TAU
    };
    let mut rings: Vec<(u32, Vec<u32>)> = nitrogens
        .into_iter()
        .map(|n| {
            let mut alphas = molecule.neighbor_atom_ids(n);
            alphas.retain(|id| is(*id, "C"));
            // The left of the page is in the middle between the rings D and A: none lies over it.
            alphas.sort_by(|a, b| round(*a).total_cmp(&round(*b)));
            (n, alphas)
        })
        .collect();
    rings.sort_by(|a, b| round(a.0).total_cmp(&round(b.0)));

    let near = |id: u32| molecule.neighbor_atom_ids(id);
    let between = |a: u32, b: u32| near(a).into_iter().find(|id| near(b).contains(id));
    let mut found = BTreeMap::new();
    for (k, (n, alphas)) in rings.iter().enumerate() {
        let [first, last] = alphas[..] else {
            panic!("{alphas:?} at a nitrogen");
        };
        let next = rings[(k + 1) % 4].1[0];
        let beta = |id: u32, other: u32| {
            let mut betas = near(id).into_iter().filter(|b| is(*b, "C"));
            betas.find(|b| between(*b, other).is_some_and(|c| c != *n))
        };
        found.insert(N[k], *n);
        found.insert(5 * k + 1, first);
        found.insert(5 * k + 2, beta(first, last).expect("a beta carbon"));
        found.insert(5 * k + 3, beta(last, first).expect("a beta carbon"));
        found.insert(5 * k + 4, last);
        found.insert(5 * k + 5, between(last, next).expect("a meso carbon"));
    }
    let mg = molecule.atoms.iter().find(|atom| atom.element == "Mg");
    found.extend(mg.map(|mg| (MG, mg.id)));
    found
}

/// Pyrrole's skeleton below the middle, its nitrogen up, with the carbon that joins it to the next.
fn quarter(desk: &mut Desk) {
    let on_page = page(desk.app());
    let at = |x: f32, y: f32| on_page(MIDDLE[0] + x, MIDDLE[1] + y);
    let ring = NITROGEN + PENTAGON;
    let alpha = (72.0_f32.to_radians().sin(), 72.0_f32.to_radians().cos());
    let script = Script::new()
        .click("Cyclopentane")
        .click(At::from(at(0.0, ring)).within([60.0, 60.0]))
        .wait(20)
        .move_to(At::from(at(0.0, NITROGEN)).within([30.0, 30.0]))
        .wait(2)
        .then(keys("N"))
        .move_to(At::from(at(PENTAGON * alpha.0, ring - PENTAGON * alpha.1)).within([30.0, 30.0]))
        .wait(2)
        .then(keys("1"))
        .wait(20);
    desk.play("a pyrrole and a meso carbon", script);
}

/// Copies all there is, and puts the copy where it comes to when turned about the middle by this
/// many quarters.
fn copy_round(desk: &mut Desk, name: &str, quarters: i32) {
    let all = chord(scripts::CTRL, Key::A).wait(20);
    desk.play(&format!("{name}: all selected"), all);
    let from_middle = |pos: [f32; 2]| [pos[0] - MIDDLE[0], pos[1] - MIDDLE[1]];
    let atoms = desk.molecule().atoms.iter();
    let meant: Vec<_> = atoms
        .map(|a| turned(from_middle(a.pos), quarters))
        .collect();

    let paste = paste_copied(desk.app())
        .wait(20)
        .then(chord(scripts::CTRL, Key::R))
        .wait(3)
        .type_text(&(90 * quarters).to_string())
        .key(Key::Enter)
        .wait(20);
    desk.play(&format!("{name}: pasted and turned"), paste);

    // It is dragged by the atom that is farthest from all others.
    let (atoms, there) = (&desk.molecule().atoms, meant.len());
    let far = |k: usize| {
        let far =
            |j: usize| (atoms[j].pos[0] - atoms[k].pos[0]).hypot(atoms[j].pos[1] - atoms[k].pos[1]);
        let others = (0..atoms.len()).filter(|j| *j != k).map(far);
        others.fold(f32::INFINITY, f32::min)
    };
    let grip = (there..atoms.len()).max_by(|a, b| far(*a).total_cmp(&far(*b)));
    let grip = grip.expect("a copy");
    let (id, [x, y]) = (atoms[grip].id, meant[grip - there]);
    let (from, on_page) = (desk.atoms(), page(desk.app()));
    let to = At::from(on_page(MIDDLE[0] + x, MIDDLE[1] + y)).within([20.0, 20.0]);
    let drag = Script::new().click("Select").drag_to(from(id), to, 8);
    desk.play(&format!("{name}: put in its place"), drag.wait(20));

    for (atom, meant) in desk.molecule().atoms[there..].iter().zip(&meant) {
        let off = from_middle(atom.pos);
        let off = (off[0] - meant[0]).hypot(off[1] - meant[1]);
        assert!(off < 0.02, "{} is {off} off", atom.id);
    }
}

/// The bonds between quarters: from the meso carbon of the one `quarters` round from the first to
/// the next ring.
fn join(desk: &mut Desk, name: &str, quarters: &[i32]) {
    let alpha = NITROGEN + PENTAGON * (1.0 - 72.0_f32.to_radians().cos());
    let across = BOND * 54.0_f32.to_radians().sin();
    let meso = (NITROGEN * SQRT_2 + BOND * 0.5) / SQRT_2;
    let ends: Vec<_> = quarters
        .iter()
        .map(|&quarter| {
            let from = desk.atom_at(turned([meso, meso], quarter));
            (from, desk.atom_at(turned([alpha, across], quarter)))
        })
        .collect();
    let at = desk.atoms();
    let pick = Script::new()
        .click(At::role(Role::Button, "C"))
        .click("Single bond");
    let script = ends.into_iter().fold(pick, |script, (from, to)| {
        script.drag_to(at(from), at(to), 6).wait(20)
    });
    desk.play(name, script);
}

/// Ring A to the upper left, as chlorophyll is usually drawn: until now a ring was at the top.
fn turn_upright(desk: &mut Desk) {
    let script = chord(scripts::CTRL, Key::A)
        .wait(20)
        .then(chord(scripts::CTRL, Key::R))
        .wait(3)
        .type_text("45")
        .key(Key::Enter)
        .wait(20)
        .then(nothing_selected());
    desk.play("the macrocycle turned by 45°", script);
}

/// The double bonds, each by a click on the middle of its bond.
fn double_bonds(desk: &mut Desk) {
    let core = core(desk.molecule());
    let on_page = page(desk.app());
    let pos = |number: usize| desk.molecule().atom_by_id(core[&number]).unwrap().pos;
    let script = DOUBLE_BONDS
        .iter()
        .fold(Script::new().click("Double bond"), |script, (a, b)| {
            let (a, b) = (pos(*a), pos(*b));
            let middle = on_page((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0);
            script.click(At::from(middle).within([16.0, 16.0])).wait(20)
        });
    desk.play("the double bonds", script);
}

/// The magnesium, bonded to the nitrogens of the rings A and C and with an arrow from the other
/// two, which have a double bond already.
fn magnesium(desk: &mut Desk) {
    let core = core(desk.molecule());
    let nitrogens = N.map(|number| core[&number]);
    let places = nitrogens.map(|id| desk.molecule().atom_by_id(id).unwrap().pos);
    let middle = [0, 1].map(|i| places.iter().map(|pos| pos[i]).sum::<f32>() / 4.0);
    let mg = At::from(page(desk.app())(middle[0], middle[1])).within([30.0, 30.0]);
    let at = desk.atoms();
    let bonds = |script: Script, tool: &str, from: [usize; 2]| {
        from.iter().fold(script.click(tool), |script, k| {
            script.drag_to(at(nitrogens[*k]), mg.clone(), 6).wait(20)
        })
    };
    let script = Script::new()
        .click("Periodic table…")
        .wait(3)
        .click(At::role(Role::Button, "Mg"))
        .wait(3)
        .click("Single bond")
        .click(mg.clone())
        .wait(20);
    let script = bonds(script, "Single bond", [0, 2]);
    let script = bonds(script, "Dative bond", [1, 3]);
    // Off the page, so that nothing is marked as pointed at.
    let script = script.move_to(At::from("Fit to window")).wait(20);
    desk.play("the magnesium", script);
}

/// Whether the macrocycle is as regular as it is to be printed: bonds of one length, and the four
/// quarters alike.
#[track_caller]
fn assert_regular(molecule: &Molecule) {
    let core = core(molecule);
    let far = |a: usize, b: usize| {
        let [a, b] = [a, b].map(|number| molecule.atom_by_id(core[&number]).unwrap().pos);
        (a[0] - b[0]).hypot(a[1] - b[1])
    };
    for (k, n) in N.into_iter().enumerate() {
        let first = 5 * k + 1;
        let round = (first..first + 4).map(|number| (number, number + 1));
        let closing = [
            (first + 4, (first + 4) % 20 + 1),
            (n, first),
            (n, first + 3),
        ];
        for (a, b) in round.chain(closing) {
            assert!((far(a, b) - BOND).abs() < 0.03, "{a}-{b}: {}", far(a, b));
        }
        let radius = far(N[0], N[2]) / 2.0;
        assert!((far(MG, n) - radius).abs() < 0.01, "Mg-{n}: {}", far(MG, n));
    }
}

/// The arrows of the magnesium, by the numbers of what they come from.
fn arrows(molecule: &Molecule) -> Vec<usize> {
    let core = core(molecule);
    let dative = |number: &usize| {
        let bond = molecule.bond_between(core[number], core[&MG]);
        let bond = bond.expect("a bond to Mg");
        bond.stereo == BondStereo::Dative && bond.begin == core[number]
    };
    N.into_iter().filter(dative).collect()
}

/// The macrocycle, all its bonds and the magnesium, with nothing on it yet.
fn macrocycle(desk: &mut Desk) {
    quarter(desk);
    desk.clean_up("the quarter tidied up");
    copy_round(desk, "a second quarter", -1);
    join(desk, "a half", &[0]);
    // What is selected would be all that "Clean up" moves.
    desk.play("the half, nothing selected", nothing_selected());
    desk.clean_up("the half tidied up");
    copy_round(desk, "the other half", 2);
    join(desk, "the ring closed", &[1, -1]);
    desk.play("the ring, nothing selected", nothing_selected());
    desk.clean_up("the ring tidied up");
    turn_upright(desk);
    double_bonds(desk);
    // Last: with it, "Clean up" would pull two of the nitrogens in to the length of a bond.
    magnesium(desk);

    assert_same(desk.molecule(), CHLORIN);
    assert_eq!(arrows(desk.molecule()), [N[1], N[3]]);
    assert_regular(desk.molecule());
}

/// The page moved, so that the macrocycle is at its upper left: the chains go up, and the phytyl
/// ester below it far to the right.
fn make_room(desk: &mut Desk) {
    let by = [vec2(-140.0, 30.0), vec2(-140.0, 30.0)];
    let script = Script::new()
        .move_to(FREE)
        .drag(egui::PointerButton::Secondary, &by)
        .wait(20)
        .move_to(At::from("Fit to window"))
        .wait(20);
    desk.play("the page moved", script);
}

/// The atoms of the side chains and of ring E by their IUPAC numbers, as far as they are drawn:
/// `13^1` is the first after C13. The oxygens have the number of their carbon, `=O13^1` those with
/// a double bond and `O13^3` the others. What is on `O17^3`, the phytyl, is left out.
fn chains(molecule: &Molecule) -> BTreeMap<String, u32> {
    let core = core(molecule);
    let mut seen: Vec<u32> = core.values().copied().collect();
    let mut found = BTreeMap::new();
    for number in [2, 3, 7, 8, 12, 13, 17, 18] {
        let (mut at, mut k) = (core[&number], 0);
        loop {
            let of = format!("O{number}^{k}");
            let near = molecule.neighbor_atom_ids(at);
            let new: Vec<u32> = near.into_iter().filter(|id| !seen.contains(id)).collect();
            seen.extend(&new);
            let mut next = None;
            for id in new {
                let double = molecule.bond_between(at, id).unwrap().order == BondOrder::Double;
                match (molecule.atom_by_id(id).unwrap().element.as_str(), double) {
                    ("O", true) => _ = found.insert(format!("={of}"), id),
                    ("O", false) => {
                        found.insert(of.clone(), id);
                        next = (number != 17).then_some(id);
                    }
                    _ => {
                        k += 1;
                        found.insert(format!("{number}^{k}"), id);
                        next = Some(id);
                    }
                }
            }
            let Some(next) = next else { break };
            at = next;
        }
    }
    found
}

fn pick(element: &str, bond: &str) -> Script {
    Script::new()
        .click(At::role(Role::Button, element))
        .click(bond)
}

/// Where the next atom is, a bond from `from` in the direction `degrees`, clockwise from the
/// right.
fn next(from: [f32; 2], degrees: f32) -> [f32; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [from[0] + BOND * cos, from[1] + BOND * sin]
}

/// The pointer put on each of these atoms, and there the keys `typed`.
fn at_atoms(at: &impl Fn(u32) -> At, ids: &[u32], typed: &str) -> Script {
    ids.iter().fold(Script::new(), |script, id| {
        script.move_to(at(*id)).wait(2).then(keys(typed)).wait(20)
    })
}

/// The first carbon of every alkyl by the key 1. The second of the vinyl and of the ethyl by hand,
/// away from the meso carbons and only about where it belongs: "Clean up" puts that right.
fn alkyls(desk: &mut Desk) {
    let core = core(desk.molecule());
    let firsts = [2, 3, 7, 8, 12, 18].map(|number| core[&number]);
    let script = at_atoms(&desk.atoms(), &firsts, "1");
    desk.play("a carbon on each", script);

    let chains = chains(desk.molecule());
    let [vinyl, ethyl] = ["3^1", "8^1"].map(|name| chains[name]);
    let (at, on_page) = (desk.atoms(), page(desk.app()));
    let by_hand = |from: u32, [x, y]: [f32; 2]| {
        let [x0, y0] = desk.molecule().atom_by_id(from).unwrap().pos;
        At::from(on_page(x0 + x, y0 + y)).within([40.0, 40.0])
    };
    let script = pick("C", "Double bond")
        .drag_to(at(vinyl), by_hand(vinyl, [-1.5, -0.2]), 6)
        .wait(20)
        .click("Single bond")
        .drag_to(at(ethyl), by_hand(ethyl, [0.8, -1.1]), 6)
        .wait(20);
    desk.play("the vinyl and the ethyl by hand", script);
    let alkyls = ["2^1", "3^1", "3^2", "7^1", "8^1", "8^2", "12^1", "18^1"];
    tidy(desk, "the alkyls", &alkyls);
}

/// Ring E, with its ketone: the two carbons on their places, a bond from each other and from the
/// carbons that they join.
fn ring_e(desk: &mut Desk) {
    let core = core(desk.molecule());
    let [c13, c15] = [13, 15].map(|number| desk.molecule().atom_by_id(core[&number]).unwrap().pos);
    let across = [c15[0] - c13[0], c15[1] - c13[1]];
    let far = across[0].hypot(across[1]);
    // An isosceles trapezium with three sides of a bond's length.
    let along = across.map(|x| x / far);
    let inset = (far - BOND) / 2.0;
    let deep = (BOND * BOND - inset * inset).sqrt();
    let corner = |end: [f32; 2], inset: f32| {
        let [x, y] = along;
        [end[0] + x * inset + y * deep, end[1] + y * inset - x * deep]
    };
    let (first, second) = (corner(c13, inset), corner(c15, -inset));
    // Straight out of the ring.
    let out = [0, 1].map(|i| 2.0 * first[i] - c13[i] - second[i]);
    let ketone = next(first, out[1].atan2(out[0]).to_degrees());
    let on_page = page(desk.app());
    let place = |[x, y]: [f32; 2]| At::from(on_page(x, y)).within([20.0, 20.0]);
    let at = desk.atoms();
    let script = pick("C", "Single bond")
        .drag_to(at(core[&13]), place(first), 6)
        .wait(20)
        .drag_to(place(first), place(second), 6)
        .wait(20)
        .drag_to(place(second), at(core[&15]), 6)
        .wait(20)
        .then(pick("O", "Double bond"))
        .drag_to(place(first), place(ketone), 6)
        .wait(20);
    desk.play("ring E and its ketone", script);
}

/// The methyl ester of ring E: a carbon, and the key E makes it CO2Me.
fn methyl_ester(desk: &mut Desk) {
    let from = chains(desk.molecule())["13^2"];
    let [x, y] = next(desk.molecule().atom_by_id(from).unwrap().pos, 120.0);
    let carbon = At::from(page(desk.app())(x, y)).within([20.0, 20.0]);
    let script = pick("C", "Single bond")
        .drag_to(desk.atoms()(from), carbon.clone(), 6)
        .wait(20)
        .move_to(carbon)
        .wait(2)
        .then(keys("E"))
        .wait(20);
    desk.play("the methyl ester", script);
}

/// The propionate at C17, down to the oxygen that the phytyl goes on: the chain straight down and
/// to the left, clear of the methyl ester.
fn propionate(desk: &mut Desk) {
    let c17 = core(desk.molecule())[&17];
    let start = desk.molecule().atom_by_id(c17).unwrap().pos;
    let first = next(start, 90.0);
    let second = next(first, 150.0);
    let third = next(second, 90.0);
    let on_page = page(desk.app());
    let place = |[x, y]: [f32; 2]| At::from(on_page(x, y)).within([20.0, 20.0]);
    let script = pick("C", "Single bond")
        .drag_to(desk.atoms()(c17), place(first), 6)
        .wait(20)
        .drag_to(place(first), place(second), 6)
        .wait(20)
        .drag_to(place(second), place(third), 6)
        .wait(20)
        .then(pick("O", "Double bond"))
        .drag_to(place(third), place(next(third, 30.0)), 6)
        .wait(20)
        .click("Single bond")
        .drag_to(place(third), place(next(third, 150.0)), 6)
        .wait(20)
        // Off the page, and no atom for the keys: nothing is marked.
        .move_to(At::from("Fit to window"))
        .then(keys("_"))
        .wait(20);
    desk.play("the propionate", script);
}

/// "Clean up" of these alone.
fn tidy(desk: &mut Desk, name: &str, chosen: &[&str]) {
    let chains = chains(desk.molecule());
    let ids: Vec<u32> = chosen.iter().map(|name| chains[*name]).collect();
    let script = at_atoms(&desk.atoms(), &ids, "g");
    desk.play(
        &format!("{name}: selected"),
        nothing_selected().then(script),
    );
    desk.clean_up(&format!("{name}: tidied up"));
    desk.play(&format!("{name}: nothing selected"), nothing_selected());
}

/// Whether `molecule` is what `smiles` says, bond by bond but for the arrows and the stereo bonds,
/// which it does not have. Unlike [`assert_drawn`] it compares the structures themselves: for one
/// with as many rings as this, the SMILES of the app takes seconds and depends on the order in
/// which the atoms were drawn.
#[track_caller]
fn assert_same(molecule: &Molecule, smiles: &str) {
    let mut drawn = molecule.clone();
    drawn.bonds.retain(|bond| bond.stereo != BondStereo::Dative);
    for bond in &mut drawn.bonds {
        bond.stereo = BondStereo::None;
    }
    let meant = crate::mechanism::testkit::molecule(smiles);
    assert!(is_isomorphic(&drawn, &meant), "not {smiles}");
}

/// Whether every bond but those of the magnesium is as long as it should be, and no atom in the
/// way of another.
#[track_caller]
fn assert_laid_out(molecule: &Molecule) {
    let atoms: Vec<_> = molecule
        .atoms
        .iter()
        .filter(|a| a.element != "Mg")
        .collect();
    for (k, a) in atoms.iter().enumerate() {
        for b in &atoms[k + 1..] {
            let far = (a.pos[0] - b.pos[0]).hypot(a.pos[1] - b.pos[1]);
            let right = match molecule.bond_between(a.id, b.id) {
                Some(_) => (far - BOND).abs() < 0.03,
                None => far > BOND,
            };
            assert!(right, "{:?} and {:?} are {far} apart", a.pos, b.pos);
        }
    }
}

/// All that is on the macrocycle but the phytyl: the propionate ends in the oxygen it goes on.
fn side_chains(desk: &mut Desk) {
    make_room(desk);
    alkyls(desk);
    // No "Clean up" of these: it would make ring E uneven, and turn the propionate by 10° out
    // of the upright.
    ring_e(desk);
    methyl_ester(desk);
    propionate(desk);

    assert_same(desk.molecule(), CHLOROPHYLLIDE);
    assert_eq!(arrows(desk.molecule()), [N[1], N[3]]);
    assert_regular(desk.molecule());
    assert_laid_out(desk.molecule());
}

/// Where the carbons of the phytyl belong, `P1` to `P16` and the methyls `P3a` to `P15a`, with its
/// oxygen at `oxygen`: down past the methyl ester, then to the right in a level zigzag.
fn phytyl_places(oxygen: [f32; 2]) -> BTreeMap<String, [f32; 2]> {
    let mut places = BTreeMap::new();
    let mut at = oxygen;
    for k in 1..=16 {
        at = next(
            at,
            match k {
                1 | 3 => 90.0,
                _ if k % 2 == 0 => 30.0,
                _ => -30.0,
            },
        );
        places.insert(format!("P{k}"), at);
        if k % 4 == 3 {
            // The double bond is E: the chain goes on across from C1.
            let methyl = if k == 3 { 150.0 } else { -90.0 };
            places.insert(format!("P{k}a"), next(at, methyl));
        }
    }
    places
}

/// All atoms that have a name here: those of [`core`] by their numbers, of [`chains`] and of
/// [`phytyl_places`].
#[track_caller]
fn named(molecule: &Molecule) -> BTreeMap<String, u32> {
    let mut found = chains(molecule);
    let oxygen = molecule.atom_by_id(found["O17^3"]).unwrap().pos;
    let phytyl = phytyl_places(oxygen).into_iter();
    found.extend(phytyl.map(|(name, place)| (name, atom_near(molecule, place))));
    let core = core(molecule).into_iter();
    found.extend(core.map(|(number, id)| (number.to_string(), id)));
    found
}

/// A rectangle dragged with Ctrl around the places from `[left, top]` to `[right, bottom]`.
fn select_within(desk: &mut Desk, name: &str, corner: [f32; 2], opposite: [f32; 2]) {
    let on_page = page(desk.app());
    let [from, to] = [corner, opposite].map(|[x, y]| on_page(x, y));
    let script = Script::new()
        .click("Select")
        .hold(scripts::CTRL)
        .drag_to(from, to, 6)
        .hold(Modifiers::NONE);
    desk.play(name, settled(script).wait(20));
}

/// Where on the screen these places are. To be looked up anew for every script: the panel at the
/// right may be wider once something has been selected, and the page is then elsewhere.
fn look_up<'a>(
    desk: &mut Desk,
    places: &'a BTreeMap<String, [f32; 2]>,
) -> impl Fn(&str) -> At + use<'a> {
    let on_page = page(desk.app());
    move |name| {
        let [x, y] = places[name];
        At::from(on_page(x, y)).within([20.0, 20.0])
    }
}

/// Bonds from each of these to the next.
fn chain(at: &impl Fn(&str) -> At, names: &[&str]) -> Script {
    names.windows(2).fold(Script::new(), |script, ends| {
        script.drag_to(at(ends[0]), at(ends[1]), 6).wait(20)
    })
}

/// The phytyl, not yet bonded to the acid and a bond to the right of where it belongs. Its chain
/// has the same five carbons three times over: they are drawn once and copied twice.
///
/// It is selected and tidied up before it is an ester: the panel gives the SMILES of all that is
/// bonded to what is selected, which takes seconds for as many rings as the acid has.
fn phytyl(desk: &mut Desk) {
    let oxygen = chains(desk.molecule())["O17^3"];
    let [x, y] = desk.molecule().atom_by_id(oxygen).unwrap().pos;
    let mut places = phytyl_places([x + BOND, y]);
    let number = places.len();
    // The methyl of the unit by hand, only about where it belongs.
    let [x, y] = places["P7a"];
    places.insert("by hand".into(), [x + 0.3, y + 0.15]);
    // Where a paste comes to: a bond further right and down.
    for from in ["P7", "P11"] {
        let pasted = places[from].map(|x| x + BOND);
        places.insert(format!("{from} pasted"), pasted);
    }

    let at = look_up(desk, &places);
    let unit = pick("C", "Single bond")
        .click(at("P4"))
        .wait(20)
        .then(chain(&at, &["P4", "P5", "P6", "P7", "by hand"]));
    desk.play("a unit of the phytyl", unit);

    let corner = [places["P4"][0] - 0.4, places["P7a"][1] - 0.4];
    let opposite = [places["P7"][0] + 0.8, places["P4"][1] + 0.4];
    select_within(desk, "the unit selected", corner, opposite);
    for (name, from, to) in [
        ("a second unit", "P7 pasted", "P11"),
        ("a third unit", "P11 pasted", "P15"),
    ] {
        let at = look_up(desk, &places);
        // What is pasted is selected: by one of its atoms it all moves.
        let paste = paste_copied(desk.app())
            .wait(20)
            .drag_to(at(from), at(to), 8)
            .wait(20);
        desk.play(name, settled(paste));
    }
    desk.play("the units, nothing selected", nothing_selected());

    let at = look_up(desk, &places);
    let script = pick("C", "Single bond")
        .click(at("P1"))
        .wait(20)
        .then(chain(&at, &["P1", "P2"]))
        .click("Double bond")
        .then(chain(&at, &["P2", "P3"]))
        .click("Single bond")
        .then(chain(&at, &["P3", "P3a"]))
        .then(chain(&at, &["P3", "P4"]))
        .then(chain(&at, &["P7", "P8"]))
        .then(chain(&at, &["P11", "P12"]))
        .then(chain(&at, &["P15", "P16"]));
    desk.play("the units joined, and the rest of the chain", script);

    // "Clean up" puts the methyls upright, and is told to leave the chain level: it would turn it by
    // 30 degrees for one of its bonds to be.
    let level = menu("Structure", "Straighten a bond when cleaning up").wait(3);
    desk.play("no bond to be turned level", level.click("None").wait(20));
    let corner = [places["P1"][0] - 0.4, places["P1"][1] - 0.4];
    let opposite = [places["P16"][0] + 0.8, places["P16"][1] + 0.4];
    select_within(desk, "the phytyl selected", corner, opposite);
    let selected = &desk.app().state().docs[0].editor.selected_atoms;
    assert_eq!(selected.len(), number);
    desk.clean_up("the phytyl tidied up");
}

/// The phytyl, selected still, moved by its first carbon to below the oxygen of the acid, and
/// bonded to it.
fn ester(desk: &mut Desk) {
    let oxygen = chains(desk.molecule())["O17^3"];
    let start = desk.molecule().atom_by_id(oxygen).unwrap().pos;
    let first = atom_near(desk.molecule(), next([start[0] + BOND, start[1]], 90.0));
    let [x, y] = next(start, 90.0);
    let to = At::from(page(desk.app())(x, y)).within([20.0, 20.0]);
    let script = Script::new()
        .click("Select")
        .drag_to(desk.atoms()(first), to, 6)
        .wait(20);
    desk.play("the phytyl put in its place", settled(script));
    desk.play("the phytyl, nothing selected", nothing_selected());

    let at = desk.atoms();
    let script = Script::new()
        .click("Single bond")
        .drag_to(at(oxygen), at(first), 6)
        .wait(20);
    desk.play("the ester", script);
}

/// The stereo bonds, each by a click on its bond, nearer to where it is narrow.
fn stereo_bonds(desk: &mut Desk) {
    let named = named(desk.molecule());
    let on_page = page(desk.app());
    let pos = |name: &str| desk.molecule().atom_by_id(named[name]).unwrap().pos;
    let script = STEREO
        .iter()
        .fold(Script::new(), |script, (from, to, kind)| {
            let tool = match kind {
                BondStereo::WedgeUp => "Wedge bond",
                _ => "Hashed wedge",
            };
            let ([x0, y0], [x1, y1]) = (pos(from), pos(to));
            let near = on_page(x0 + 0.4 * (x1 - x0), y0 + 0.4 * (y1 - y0));
            script
                .click(tool)
                .click(At::from(near).within([12.0, 12.0]))
                .wait(20)
        });
    desk.play("the stereo bonds", script);
}

/// The phytyl and the stereo bonds, and all of it in sight.
fn finish(desk: &mut Desk) {
    phytyl(desk);
    ester(desk);
    stereo_bonds(desk);
    let script = Script::new()
        // Off the page, and no atom for the keys: nothing is marked.
        .move_to(At::from("Fit to window"))
        .then(keys("_"))
        .click("Fit to window")
        .wait(20)
        .move_to(At::from("2D structure"))
        .wait(20)
        .expect(FORMULA);
    desk.play("chlorophyll a, all in sight", script);
    let editor = &desk.app().state().docs[0].editor;
    assert!(editor.selected_atoms.is_empty() && editor.selected_bonds.is_empty());

    let molecule = desk.molecule();
    assert_same(molecule, CHLOROPHYLL);
    assert_eq!(arrows(molecule), [N[1], N[3]]);
    assert_regular(molecule);
    assert_laid_out(molecule);
    let named = named(molecule);
    for (from, to, kind) in STEREO {
        let bond = molecule.bond_between(named[from], named[to]);
        let bond = bond.expect("a bond");
        let drawn = (bond.begin, bond.end, &bond.stereo);
        assert_eq!(drawn, (named[from], named[to], &kind), "{from}-{to}");
    }
    let stereo =
        |bond: &&chembuider_rs::Bond| !matches!(bond.stereo, BondStereo::None | BondStereo::Dative);
    assert_eq!(molecule.bonds.iter().filter(stereo).count(), STEREO.len());
}

#[test]
fn chlorophyll() {
    let mut desk = Desk::new("chlorophyll");
    macrocycle(&mut desk);
    side_chains(&mut desk);
    finish(&mut desk);
    desk.check();
}
