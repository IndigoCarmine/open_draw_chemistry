//! Drawing a mechanism: the curly arrows of a one-step reaction on the reactants as they are
//! drawn, and for one of several steps a row under the reaction, from the reactants through
//! each intermediate to the products.

use std::collections::{HashMap, HashSet};
use std::f32::consts::{PI, TAU};

use chembuider_rs::BondOrder;
use chembuider_rs::molecule::{
    ArrowKind, BondStereo, CurlyArrow, CurlyEnd, CurlyKind, Molecule, PageObject,
};

use super::state::{El, Refusal, Species, State};
use super::steps::{Source, Step, Target};
use super::{Solved, mapping::Goal};

/// Lengths in bond lengths of the drawing: a drawn hydrogen's bond (longer from an atom with a
/// label, which covers some of it), how far a proton stands
/// from the atom that takes it, the gap between structures, the gap beside an arrow, its
/// length, and the space over a row.
const H_BOND: f32 = 0.75;
const LABEL_H_BOND: f32 = 1.05;
const PROTON_GAP: f32 = 1.5;
const PART_GAP: f32 = 1.5;
const ARROW_GAP: f32 = 0.8;
const ARROW_LENGTH: f32 = 2.4;
const ROW_GAP: f32 = 2.0;
/// A row is broken when it is this long, or as long as the reaction above it.
const ROW_LENGTH: f32 = 30.0;

type Point = [f32; 2];

/// A mechanism ready to be put in the drawing it was worked out from.
#[derive(Debug, Clone)]
pub struct Proposal {
    /// The reaction arrow it is for.
    pub arrow: u32,
    pub steps: usize,
    drawing: Drawing,
}

#[derive(Debug, Clone)]
enum Drawing {
    OnReactants(Box<(Species, Step)>),
    Row(Box<Molecule>),
}

impl Proposal {
    /// The row of intermediates, for a mechanism of several steps.
    pub fn row(&self) -> Option<&Molecule> {
        match &self.drawing {
            Drawing::Row(row) => Some(row),
            Drawing::OnReactants(_) => None,
        }
    }

    /// Put the mechanism in `mol`, the drawing it was worked out from. Returns the curly
    /// arrows added.
    pub fn apply(&self, mol: &mut Molecule) -> Vec<u32> {
        match &self.drawing {
            Drawing::Row(row) => {
                let added = mol.insert(row, [0.0, 0.0]);
                row.curly_arrows()
                    .filter_map(|c| added.objects.get(&c.id).copied())
                    .collect()
            }
            Drawing::OnReactants(step) => {
                let (base, step) = step.as_ref();
                let mut ids: HashMap<usize, u32> = base
                    .nodes
                    .iter()
                    .enumerate()
                    .filter_map(|(i, n)| Some((i, n.id?)))
                    .collect();
                draw_step(mol, &mut ids, base, &State::default(), step)
            }
        }
    }
}

/// Lay out what was `solved` of the reaction of `arrow`: with `in_row`, in a row of its own also
/// when it is one step.
pub fn lay_out(
    mol: &Molecule,
    arrow: u32,
    solved: &Solved,
    in_row: bool,
) -> Result<Proposal, Refusal> {
    let steps = solved.route.steps.len();
    let drawing = match solved.route.steps.as_slice() {
        [] => return Err(Refusal::NothingChanges),
        [step] if !in_row => {
            Drawing::OnReactants(Box::new((solved.reactants.clone(), step.clone())))
        }
        _ => Drawing::Row(Box::new(row(mol, solved))),
    };
    Ok(Proposal {
        arrow,
        steps,
        drawing,
    })
}

fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn polar(angle: f32, length: f32) -> Point {
    [angle.cos() * length, angle.sin() * length]
}

fn angle_of(d: Point) -> f32 {
    d[1].atan2(d[0])
}

/// The size of the angle between two directions.
fn apart(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(TAU);
    d.min(TAU - d)
}

/// A direction with room beside bonds going in the directions `taken`, as near `wish` as the
/// room allows.
fn free_direction(taken: &[f32], wish: Option<f32>) -> f32 {
    const STEPS: usize = 72;
    let start = wish.unwrap_or(0.0);
    (0..STEPS)
        .map(|k| start + TAU * k as f32 / STEPS as f32)
        .max_by(|&a, &b| {
            let score = |d: f32| {
                let room = taken.iter().map(|&t| apart(d, t)).fold(PI, f32::min);
                // A third of a turn from the next bond is as good as it needs to be.
                room.min(TAU / 3.0) - wish.map_or(0.0, |w| 0.25 * apart(d, w))
            };
            // The first of equals.
            score(a).total_cmp(&score(b)).then(b.total_cmp(&a))
        })
        .unwrap_or(start)
}

/// Draw the curly arrows of `step` on `mol`, in which `ids` tells the atoms. The hydrogens that
/// take part are made visible. Returns the arrows' ids.
fn draw_step(
    mol: &mut Molecule,
    ids: &mut HashMap<usize, u32>,
    base: &Species,
    before: &State,
    step: &Step,
) -> Vec<u32> {
    let unit = mol.bond_length();
    for (k, &h) in step.path.iter().enumerate() {
        if !base.is_h(h) {
            continue;
        }
        let position = |mol: &Molecule, i: usize| {
            ids.get(&i)
                .and_then(|&id| mol.atom_by_id(id))
                .map(|a| a.pos)
        };
        let holder = before.neighbors(base, h).first().map(|n| n.0);
        // The atom it goes to, which it is drawn towards.
        let partner = [k.checked_sub(1), Some(k + 1)]
            .into_iter()
            .flatten()
            .filter_map(|j| step.path.get(j).copied())
            .find(|&j| Some(j) != holder);
        let toward = partner.and_then(|p| position(mol, p));
        let drawn = ids
            .get(&h)
            .and_then(|&id| mol.atom_by_id(id))
            .map(|a| (a.id, a.group_h));
        if drawn.is_some_and(|d| !d.1) {
            continue;
        }
        let Some((x, at)) = holder
            .or(partner)
            .and_then(|x| Some((x, position(mol, x)?)))
        else {
            continue;
        };
        let x_id = ids[&x];
        let taken: Vec<f32> = mol
            .neighbor_atom_ids(x_id)
            .into_iter()
            .filter_map(|n| mol.atom_by_id(n))
            .filter(|n| !n.group_h)
            .map(|n| angle_of(sub(n.pos, at)))
            .collect();
        let wish = if holder.is_some() {
            toward.map(|t| angle_of(sub(t, at)))
        } else {
            Some(PI)
        };
        let far = match holder {
            None => PROTON_GAP,
            Some(x) if base.nodes[x].el == El::C => H_BOND,
            Some(_) => LABEL_H_BOND,
        };
        let pos = add(at, polar(free_direction(&taken, wish), far * unit));
        if let Some((id, _)) = drawn {
            if let Some(a) = mol.atom_by_id_mut(id) {
                a.group_h = false;
                a.pos = pos;
                a.z = None;
            }
        } else {
            let id = mol.add_atom("H".to_owned(), pos, before.charge(base, h));
            ids.insert(h, id);
            if holder.is_some() {
                mol.add_bond(x_id, id, BondOrder::Single);
            }
        }
    }

    let mut out = Vec::new();
    for (from, to) in step.arrows(base, before) {
        let bond = |mol: &Molecule, a: usize, b: usize| {
            let bond = mol.bond_between(*ids.get(&a)?, *ids.get(&b)?)?.id;
            Some(CurlyEnd::Bond {
                bond,
                onto: ids[&b],
            })
        };
        let from = match from {
            Source::Pair(a) => ids.get(&a).map(|&id| CurlyEnd::Atom(id)),
            Source::Bond(a, b) => bond(mol, a, b),
        };
        let to = match to {
            Target::Atom(a) => ids.get(&a).map(|&id| CurlyEnd::Atom(id)),
            Target::Bond(a, b) => bond(mol, a, b),
        };
        if let (Some(from), Some(to)) = (from, to) {
            out.push(mol.add_curly_arrow(CurlyArrow::new(from, to, CurlyKind::Pair)));
        }
    }
    out
}

/// Where the heavy atoms (and hydrogens on their own) of a state stand.
struct Placed<'a> {
    base: &'a Species,
    products: &'a Species,
    goal: &'a Goal,
    unit: f32,
    pos: HashMap<usize, Point>,
}

impl Placed<'_> {
    fn heavy_neighbors(&self, s: &State, i: usize) -> Vec<usize> {
        s.neighbors(self.base, i)
            .into_iter()
            .map(|n| n.0)
            .filter(|&j| !self.base.is_h(j))
            .collect()
    }

    fn part_of(&self, s: &State, i: usize) -> Vec<usize> {
        s.components(self.base)
            .into_iter()
            .find(|c| c.contains(&i))
            .unwrap_or_default()
    }

    fn directions(&self, s: &State, i: usize, but: Option<usize>) -> Vec<f32> {
        self.heavy_neighbors(s, i)
            .into_iter()
            .filter(|&j| Some(j) != but)
            .map(|j| angle_of(sub(self.pos[&j], self.pos[&i])))
            .collect()
    }

    /// Move on from `before` to `after`.
    fn advance(&mut self, before: &State, after: &State, step: &Step) {
        let edges: Vec<(usize, usize, bool)> = step
            .edges()
            .filter(|&(a, b, _)| !self.base.is_h(a) && !self.base.is_h(b))
            .collect();
        let mut relaid: HashSet<usize> = HashSet::new();
        let mut now = before.clone();
        for &(a, b, made) in &edges {
            if !made || before.order(self.base, a, b) > 0 {
                continue;
            }
            let (pa, pb) = (self.part_of(&now, a), self.part_of(&now, b));
            if pa == pb {
                relaid.insert(a);
            } else {
                // The smaller part comes to the larger.
                let weight = |p: &[usize]| p.iter().filter(|&&i| !self.base.is_h(i)).count();
                if weight(&pa) <= weight(&pb) {
                    self.join(&now, &pa, a, b);
                } else {
                    self.join(&now, &pb, b, a);
                }
            }
            now.change_order(a, b, 1);
        }
        for i in relaid {
            self.relay(after, i);
        }
        let mut centres: Vec<usize> = edges
            .iter()
            .filter(|&&(a, b, _)| {
                (before.order(self.base, a, b) > 0) != (after.order(self.base, a, b) > 0)
            })
            .flat_map(|&(a, b, _)| [a, b])
            .collect();
        centres.sort_unstable();
        centres.dedup();
        for i in centres {
            self.tidy(after, i);
        }
        self.take_products(after);
    }

    /// Bring `part` so that its atom `a` stands beside atom `b`.
    fn join(&mut self, s: &State, part: &[usize], a: usize, b: usize) {
        let old = self.pos[&a];
        let at_b = self.pos[&b];
        let out = free_direction(&self.directions(s, b, None), Some(angle_of(sub(old, at_b))));
        let new = add(at_b, polar(out, self.unit));
        let own = self.directions(s, a, None);
        let turn = if own.is_empty() {
            0.0
        } else {
            out + PI - free_direction(&own, None)
        };
        let (sin, cos) = turn.sin_cos();
        for i in part {
            if let Some(p) = self.pos.get_mut(i) {
                let d = sub(*p, old);
                *p = add(new, [d[0] * cos - d[1] * sin, d[0] * sin + d[1] * cos]);
            }
        }
    }

    /// Spread the single atoms on `i` over the room its other bonds leave.
    fn tidy(&mut self, s: &State, i: usize) {
        let around = self.heavy_neighbors(s, i);
        let (mut leaves, mut fixed): (Vec<usize>, Vec<usize>) = around
            .iter()
            .partition(|&&j| self.heavy_neighbors(s, j).len() == 1);
        if fixed.is_empty() && !leaves.is_empty() {
            fixed.push(leaves.remove(0));
        }
        if leaves.is_empty() {
            return;
        }
        let at = self.pos[&i];
        let direction = |me: &Self, j: usize| angle_of(sub(me.pos[&j], at)).rem_euclid(TAU);
        if around.len() == 2 {
            let linear = s.neighbors(self.base, i).iter().map(|n| n.1).max() == Some(3)
                || s.neighbors(self.base, i)
                    .iter()
                    .filter(|n| n.1 == 2)
                    .count()
                    == 2;
            let bend = if linear { PI } else { TAU / 3.0 };
            let (f, now) = (direction(self, fixed[0]), direction(self, leaves[0]));
            let to = if apart(f + bend, now) <= apart(f - bend, now) {
                f + bend
            } else {
                f - bend
            };
            self.pos.insert(leaves[0], add(at, polar(to, self.unit)));
            return;
        }
        let mut taken: Vec<f32> = fixed.iter().map(|&j| direction(self, j)).collect();
        taken.sort_by(f32::total_cmp);
        let (start, room) = (0..taken.len())
            .map(|k| {
                let next = taken[(k + 1) % taken.len()];
                let gap = (next - taken[k]).rem_euclid(TAU);
                (taken[k], if gap < 1e-4 { TAU } else { gap })
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((0.0, TAU));
        leaves.sort_by(|&a, &b| {
            let from = |j| (direction(self, j) - start).rem_euclid(TAU);
            from(a).total_cmp(&from(b))
        });
        let share = room / (leaves.len() + 1) as f32;
        for (k, &j) in leaves.iter().enumerate() {
            let d = start + share * (k + 1) as f32;
            self.pos.insert(j, add(at, polar(d, self.unit)));
        }
    }

    /// Lay the part of atom `i` out anew (a ring has closed in it).
    fn relay(&mut self, s: &State, i: usize) {
        let part = self.part_of(s, i);
        let mut m = Molecule::default();
        let mut ids = HashMap::new();
        for &j in part.iter().filter(|&&j| !self.base.is_h(j)) {
            let n = &self.base.nodes[j];
            ids.insert(j, m.add_atom(n.symbol.clone(), self.pos[&j], 0));
        }
        for (&a, &ia) in &ids {
            for (b, order) in s.neighbors(self.base, a) {
                if let Some(&ib) = ids.get(&b).filter(|_| a < b) {
                    m.add_bond(ia, ib, bond_order(order));
                }
            }
        }
        chembuider_rs::molecule::cleanup::cleanup_2d(&mut m);
        let scale = self.unit / m.bond_length().max(1e-3);
        for (&j, &id) in &ids {
            if let Some(a) = m.atom_by_id(id) {
                self.pos.insert(j, [a.pos[0] * scale, a.pos[1] * scale]);
            }
        }
    }

    /// Draw every part that has become the skeleton of a product as the user drew it.
    fn take_products(&mut self, s: &State) {
        for part in s.components(self.base) {
            let heavy: Vec<usize> = part.into_iter().filter(|&i| !self.base.is_h(i)).collect();
            let Some(there) = heavy
                .iter()
                .map(|&i| self.goal.product.get(i).copied().flatten())
                .collect::<Option<Vec<usize>>>()
            else {
                continue;
            };
            let same = heavy.iter().zip(&there).all(|(&i, &q)| {
                let mut now: Vec<usize> = self
                    .heavy_neighbors(s, i)
                    .iter()
                    .filter_map(|&j| self.goal.product[j])
                    .collect();
                let mut then: Vec<usize> = self.products.heavy_neighbors(q).collect();
                now.sort_unstable();
                then.sort_unstable();
                now == then
            });
            if same && heavy.len() > 1 {
                for (&i, &q) in heavy.iter().zip(&there) {
                    self.pos.insert(i, self.products.nodes[q].pos);
                }
            }
        }
    }
}

fn bond_order(order: i8) -> BondOrder {
    match order {
        3 => BondOrder::Triple,
        2 => BondOrder::Double,
        _ => BondOrder::Single,
    }
}

/// The row being drawn.
struct Row<'a> {
    source: &'a Molecule,
    out: Molecule,
    unit: f32,
}

impl Row<'_> {
    /// Draw `state` from `x` on, its parts side by side about the height `y`, those `step` goes
    /// through first. Returns the atoms' ids, where it ends and how far down it reaches.
    fn scene(
        &mut self,
        placed: &Placed,
        state: &State,
        step: Option<&Step>,
        x: f32,
        y: f32,
    ) -> (HashMap<usize, u32>, f32, f32) {
        let base = placed.base;
        let mut parts: Vec<Vec<usize>> = state
            .components(base)
            .into_iter()
            .filter(|c| c.iter().any(|i| placed.pos.contains_key(i)))
            .collect();
        parts.sort_by_key(|c| {
            step.and_then(|s| s.path.iter().position(|i| c.contains(i)))
                .unwrap_or(usize::MAX)
        });
        let mut ids = HashMap::new();
        let (mut right, mut bottom) = (x, y);
        for (k, part) in parts.iter().enumerate() {
            if k > 0 {
                let middle = right + 0.5 * PART_GAP * self.unit;
                self.out
                    .add_text([middle - 0.1 * self.unit, y + 0.15 * self.unit], "+");
                right += PART_GAP * self.unit;
            }
            let shown: Vec<usize> = part
                .iter()
                .copied()
                .filter(|i| placed.pos.contains_key(i))
                .collect();
            let bounds = |axis: usize| {
                let of = shown.iter().map(|i| placed.pos[i][axis]);
                (
                    of.clone().fold(f32::INFINITY, f32::min),
                    of.fold(f32::NEG_INFINITY, f32::max),
                )
            };
            let ((x0, x1), (y0, y1)) = (bounds(0), bounds(1));
            // Room for the labels at both ends, and for the hydrogens drawn out.
            let margin = 0.45 * self.unit;
            let shift = [right + margin - x0, y - (y0 + y1) / 2.0];
            for &i in &shown {
                let id = self.atom(base, state, i, add(placed.pos[&i], shift));
                ids.insert(i, id);
            }
            right += x1 - x0 + 2.0 * margin;
            bottom = bottom.max(y + (y1 - y0) / 2.0);
        }
        self.bonds(base, state, &ids);
        self.hydrogens(base, state, &mut ids);
        (ids, right, bottom)
    }

    fn atom(&mut self, base: &Species, state: &State, i: usize, pos: Point) -> u32 {
        let node = &base.nodes[i];
        let id = self
            .out
            .add_atom(node.symbol.clone(), pos, state.charge(base, i));
        let was = node.id.and_then(|id| self.source.atom_by_id(id));
        if let (Some(a), Some(was)) = (self.out.atom_by_id_mut(id), was) {
            a.color = was.color;
            a.label_style = was.label_style;
        }
        id
    }

    fn bonds(&mut self, base: &Species, state: &State, ids: &HashMap<usize, u32>) {
        let mut all: Vec<usize> = ids.keys().copied().collect();
        all.sort_unstable();
        let changed = |i: usize| {
            state.bonds.iter().any(|&((a, b), _)| {
                (a == i || b == i) && (base.order(a, b) == 0 || state.order(base, a, b) == 0)
            })
        };
        for &a in &all {
            for (b, order) in state.neighbors(base, a) {
                if a > b || !ids.contains_key(&b) {
                    continue;
                }
                let was = base.nodes[a]
                    .id
                    .zip(base.nodes[b].id)
                    .and_then(|(i, j)| self.source.bond_between(i, j));
                let from_b = was.is_some_and(|w| Some(w.begin) == base.nodes[b].id);
                let (begin, end) = if from_b { (b, a) } else { (a, b) };
                let id = self.out.add_bond(ids[&begin], ids[&end], bond_order(order));
                if let (Some(bond), Some(was)) = (self.out.bond_by_id_mut(id), was) {
                    bond.color = was.color;
                    bond.width = was.width;
                    // A wedge says nothing any more of a centre whose bonds have changed.
                    if order == 1 && !changed(begin) && !changed(end) {
                        bond.stereo = was.stereo.clone();
                    } else {
                        bond.stereo = BondStereo::None;
                    }
                }
            }
        }
    }

    /// The hydrogens to draw: those the user drew on purpose, and as part of the label those of
    /// an atom without other bonds, whose label would not count them.
    fn hydrogens(&mut self, base: &Species, state: &State, ids: &mut HashMap<usize, u32>) {
        for h in base.heavy..base.nodes.len() {
            if !base.is_h(h) || ids.contains_key(&h) {
                continue;
            }
            let Some(&(x, _)) = state.neighbors(base, h).first() else {
                continue;
            };
            let Some(&x_id) = ids.get(&x) else { continue };
            let drawn = base.nodes[h]
                .id
                .and_then(|id| self.source.atom_by_id(id))
                .is_some_and(|a| !a.group_h)
                && base.order(x, h) > 0;
            let alone = !state.neighbors(base, x).iter().any(|n| !base.is_h(n.0));
            if !drawn && !alone {
                continue;
            }
            let at = self.out.atom_by_id(x_id).map(|a| a.pos).unwrap_or_default();
            let taken: Vec<f32> = self
                .out
                .neighbor_atom_ids(x_id)
                .into_iter()
                .filter_map(|n| self.out.atom_by_id(n))
                .map(|n| angle_of(sub(n.pos, at)))
                .collect();
            let pos = add(at, polar(free_direction(&taken, None), H_BOND * self.unit));
            let id = self.out.add_atom("H".to_owned(), pos, 0);
            if let Some(a) = self.out.atom_by_id_mut(id) {
                a.group_h = !drawn;
            }
            self.out.add_bond(x_id, id, BondOrder::Single);
            ids.insert(h, id);
        }
    }
}

/// The mechanism as a row under everything drawn in `mol`.
fn row(mol: &Molecule, solved: &Solved) -> Molecule {
    let base = &solved.reactants;
    let unit = mol.bond_length();
    let mut placed = Placed {
        base,
        products: &solved.products,
        goal: &solved.goal,
        unit,
        pos: HashMap::new(),
    };
    let start = State::default();
    let place_loose = |placed: &mut Placed, s: &State| {
        for h in base.heavy..base.nodes.len() {
            // A hydrogen on its own, or bonded to nothing but hydrogen.
            let loose = base.is_h(h) && s.neighbors(base, h).iter().all(|n| base.is_h(n.0));
            if loose {
                placed.pos.entry(h).or_insert(base.nodes[h].pos);
            } else {
                placed.pos.remove(&h);
            }
        }
    };
    for i in 0..base.heavy {
        placed.pos.insert(i, base.nodes[i].pos);
    }
    place_loose(&mut placed, &start);

    let points = mol
        .atoms
        .iter()
        .map(|a| a.pos)
        .chain(mol.objects.iter().flat_map(|o| {
            // A table is known only by its corner; most are about this high.
            let below = match o {
                PageObject::Table(_) => 6.0 * unit,
                _ => 0.0,
            };
            o.key_points()
                .into_iter()
                .map(move |p| [p[0], p[1] + below])
        }));
    let (mut left, mut right, mut low) = (f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for p in points {
        left = left.min(p[0]);
        right = right.max(p[0]);
        low = low.max(p[1]);
    }
    let length = (right - left).max(ROW_LENGTH * unit);

    let mut row = Row {
        source: mol,
        out: Molecule::default(),
        unit,
    };
    let half_height = |placed: &Placed, s: &State| {
        s.components(base)
            .iter()
            .map(|c| {
                let ys = c.iter().filter_map(|i| placed.pos.get(i)).map(|p| p[1]);
                let (lo, hi) = ys.fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), y| {
                    (l.min(y), h.max(y))
                });
                if hi >= lo { (hi - lo) / 2.0 } else { 0.0 }
            })
            .fold(0.0, f32::max)
    };

    // Every state with its place in space first, to know how high the rows are.
    let mut scenes: Vec<(State, HashMap<usize, Point>)> = vec![(start.clone(), placed.pos.clone())];
    let mut state = start;
    for step in &solved.route.steps {
        let after = step.apply(&state);
        placed.advance(&state, &after, step);
        place_loose(&mut placed, &after);
        scenes.push((after.clone(), placed.pos.clone()));
        state = after;
    }
    let mut tallest = 0.0f32;
    for (s, pos) in &scenes {
        placed.pos.clone_from(pos);
        tallest = tallest.max(half_height(&placed, s));
    }

    let mut x = left;
    let mut y = low + ROW_GAP * unit + tallest;
    for (k, (s, pos)) in scenes.iter().enumerate() {
        placed.pos.clone_from(pos);
        if k > 0 {
            let tail = x + ARROW_GAP * unit;
            let head = tail + ARROW_LENGTH * unit;
            row.out.add_arrow([tail, y], [head, y], ArrowKind::Reaction);
            x = head + ARROW_GAP * unit;
            // A new line starts after the arrow, which stays with what it leads from.
            if x - left > length {
                x = left;
                y += 2.0 * tallest + ROW_GAP * unit;
            }
        }
        let step = solved.route.steps.get(k);
        let (mut ids, end, _) = row.scene(&placed, s, step, x, y);
        if let Some(step) = step {
            draw_step(&mut row.out, &mut ids, base, s, step);
        }
        x = end;
    }
    row.out
}
